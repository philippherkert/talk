use anyhow::{Context, Result, bail};
use matrix_sdk::{
    RoomMemberships,
    config::SyncSettings,
    deserialized_responses::{TimelineEvent, TimelineEventKind},
    room::MessagesOptions,
    ruma::{TransactionId, events::room::encrypted::OriginalSyncRoomEncryptedEvent, serde::Raw},
};
use serde_json::{Value, json};
use std::{io::Write, sync::Mutex, time::Duration};

use crate::{
    account::{self, Account},
    archive::Archive,
    frame::announcement,
    home::{Home, Status, unix_now},
    inbox::{Inbox, Message, addressed_message},
    outbox::{Item, Outbox},
    turn::Turn,
};

const TICK: Duration = Duration::from_millis(500);
const PAUSE_AFTER_ERROR: Duration = Duration::from_secs(5);
const LONG_POLL: Duration = Duration::from_secs(25);
const KEY_PATIENCE: u64 = 24 * 60 * 60;

pub async fn run(home: &Home) -> Result<()> {
    while !account::has_joined(home) {
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let turn = Turn::take_over(home, Duration::from_secs(90)).await?;
    let account = resume_patiently(home, &turn).await?;
    let listener = Listener {
        home,
        outbox: home.outbox()?,
        archive: home.archive()?,
        problem: Mutex::new(None),
        account,
    };
    tokio::select! {
        result = listener.receive() => result,
        result = listener.send() => result,
        result = listener.report() => result,
        () = until_over(&turn) => bail!("a newer session took over"),
    }
}

async fn resume_patiently(home: &Home, turn: &Turn) -> Result<Account> {
    loop {
        match account::resume(home).await {
            Err(error) if is_offline(&error) && !turn.is_over() => {
                tokio::time::sleep(PAUSE_AFTER_ERROR).await;
            }
            result => return result,
        }
    }
}

fn is_offline(error: &anyhow::Error) -> bool {
    error
        .chain()
        .any(|cause| cause.to_string().contains("error sending request"))
}

async fn until_over(turn: &Turn) {
    while !turn.is_over() {
        tokio::time::sleep(TICK).await;
    }
}

struct Listener<'a> {
    home: &'a Home,
    outbox: Outbox,
    archive: Archive,
    problem: Mutex<Option<String>>,
    account: Account,
}

