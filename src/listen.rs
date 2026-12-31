use anyhow::{Context, Result, bail};
use matrix_sdk::{
    Room, RoomMemberships, RoomState,
    config::SyncSettings,
    deserialized_responses::{TimelineEvent, TimelineEventKind},
    room::MessagesOptions,
    ruma::{
        OwnedRoomId, RoomId, TransactionId,
        events::room::encrypted::OriginalSyncRoomEncryptedEvent, serde::Raw,
    },
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Mutex,
    time::Duration,
};

use crate::{
    account::{self, Account},
    archive::Archive,
    frame::announcement,
    handover,
    home::{Home, Status, unix_now},
    homes::Homes,
    inbox::{Inbox, Message, addressed_message},
    log::{self, Log},
    mention::Member,
    outbox::{Item, Outbox},
    pause,
    rooms::{RoomView, labels},
    turn::Turn,
};

const TICK: Duration = Duration::from_millis(500);
const PAUSE_AFTER_ERROR: Duration = Duration::from_secs(5);
const LONG_POLL: Duration = Duration::from_secs(25);
const KEY_PATIENCE: u64 = 24 * 60 * 60;

type News = Vec<(OwnedRoomId, TimelineEvent)>;

pub async fn run(homes: &Homes, project: &Path) -> Result<ExitCode> {
    let home = wait_for_login(homes, project).await?;
    let program = listen_until_replaced(&home).await?;
    handover::continue_as(&program, project)
}

async fn listen_until_replaced(home: &Home) -> Result<PathBuf> {
    let turn = Turn::take_over(home, Duration::from_secs(90)).await?;
    let account = resume_patiently(home, &turn).await?;
    let listener = Listener {
        home,
        outbox: home.outbox()?,
        archive: home.archive()?,
        problem: Mutex::new(None),
        rooms: Mutex::new(account.rooms.clone()),
        views: Mutex::new(vec![]),
        stuck: Mutex::new(HashMap::new()),
        account,
    };
    listener.look_around().await;
    handover::announce(home)?;
    tokio::select! {
        result = listener.receive() => result.and_then(|()| bail!("receiving ended")),
        result = listener.send() => result.and_then(|()| bail!("sending ended")),
        result = listener.report() => result.and_then(|()| bail!("reporting ended")),
        program = handover::successor(home) => Ok(program),
        () = until_over(&turn) => bail!("a newer session took over"),
    }
}

