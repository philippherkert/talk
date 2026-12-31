use matrix_sdk::{
    Room,
    deserialized_responses::RawAnySyncOrStrippedState,
    ruma::{UserId, events::MessageLikeEventType},
};
use serde_json::Value;

const EVENT_TYPE: &str = "talk.pause";
const LONGEST_REASON: usize = 200;

pub async fn reason(room: &Room, user: &UserId) -> Option<String> {
    let levels = room.power_levels().await.ok()?;
    if levels.user_can_send_message(user, MessageLikeEventType::RoomEncrypted) {
        return None;
    }
    Some(explain(&announced(room).await, crate::home::unix_now()))
}

async fn announced(room: &Room) -> Value {
    let event = room.get_state_event(EVENT_TYPE.into(), "").await;
    let content = match event {
        Ok(Some(RawAnySyncOrStrippedState::Sync(raw))) => raw.get_field("content"),
        _ => return Value::Null,
    };
    content.ok().flatten().unwrap_or_default()
}

fn explain(content: &Value, now: u64) -> String {
    let until = content["until"].as_u64().map(|at| at / 1000);
    let is_outdated = until.is_some_and(|at| at <= now);
    let reason = match content["reason"].as_str() {
        Some(text) if !is_outdated => one_line(text),
        _ => {
            return "the room does not let this account write now, probably on purpose; \
                    wait and do not try to repair it"
                .into();
        }
    };
    let end = match until {
        Some(at) => format!(
            "it reopens by itself in about {} min",
            (at - now).div_ceil(60)
        ),
        None => "a person must reopen it".into(),
    };
    format!("the room is paused on purpose ({reason}); {end}")
}

fn one_line(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(LONGEST_REASON)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: u64 = 1_000_000;

    #[test]
    fn says_why_and_until_when() {
        let content = json!({"reason": "too many messages", "until": (NOW + 601) * 1000});
        assert_eq!(
            explain(&content, NOW),
            "the room is paused on purpose (too many messages); it reopens by itself in about 11 min"
        );
    }

    #[test]
    fn without_an_end_a_person_must_reopen_it() {
        assert!(explain(&json!({"reason": "stop"}), NOW).ends_with("a person must reopen it"));
    }

    #[test]
    fn a_missing_cleared_or_outdated_event_is_not_believed() {
        let outdated = json!({"reason": "old", "until": (NOW - 1) * 1000});
        for content in [Value::Null, json!({}), json!({"until": "soon"}), outdated] {
            assert!(
                explain(&content, NOW).contains("probably on purpose"),
                "{content}"
            );
        }
    }

    #[test]
    fn a_reason_stays_short_and_on_one_line() {
        let text = explain(&json!({"reason": format!("a\nb{}", "x".repeat(999))}), NOW);
        assert!(!text.contains('\n') && text.len() < 300);
    }
}
