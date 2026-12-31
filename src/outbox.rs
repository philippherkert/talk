use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::files::{age, remove, write_whole};

const RECEIPT_LIFETIME: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Item {
    Message {
        room: String,
        body: String,
        html: String,
        mentions: Vec<String>,
    },
    Reaction {
        room: String,
        event: String,
        key: String,
    },
    Enter {
        room: String,
    },
}

impl Item {
    pub fn room(&self) -> &str {
        match self {
            Self::Message { room, .. } | Self::Reaction { room, .. } | Self::Enter { room } => room,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Waiting,
    Sent(String),
    Refused(String),
}

pub struct Outbox {
    dir: PathBuf,
}

impl Outbox {
    pub fn open(dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
        Ok(Self { dir })
    }

    pub fn put(&self, item: &Item) -> Result<String> {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let id = format!("{nanos:020}-{}", std::process::id());
        self.write(&id, "json", &serde_json::to_vec(item)?)?;
        Ok(id)
    }

    pub fn waiting(&self) -> Result<Vec<String>> {
        let mut ids: Vec<String> = fs::read_dir(&self.dir)?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension().is_some_and(|e| e == "json"))
            .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
            .collect();
        ids.sort();
        Ok(ids)
    }

    pub fn read(&self, id: &str) -> Result<Item> {
        Ok(serde_json::from_slice(&fs::read(self.path(id, "json"))?)?)
    }

    pub fn sent(&self, id: &str, event: &str) -> Result<()> {
        self.finish(id, "sent", event)
    }

    pub fn refused(&self, id: &str, reason: &str) -> Result<()> {
        self.finish(id, "refused", reason)
    }

    pub fn outcome(&self, id: &str) -> Outcome {
        if let Ok(event) = fs::read_to_string(self.path(id, "sent")) {
            return Outcome::Sent(event);
        }
        match fs::read_to_string(self.path(id, "refused")) {
            Ok(reason) => Outcome::Refused(reason),
            Err(_) => Outcome::Waiting,
        }
    }

    pub fn tidy(&self) -> Result<()> {
        for entry in fs::read_dir(&self.dir)? {
            let path = entry?.path();
            let is_sent = path.extension().is_some_and(|e| e == "sent");
            if is_sent && age(&path) > RECEIPT_LIFETIME {
                remove(&path)?;
            }
        }
        Ok(())
    }

    fn finish(&self, id: &str, state: &str, detail: &str) -> Result<()> {
        self.write(id, state, detail.as_bytes())?;
        remove(&self.path(id, "json"))
    }

    fn write(&self, id: &str, state: &str, bytes: &[u8]) -> Result<()> {
        write_whole(&self.path(id, state), bytes)
    }

    fn path(&self, id: &str, state: &str) -> PathBuf {
        self.dir.join(format!("{id}.{state}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outbox(name: &str) -> Outbox {
        let dir = std::env::temp_dir().join(format!("talk-outbox-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Outbox::open(dir).unwrap()
    }

    fn message(body: &str) -> Item {
        Item::Message {
            room: "!r".into(),
            body: body.into(),
            html: body.into(),
            mentions: vec![],
        }
    }

    #[test]
    fn keeps_the_order_in_which_messages_were_written() {
        let outbox = outbox("order");
        let ids: Vec<String> = ["a", "b", "c"]
            .iter()
            .map(|body| outbox.put(&message(body)).unwrap())
            .collect();
        assert_eq!(outbox.waiting().unwrap(), ids);
        assert_eq!(outbox.read(&ids[1]).unwrap(), message("b"));
    }

    #[test]
    fn a_message_is_waiting_until_the_server_answered() {
        let outbox = outbox("outcome");
        let good = outbox.put(&message("good")).unwrap();
        let bad = outbox.put(&message("bad")).unwrap();
        assert_eq!(outbox.outcome(&good), Outcome::Waiting);
        outbox.sent(&good, "$event").unwrap();
        outbox.refused(&bad, "too large").unwrap();
        assert_eq!(outbox.outcome(&good), Outcome::Sent("$event".into()));
        assert_eq!(outbox.outcome(&bad), Outcome::Refused("too large".into()));
        assert!(outbox.waiting().unwrap().is_empty());
    }

    #[test]
    fn a_half_written_message_is_never_picked_up() {
        let outbox = outbox("partial");
        fs::write(outbox.dir.join("1.partial"), b"{").unwrap();
        assert!(outbox.waiting().unwrap().is_empty());
    }
}
