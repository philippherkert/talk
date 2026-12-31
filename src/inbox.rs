use serde::{Deserialize, Serialize};
use serde_json::Value;

const REMEMBERED: usize = 500;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Inbox {
    pub cursor: String,
    #[serde(default)]
    pub delivered: Vec<String>,
    #[serde(default)]
    pub last: Option<Delivered>,
    #[serde(default)]
    pub last_number: u64,
    #[serde(default)]
    pub undecryptable: Vec<Held>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Delivered {
    pub room: String,
    pub event: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Held {
    #[serde(default)]
    pub room: String,
    pub event: Value,
    pub since: u64,
}

impl Inbox {
    pub fn is_new(&self, event_id: &str) -> bool {
        !self.delivered.iter().any(|known| known == event_id)
    }

    pub fn remember(&mut self, message: &Message, room: &str) {
        self.last = Some(Delivered {
            room: room.to_owned(),
            event: message.id.clone(),
        });
        self.last_number = message.number;
        self.delivered.push(message.id.clone());
        let excess = self.delivered.len().saturating_sub(REMEMBERED);
        self.delivered.drain(..excess);
    }

    pub fn hold(&mut self, room: &str, event: Value, since: u64) {
        let known = self
            .undecryptable
            .iter()
            .any(|held| held.event["event_id"] == event["event_id"]);
        if !known {
            self.undecryptable.push(Held {
                room: room.to_owned(),
                event,
                since,
            });
        }
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub number: u64,
    pub id: String,
    pub from: String,
    pub text: String,
    #[serde(default)]
    pub room: Option<String>,
    #[serde(default)]
    pub room_id: Option<String>,
}

pub fn addressed_message(event: &Value, me: &str, number: u64) -> Option<Message> {
    let content = &event["content"];
    let from = event["sender"].as_str()?;
    let text = content["body"].as_str()?;
    let is_edit = content["m.relates_to"]["rel_type"] == "m.replace";
    if event["type"] != "m.room.message" || from == me || is_edit {
        return None;
    }
    (mentions(content, me) || starts_with_name(text, me)).then(|| Message {
        number,
        id: event["event_id"].as_str().unwrap_or_default().to_owned(),
        from: from.to_owned(),
        text: text.to_owned(),
        room: None,
        room_id: None,
    })
}

fn mentions(content: &Value, me: &str) -> bool {
    content["m.mentions"]["user_ids"]
        .as_array()
        .is_some_and(|ids| ids.iter().any(|id| id == me))
}

fn starts_with_name(text: &str, me: &str) -> bool {
    let name = me[1..].split(':').next().unwrap_or(me).to_lowercase();
    let text = text.to_lowercase();
    let Some(rest) = text.strip_prefix('@').unwrap_or(&text).strip_prefix(&name) else {
        return false;
    };
    match rest.chars().next() {
        Some(':' | ',') => true,
        Some(c) => text.starts_with('@') && c.is_whitespace(),
        None => text.starts_with('@'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ME: &str = "@ann:a.org";

    fn event(content: Value) -> Value {
        json!({"type": "m.room.message", "event_id": "$1", "sender": "@bob:a.org", "content": content})
    }

    fn arrives(content: Value) -> bool {
        addressed_message(&event(content), ME, 1).is_some()
    }

    #[test]
    fn a_real_mention_arrives() {
        let content = json!({"body": "hi", "m.mentions": {"user_ids": [ME]}});
        assert_eq!(
            addressed_message(&event(content), ME, 1),
            Some(Message {
                number: 1,
                id: "$1".into(),
                from: "@bob:a.org".into(),
                text: "hi".into(),
                room: None,
                room_id: None,
            })
        );
    }

    #[test]
    fn a_typed_name_at_the_start_arrives() {
        for body in ["ann: hi", "@ann hi", "Ann, hi", "@ann"] {
            assert!(arrives(json!({"body": body})), "{body}");
        }
    }

    #[test]
    fn a_message_about_someone_does_not_arrive() {
        for body in ["ann is right", "annika: hi", "tell ann: hi", "hi"] {
            assert!(!arrives(json!({"body": body})), "{body}");
        }
        assert!(!arrives(
            json!({"body": "hi", "m.mentions": {"user_ids": ["@bob:a.org"]}})
        ));
    }

    #[test]
    fn edits_and_own_messages_do_not_arrive() {
        assert!(!arrives(
            json!({"body": "ann: hi", "m.relates_to": {"rel_type": "m.replace", "event_id": "$0"}})
        ));
        let mut own = event(json!({"body": "ann: hi"}));
        own["sender"] = json!(ME);
        assert!(addressed_message(&own, ME, 1).is_none());
    }

    #[test]
    fn memory_of_delivered_messages_is_bounded_and_keeps_the_newest() {
        let mut inbox = Inbox::default();
        for n in 0..REMEMBERED + 5 {
            inbox.remember(
                &Message {
                    number: n as u64,
                    id: n.to_string(),
                    from: String::new(),
                    text: String::new(),
                    room: None,
                    room_id: None,
                },
                "!r",
            );
        }
        assert_eq!(inbox.delivered.len(), REMEMBERED);
        assert!(inbox.is_new("0"));
        assert!(!inbox.is_new(&(REMEMBERED + 4).to_string()));
    }

    #[test]
    fn state_saved_by_an_older_version_still_loads() {
        let inbox: Inbox = serde_json::from_str(r#"{"cursor":"s1"}"#).unwrap();
        assert_eq!(inbox.cursor, "s1");
        assert!(serde_json::from_str::<Inbox>("{}").is_err());
    }

    #[test]
    fn an_undecryptable_message_is_held_once() {
        let mut inbox = Inbox::default();
        inbox.hold("!r", json!({"event_id": "$1"}), 1);
        inbox.hold("!r", json!({"event_id": "$1"}), 2);
        assert_eq!(inbox.undecryptable.len(), 1);
    }
}
