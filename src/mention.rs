use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Member {
    pub id: String,
    pub display_name: Option<String>,
}

impl Member {
    pub fn describe(&self) -> String {
        match &self.display_name {
            Some(name) if name != localpart(&self.id) => format!("{} ({name})", self.id),
            _ => self.id.clone(),
        }
    }

    fn is_called(&self, wanted: &str) -> bool {
        let shown = self.display_name.as_deref().unwrap_or_default();
        localpart(&self.id).to_lowercase() == wanted || shown.trim().to_lowercase() == wanted
    }
}

pub struct Rendered {
    pub body: String,
    pub html: String,
    pub mentions: Vec<String>,
}

pub fn render(text: &str, to: &[String]) -> Rendered {
    if to.is_empty() {
        return Rendered {
            body: text.to_owned(),
            html: escape(text),
            mentions: vec![],
        };
    }
    let names: Vec<&str> = to.iter().map(|id| localpart(id)).collect();
    let links: Vec<String> = to.iter().map(|id| link(id)).collect();
    Rendered {
        body: format!("{}: {text}", names.join(" ")),
        html: format!("{}: {}", links.join(" "), escape(text)),
        mentions: to.to_vec(),
    }
}

pub fn resolve(name: &str, members: &[Member]) -> Result<String> {
    let wanted = name.trim_start_matches('@').to_lowercase();
    if let Some(exact) = members.iter().find(|m| m.id[1..].to_lowercase() == wanted) {
        return Ok(exact.id.clone());
    }
    let found: Vec<&Member> = members.iter().filter(|m| m.is_called(&wanted)).collect();
    match found[..] {
        [only] => Ok(only.id.clone()),
        [] => bail!(
            "not sent: nobody called {name} is in the room. Members: {}",
            list(members.iter())
        ),
        _ => bail!(
            "not sent: {name} fits several members, use the id of the one you mean: {}",
            list(found.into_iter())
        ),
    }
}

fn list<'a>(members: impl Iterator<Item = &'a Member>) -> String {
    members.map(Member::describe).collect::<Vec<_>>().join(", ")
}

fn localpart(id: &str) -> &str {
    id.trim_start_matches('@').split(':').next().unwrap_or(id)
}

fn link(id: &str) -> String {
    format!(
        r#"<a href="https://matrix.to/#/{}">{}</a>"#,
        escape(id),
        escape(localpart(id))
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\n', "<br/>")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn members() -> Vec<Member> {
        [
            ("@ann:a.org", None),
            ("@bob:a.org", Some("Bob")),
            ("@bob:b.org", None),
            ("@carol:a.org", None),
            ("@x17:b.org", Some("Carol")),
            ("@y18:b.org", Some("Dave")),
        ]
        .map(|(id, name)| Member {
            id: id.into(),
            display_name: name.map(String::from),
        })
        .to_vec()
    }

    #[test]
    fn a_short_name_a_shown_name_or_an_id_finds_its_member() {
        for (name, id) in [
            ("@Ann", "@ann:a.org"),
            ("bob:b.org", "@bob:b.org"),
            ("dave", "@y18:b.org"),
            ("@carol:a.org", "@carol:a.org"),
        ] {
            assert_eq!(resolve(name, &members()).unwrap(), id);
        }
    }

    #[test]
    fn a_name_that_fits_two_members_is_refused_and_lists_both() {
        let error = resolve("carol", &members()).unwrap_err().to_string();
        assert!(error.contains("@carol:a.org"), "{error}");
        assert!(error.contains("@x17:b.org (Carol)"), "{error}");
        assert!(resolve("bob", &members()).is_err());
        assert!(resolve("eve", &members()).is_err());
    }

    #[test]
    fn a_mention_has_both_the_field_and_the_link() {
        let out = render("1 < 2\nok", &["@ann:a.org".into()]);
        assert_eq!(out.mentions, ["@ann:a.org"]);
        assert_eq!(out.body, "ann: 1 < 2\nok");
        assert_eq!(
            out.html,
            r#"<a href="https://matrix.to/#/@ann:a.org">ann</a>: 1 &lt; 2<br/>ok"#
        );
    }
}
