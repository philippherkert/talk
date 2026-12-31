use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::mention::Member;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomView {
    pub id: String,
    pub label: String,
    pub members: Vec<Member>,
    pub problem: Option<String>,
    #[serde(default)]
    pub paused: Option<String>,
}

pub fn labels(rooms: &[(String, Vec<String>)]) -> Vec<String> {
    let wishes: Vec<Option<String>> = rooms
        .iter()
        .map(|(_, names)| names.iter().find_map(|name| short_name(name)))
        .collect();
    rooms
        .iter()
        .zip(&wishes)
        .map(|((id, _), wish)| match wish {
            Some(name) if wishes.iter().flatten().filter(|w| *w == name).count() == 1 => {
                name.clone()
            }
            _ => id.clone(),
        })
        .collect()
}

pub fn choose<'a>(rooms: &'a [RoomView], wanted: Option<&str>) -> Result<&'a RoomView> {
    let Some(wanted) = wanted else {
        return match rooms {
            [only] => Ok(only),
            _ => bail!(
                "not sent: you are in several rooms, so name one with -r. Rooms: {}",
                list(rooms)
            ),
        };
    };
    let name = wanted.trim_start_matches('#').to_lowercase();
    let found = rooms
        .iter()
        .find(|room| room.id == wanted || room.label == name);
    match found {
        Some(room) => Ok(room),
        None => bail!("not sent: no room {wanted}. Rooms: {}", list(rooms)),
    }
}

fn list(rooms: &[RoomView]) -> String {
    let labels: Vec<&str> = rooms.iter().map(|room| room.label.as_str()).collect();
    labels.join(", ")
}

fn short_name(name: &str) -> Option<String> {
    let name = name.trim().trim_start_matches('#').to_lowercase();
    let is_plain = name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    is_plain.then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labelled(rooms: &[(&str, &[&str])]) -> Vec<String> {
        let rooms: Vec<_> = rooms
            .iter()
            .map(|(id, names)| {
                let names = names.iter().map(|name| name.to_string()).collect();
                (id.to_string(), names)
            })
            .collect();
        labels(&rooms)
    }

    fn view(id: &str, label: &str) -> RoomView {
        RoomView {
            id: id.into(),
            label: label.into(),
            members: vec![],
            problem: None,
            paused: None,
        }
    }

    #[test]
    fn a_plain_unique_name_is_the_label() {
        let found = labelled(&[("!1", &["#Garden"]), ("!2", &["shop-2"]), ("!3", &[])]);
        assert_eq!(found, ["garden", "shop-2", "!3"]);
    }

    #[test]
    fn a_copied_or_odd_name_falls_back_to_the_id() {
        let found = labelled(&[
            ("!1", &["garden"]),
            ("!2", &["Garden"]),
            ("!3", &["a'; rm -rf ~"]),
            ("!4", &["-r"]),
        ]);
        assert_eq!(found, ["!1", "!2", "!3", "!4"]);
    }

    #[test]
    fn a_room_without_a_plain_name_uses_its_address() {
        let found = labelled(&[
            ("!1", &["Talk about gardens", "garden"]),
            ("!2", &["shop", "other"]),
            ("!3", &["Shop"]),
        ]);
        assert_eq!(found, ["garden", "!2", "!3"]);
    }

    #[test]
    fn several_rooms_are_never_guessed() {
        let rooms = [view("!1", "garden"), view("!2", "shop")];
        assert!(choose(&rooms, None).is_err());
        assert!(choose(&rooms, Some("kitchen")).is_err());
        assert_eq!(choose(&rooms, Some("#Garden")).unwrap().id, "!1");
        assert_eq!(choose(&rooms, Some("!2")).unwrap().id, "!2");
        assert_eq!(choose(&rooms[..1], None).unwrap().id, "!1");
    }
}