async fn wait_for_login(homes: &Homes, project: &Path) -> Result<Home> {
    loop {
        if let Some(home) = homes.for_listening(project)?
            && account::has_joined(&home)
        {
            return Ok(home);
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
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
    rooms: Mutex<Vec<OwnedRoomId>>,
    views: Mutex<Vec<RoomView>>,
    stuck: Mutex<HashMap<String, String>>,
    account: Account,
}

impl Listener<'_> {
    async fn receive(&self) -> Result<()> {
        let mut inbox = account::load_inbox(self.home)?;
        let mut may_have_missed = true;
        loop {
            match self.fetch(&inbox.cursor, may_have_missed).await {
                Ok((news, cursor)) => {
                    self.set_problem(None);
                    self.look_around().await;
                    self.retry_undecryptable(&mut inbox).await?;
                    for (room, event) in news {
                        self.take(&mut inbox, &room, event)?;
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
    ) -> matrix_sdk::Result<(News, String)> {
        let patience = if may_have_missed {
            Duration::ZERO
        } else {
            LONG_POLL
        };
        let settings = SyncSettings::new().timeout(patience);
        let response = self.account.client.sync_once(settings).await?;
        let mut news = vec![];
        for id in self.rooms() {
            let changed = response.rooms.joined.contains_key(&id);
            let Some(room) = self.account.client.get_room(&id) else {
                continue;
            };
            if room.state() == RoomState::Joined && (may_have_missed || changed) {
                let events = between(&room, cursor, &response.next_batch).await?;
                news.extend(events.into_iter().map(|event| (id.clone(), event)));
            }
        }
        Ok((news, response.next_batch))
    }

    fn take(&self, inbox: &mut Inbox, room: &RoomId, event: TimelineEvent) -> Result<()> {
        match &event.kind {
            TimelineEventKind::Decrypted(plain) => {
                let event = plain.event.deserialize_as_unchecked()?;
                let number = self.offer(inbox, room, &event)?;
                self.write_down(&event, room, number)
            }
            TimelineEventKind::UnableToDecrypt { event, .. } => {
                inbox.hold(room.as_str(), event.deserialize_as_unchecked()?, unix_now());
                Ok(())
            }
            TimelineEventKind::PlainText { .. } => Ok(()),
        }
    }

    fn offer(&self, inbox: &mut Inbox, room: &RoomId, event: &Value) -> Result<Option<u64>> {
        let Some(mut message) = addressed_message(event, &self.account.user, inbox.last_number + 1)
        else {
            return Ok(None);
        };
        if !inbox.is_new(&message.id) {
            return Ok(None);
        }
        message.room = self.label_if_several(room);
        message.room_id = Some(room.to_string());
        self.archive.put(&message)?;
        print_message(&message)?;
        inbox.remember(&message, room.as_str());
        account::save_inbox(self.home, inbox)?;
        self.outbox.put(&Item::Reaction {
            room: room.to_string(),
            event: message.id,
            key: "👀".into(),
        })?;
        Ok(Some(message.number))
    }

    fn write_down(&self, event: &Value, room: &RoomId, number: Option<u64>) -> Result<()> {
        let Some(entry) = log::entry(event, room.as_str(), number) else {
            return Ok(());
        };
        let mut log = Log::load(self.home)?;
        log.add(entry);
        log.save(self.home)
    }

    async fn retry_undecryptable(&self, inbox: &mut Inbox) -> Result<()> {
        for held in std::mem::take(&mut inbox.undecryptable) {
            let raw: Raw<OriginalSyncRoomEncryptedEvent> = Raw::new(&held.event)?.cast_unchecked();
            let known = self.rooms();
            let room = known.iter().find(|room| *room == held.room.as_str());
            let Some(room) = room.or(known.first()) else {
                continue;
            };
            let decrypted = match self.account.client.get_room(room) {
                Some(room) => room.decrypt_event(&raw, None).await.ok(),
                None => None,
            };
            match decrypted {
                Some(event) if matches!(event.kind, TimelineEventKind::Decrypted(_)) => {
                    self.take(inbox, room, event)?;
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
            let mut stuck: HashMap<String, String> = HashMap::new();
            for id in self.outbox.waiting()? {
                let item = match self.outbox.read(&id) {
                    Ok(item) => item,
                    Err(error) => {
                        self.outbox.refused(&id, &format!("unreadable: {error}"))?;
                        continue;
                    }
                };
                if stuck.contains_key(item.room()) {
                    continue;
                }
                if let Err(error) = self.send_one(&id, &item).await {
                    let reason = format!("messages are still waiting: {error}");
                    stuck.insert(item.room().to_owned(), reason);
                    self.set_stuck(&stuck);
                }
            }
            self.set_stuck(&stuck);
            let pause = if stuck.is_empty() {
                TICK
            } else {
                PAUSE_AFTER_ERROR
            };
            tokio::time::sleep(pause).await;
        }
    }

    async fn send_one(&self, id: &str, item: &Item) -> Result<()> {
        let room: OwnedRoomId = match item.room().parse() {
            Ok(room) => room,
            Err(error) => return self.outbox.refused(id, &format!("no such room: {error}")),
        };
        let Some((kind, content)) = to_event(item) else {
            return self.enter(id, &room).await;
        };
        let usable = match account::usable(&self.account.client, &room).await {
            Ok(usable) => usable,
            Err(error) if error.is::<matrix_sdk::Error>() => return Err(error),
            Err(error) => return self.outbox.refused(id, &error.to_string()),
        };
        if let Some(why) = self.why_paused(&usable).await {
            bail!(why);
        }
        let transaction = <&TransactionId>::from(id);
        let sent = usable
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

    async fn enter(&self, id: &str, room: &OwnedRoomId) -> Result<()> {
        if let Err(error) = account::add_room(self.home, &self.account.client, room).await {
            return self.outbox.refused(id, &format!("{error:#}"));
        }
        if let Ok(mut rooms) = self.rooms.lock()
            && !rooms.contains(room)
        {
            rooms.push(room.clone());
        }
        self.write_status().await?;
        self.outbox.sent(id, room.as_str())
    }

    async fn report(&self) -> Result<()> {
        loop {
            self.write_status().await?;
            self.outbox.tidy()?;
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }

    async fn write_status(&self) -> Result<()> {
        self.look_around().await;
        let invitations = self.account.client.invited_rooms();
        let status = Status {
            at: unix_now(),
            user: self.account.user.clone(),
            rooms: self.views(),
            invitations: invitations
                .iter()
                .map(|room| room.room_id().to_string())
                .collect(),
            undecryptable: account::load_inbox(self.home)?.undecryptable.len(),
            problem: self.problem.lock().ok().and_then(|p| p.clone()),
        };
        self.home.save("status.json", &status)
    }

    async fn look_around(&self) {
        let ids = self.rooms();
        let named: Vec<(String, Vec<String>)> = ids
            .iter()
            .map(|id| {
                let room = self.account.client.get_room(id);
                (
                    id.to_string(),
                    room.map(|room| names(&room)).unwrap_or_default(),
                )
            })
            .collect();
        let mut views = vec![];
        for (id, label) in ids.iter().zip(labels(&named)) {
            let room = account::usable(&self.account.client, id).await;
            let (members, paused) = match &room {
                Ok(room) => (members(room).await, self.why_paused(room).await),
                Err(_) => (vec![], None),
            };
            views.push(RoomView {
                id: id.to_string(),
                label,
                members,
                problem: room
                    .err()
                    .map(|error| error.to_string())
                    .or_else(|| self.why_stuck(id)),
                paused,
            });
        }
        if let Ok(mut current) = self.views.lock() {
            *current = views;
        }
    }

    async fn why_paused(&self, room: &Room) -> Option<String> {
        pause::reason(room, self.account.client.user_id()?).await
    }

    fn set_stuck(&self, rooms: &HashMap<String, String>) {
        if let Ok(mut stuck) = self.stuck.lock() {
            stuck.clone_from(rooms);
        }
    }

    fn why_stuck(&self, room: &RoomId) -> Option<String> {
        self.stuck.lock().ok()?.get(room.as_str()).cloned()
    }

    fn label_if_several(&self, room: &RoomId) -> Option<String> {
        let views = self.views();
        let view = views.iter().find(|view| view.id == room.as_str())?;
        (views.len() > 1).then(|| view.label.clone())
    }

    fn rooms(&self) -> Vec<OwnedRoomId> {
        self.rooms
            .lock()
            .map(|rooms| rooms.clone())
            .unwrap_or_default()
    }

    fn views(&self) -> Vec<RoomView> {
        self.views
            .lock()
            .map(|views| views.clone())
            .unwrap_or_default()
    }

    fn set_problem(&self, text: Option<String>) {
        if let Ok(mut problem) = self.problem.lock() {
            *problem = text;
        }
    }
}

fn names(room: &Room) -> Vec<String> {
    let address = room.canonical_alias().map(|a| a.alias().to_owned());
    room.name().into_iter().chain(address).collect()
}

async fn members(room: &Room) -> Vec<Member> {
    let found = room.members_no_sync(RoomMemberships::ACTIVE).await;
    found
        .unwrap_or_default()
        .iter()
        .map(|member| Member {
            id: member.user_id().to_string(),
            display_name: member.display_name().map(String::from),
        })
        .collect()
}

async fn between(room: &Room, from: &str, to: &str) -> matrix_sdk::Result<Vec<TimelineEvent>> {
    let mut events = vec![];
    let mut next = Some(from.to_owned());
    while let Some(from) = next {
        let mut options = MessagesOptions::forward().from(from.as_str());
        options.to = Some(to.to_owned());
        options.limit = 100u32.into();
        let page = room.messages(options).await?;
        next = page.end.filter(|_| !page.chunk.is_empty());
        events.extend(page.chunk);
    }
    Ok(events)
}

fn print_message(message: &Message) -> Result<()> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", announcement(message))
        .and_then(|()| out.flush())
        .context("the session that was listening is gone")
}

fn to_event(item: &Item) -> Option<(&'static str, Value)> {
    match item {
        Item::Message {
            body,
            html,
            mentions,
            ..
        } => Some((
            "m.room.message",
            json!({
                "msgtype": "m.text",
                "body": body,
                "format": "org.matrix.custom.html",
                "formatted_body": html,
                "m.mentions": {"user_ids": mentions},
            }),
        )),
        Item::Reaction { event, key, .. } => Some((
            "m.reaction",
            json!({"m.relates_to": {"rel_type": "m.annotation", "event_id": event, "key": key}}),
        )),
        Item::Enter { .. } => None,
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
