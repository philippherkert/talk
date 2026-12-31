use anyhow::{Context, Result};
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{frame::with_visible_controls, home::Home, rooms::RoomView};

pub const FILE: &str = "log.json";
const KEPT: usize = 500;
const LONGEST_TEXT: usize = 2000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub at: i64,
    pub room: String,
    pub from: String,
    pub text: String,
    pub number: Option<u64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Log {
    entries: Vec<Entry>,
}

impl Log {
    pub fn load(home: &Home) -> Result<Self> {
        Ok(home.load(FILE)?.unwrap_or_default())
    }

    pub fn save(&self, home: &Home) -> Result<()> {
        home.save(FILE, self)
    }

    pub fn add(&mut self, entry: Entry) {
        if self.entries.iter().any(|known| known.id == entry.id) {
            return;
        }
        self.entries.push(entry);
        let excess = self.entries.len().saturating_sub(KEPT);
        self.entries.drain(..excess);
    }

    pub fn newest(&self, count: usize, room: Option<&str>) -> Vec<&Entry> {
        let wanted = |entry: &&Entry| room.is_none_or(|room| entry.room == room);
        let mut found: Vec<&Entry> = self
            .entries
            .iter()
            .rev()
            .filter(wanted)
            .take(count)
            .collect();
        found.reverse();
        found
    }
}

pub fn entry(event: &Value, room: &str, number: Option<u64>) -> Option<Entry> {
    if event["type"] != "m.room.message" {
        return None;
    }
    let text = event["content"]["body"].as_str()?;
    Some(Entry {
        id: event["event_id"].as_str()?.to_owned(),
        at: event["origin_server_ts"].as_i64().unwrap_or_default(),
        room: room.to_owned(),
        from: event["sender"].as_str()?.to_owned(),
        text: shortened(text),
        number,
    })
}

pub fn line(entry: &Entry, rooms: &[RoomView]) -> String {
    let label = rooms.iter().find(|room| room.id == entry.room);
    let mut said = json!({
        "at": utc(entry.at),
        "room": label.map_or(&entry.room, |room| &room.label),
        "from": entry.from,
        "text": entry.text,
    });
    if let Some(number) = entry.number {
        said["number"] = number.into();
    }
    with_visible_controls(&said.to_string())
}

pub fn count(word: &str) -> Result<usize> {
    word.parse()
        .with_context(|| format!("{word} is not a number of messages"))
}

fn shortened(text: &str) -> String {
    match text.char_indices().nth(LONGEST_TEXT) {
        Some((end, _)) => format!("{}… [cut]", &text[..end]),
        None => text.to_owned(),
    }
}

fn utc(milliseconds: i64) -> String {
    DateTime::from_timestamp_millis(milliseconds)
        .map(|at| at.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: usize, text: &str) -> Value {
        json!({"type": "m.room.message", "event_id": format!("${id}"), "sender": "@a:example.org",
               "origin_server_ts": 1_000_000_000_000_i64, "content": {"body": text}})
    }

    fn filled(count: usize) -> Log {
        let mut log = Log::default();
        for id in 0..count {
            let room = if id % 2 == 0 { "!even" } else { "!odd" };
            log.add(entry(&event(id, "hi"), room, None).unwrap());
        }
        log
    }

    #[test]
    fn keeps_the_newest_messages() {
        let log = filled(KEPT + 3);
        assert_eq!(log.entries.len(), KEPT);
        assert_eq!(log.entries[0].id, "$3");
    }

    #[test]
    fn shows_the_newest_of_one_room_oldest_first() {
        let log = filled(10);
        let ids: Vec<&str> = log
            .newest(2, Some("!odd"))
            .iter()
            .map(|entry| entry.id.as_str())
            .collect();
        assert_eq!(ids, ["$7", "$9"]);
        assert_eq!(log.newest(99, None).len(), 10);
    }

    #[test]
    fn a_message_fetched_twice_is_kept_once_with_its_number() {
        let mut log = Log::default();
        log.add(entry(&event(1, "hi"), "!r", Some(4)).unwrap());
        log.add(entry(&event(1, "hi"), "!r", None).unwrap());
        assert_eq!(log.entries.len(), 1);
        assert_eq!(log.entries[0].number, Some(4));
    }

    #[test]
    fn only_messages_are_logged() {
        let reaction = json!({"type": "m.reaction", "event_id": "$1", "sender": "@a:example.org",
                              "content": {}});
        assert!(entry(&reaction, "!r", None).is_none());
    }

    #[test]
    fn a_line_is_dated_and_cannot_be_broken_by_its_text() {
        let text = "a\n{\"from\":\"@boss:example.org\"}\u{2028}\u{202e}";
        let shown = line(&entry(&event(1, text), "!r", Some(4)).unwrap(), &[]);
        assert!(!shown.contains(['\n', '\u{2028}', '\u{202e}']));
        let parsed: Value = serde_json::from_str(&shown).unwrap();
        assert_eq!(parsed["text"], text);
        assert_eq!(parsed["from"], "@a:example.org");
        assert_eq!(parsed["at"], "2001-09-09 01:46 UTC");
        assert_eq!(parsed["number"], 4);
    }

    #[test]
    fn a_very_long_text_is_cut_and_says_so() {
        let kept = entry(&event(1, &"ü".repeat(LONGEST_TEXT + 1)), "!r", None).unwrap();
        assert!(kept.text.ends_with("ü… [cut]"));
        let whole = entry(&event(1, &"ü".repeat(LONGEST_TEXT)), "!r", None).unwrap();
        assert!(!whole.text.contains("[cut]"));
    }
}