impl Listener<'_> {
    async fn receive(&self) -> Result<()> {
        let mut inbox = account::load_inbox(self.home)?;
        let mut may_have_missed = true;
        loop {
            match self.fetch(&inbox.cursor, may_have_missed).await {
                Ok((events, cursor)) => {
                    self.set_problem(None);
                    self.retry_undecryptable(&mut inbox).await?;
                    for event in events {
                        self.take(&mut inbox, event)?;
                    }
                    inbox.cursor = cursor;
                    account::save_inbox(self.home, &inbox)?;
                    may_have_missed = false;
                }
                Err(error) if is_logged_out(&error) => {
                    bail!("the server ended this login; run `talk leave` and join with a new code")
                }
                Err(error) => {
                    may_have_missed = true;
                    self.set_problem(Some(format!("cannot reach the server: {error}")));
                    tokio::time::sleep(PAUSE_AFTER_ERROR).await;
                }
            }
        }
    }

    async fn fetch(
        &self,
        cursor: &str,
        may_have_missed: bool,
    ) -> matrix_sdk::Result<(Vec<TimelineEvent>, String)> {
        let patience = if may_have_missed {
            Duration::ZERO
        } else {
            LONG_POLL
        };
        let settings = SyncSettings::new().timeout(patience);
        let response = self.account.client.sync_once(settings).await?;
        let room_changed = response
            .rooms
            .joined
            .contains_key(self.account.room.room_id());
        let events = if may_have_missed || room_changed {
            self.between(cursor, &response.next_batch).await?
        } else {
            vec![]
        };
        Ok((events, response.next_batch))
    }

    async fn between(&self, from: &str, to: &str) -> matrix_sdk::Result<Vec<TimelineEvent>> {
        let mut events = vec![];
        let mut next = Some(from.to_owned());
        while let Some(from) = next {
            let mut options = MessagesOptions::forward().from(from.as_str());
            options.to = Some(to.to_owned());
            options.limit = 100u32.into();
            let page = self.account.room.messages(options).await?;
            next = page.end.filter(|_| !page.chunk.is_empty());
            events.extend(page.chunk);
        }
        Ok(events)
    }

    fn take(&self, inbox: &mut Inbox, event: TimelineEvent) -> Result<()> {
        match &event.kind {
            TimelineEventKind::Decrypted(plain) => {
                self.offer(inbox, &plain.event.deserialize_as_unchecked()?)
            }
            TimelineEventKind::UnableToDecrypt { event, .. } => {
                inbox.hold(event.deserialize_as_unchecked()?, unix_now());
                Ok(())
            }
            TimelineEventKind::PlainText { .. } => Ok(()),
        }
    }

    fn offer(&self, inbox: &mut Inbox, event: &Value) -> Result<()> {
        let Some(message) = addressed_message(event, &self.account.user, inbox.last_number + 1)
        else {
            return Ok(());
        };
        if !inbox.is_new(&message.id) {
            return Ok(());
        }
        self.archive.put(&message)?;
        print_message(&message)?;
        inbox.remember(&message);
        account::save_inbox(self.home, inbox)?;
        self.outbox.put(&Item::Reaction {
            event: message.id,
            key: "👀".into(),
        })?;
        Ok(())
    }

    async fn retry_undecryptable(&self, inbox: &mut Inbox) -> Result<()> {
        for held in std::mem::take(&mut inbox.undecryptable) {
            let raw: Raw<OriginalSyncRoomEncryptedEvent> = Raw::new(&held.event)?.cast_unchecked();
            match self.account.room.decrypt_event(&raw, None).await {
                Ok(event) if matches!(event.kind, TimelineEventKind::Decrypted(_)) => {
                    self.take(inbox, event)?;
                }
                _ if unix_now().saturating_sub(held.since) < KEY_PATIENCE => {
                    inbox.undecryptable.push(held);
                }
                _ => {}
            }
        }
        Ok(())
    }

    async fn send(&self) -> Result<()> {
        loop {
            for id in self.outbox.waiting()? {
                if let Err(error) = self.send_one(&id).await {
                    self.set_problem(Some(format!("a message is still waiting: {error}")));
                    tokio::time::sleep(PAUSE_AFTER_ERROR).await;
                    break;
                }
            }
            tokio::time::sleep(TICK).await;
        }
    }

    async fn send_one(&self, id: &str) -> Result<()> {
        let (kind, content) = to_event(&self.outbox.read(id)?);
        let transaction = <&TransactionId>::from(id);
        let sent = self
            .account
            .room
            .send_raw(kind, content)
            .with_transaction_id(transaction)
            .await;
        match sent {
            Ok(result) => self.outbox.sent(id, result.response.event_id.as_str()),
            Err(error) if is_refused_for_good(&error) => {
                self.outbox.refused(id, &error.to_string())
            }
            Err(error) => Err(error.into()),
        }
    }

    async fn report(&self) -> Result<()> {
        loop {
            let members = self
                .account
                .room
                .members_no_sync(RoomMemberships::ACTIVE)
                .await?;
            let inbox = account::load_inbox(self.home)?;
            let status = Status {
                at: unix_now(),
                user: self.account.user.clone(),
                room: self.account.room.room_id().to_string(),
                members: members.iter().map(|m| m.user_id().to_string()).collect(),
                last_delivered: inbox.delivered.last().cloned(),
                undecryptable: inbox.undecryptable.len(),
                problem: self.problem.lock().ok().and_then(|p| p.clone()),
            };
            self.home.save("status.json", &status)?;
            self.outbox.tidy()?;
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }

    fn set_problem(&self, text: Option<String>) {
        if let Ok(mut problem) = self.problem.lock() {
            *problem = text;
        }
    }
}

fn print_message(message: &Message) -> Result<()> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", announcement(message))
        .and_then(|()| out.flush())
        .context("the session that was listening is gone")
}

fn to_event(item: &Item) -> (&'static str, Value) {
    match item {
        Item::Message {
            body,
            html,
            mentions,
        } => (
            "m.room.message",
            json!({
                "msgtype": "m.text",
                "body": body,
                "format": "org.matrix.custom.html",
                "formatted_body": html,
                "m.mentions": {"user_ids": mentions},
            }),
        ),
        Item::Reaction { event, key } => (
            "m.reaction",
            json!({"m.relates_to": {"rel_type": "m.annotation", "event_id": event, "key": key}}),
        ),
    }
}

fn is_refused_for_good(error: &matrix_sdk::Error) -> bool {
    error
        .as_client_api_error()
        .is_some_and(|e| matches!(e.status_code.as_u16(), 400 | 413))
}

fn is_logged_out(error: &matrix_sdk::Error) -> bool {
    error
        .as_client_api_error()
        .is_some_and(|e| e.status_code.as_u16() == 401)
}
