use anyhow::{Context, Result};
use std::{fs, path::PathBuf};

use crate::{
    files::{remove, write_whole},
    inbox::Message,
};

const KEPT: u64 = 200;

pub struct Archive {
    dir: PathBuf,
}

impl Archive {
    pub fn open(dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
        Ok(Self { dir })
    }

    pub fn put(&self, message: &Message) -> Result<()> {
        write_whole(&self.path(message.number), &serde_json::to_vec(message)?)?;
        let expired = self.path(message.number.saturating_sub(KEPT));
        if expired.exists() {
            remove(&expired)?;
        }
        Ok(())
    }

    pub fn read(&self, number: u64) -> Result<Message> {
        let bytes = fs::read(self.path(number)).with_context(|| {
            format!("there is no message {number}; the last {KEPT} messages to you are kept")
        })?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn path(&self, number: u64) -> PathBuf {
        self.dir.join(format!("{number}.json"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_messages_and_drops_old_ones() {
        let dir = std::env::temp_dir().join(format!("talk-archive-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let archive = Archive::open(dir.clone()).unwrap();
        for number in 1..=KEPT + 1 {
            let message = Message {
                number,
                id: "$e".into(),
                from: "@a:example.org".into(),
                text: format!("text {number}"),
                room: None,
                room_id: None,
                is_read: false,
            };
            archive.put(&message).unwrap();
        }
        assert!(archive.read(1).is_err());
        assert_eq!(archive.read(2).unwrap().text, "text 2");
        fs::remove_dir_all(dir).unwrap();
    }
}
