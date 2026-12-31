use anyhow::{Result, bail};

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

pub fn resolve(name: &str, members: &[String]) -> Result<String> {
    let wanted = name.trim_start_matches('@').to_lowercase();
    let found: Vec<&String> = members
        .iter()
        .filter(|id| id[1..].to_lowercase() == wanted || localpart(id).to_lowercase() == wanted)
        .collect();
    match found[..] {
        [only] => Ok(only.clone()),
        [] => bail!(
            "not sent: nobody called {name} is in the room. Members: {}",
            members.join(", ")
        ),
        _ => bail!("not sent: {name} fits several members; use the full id, like @name:server"),
    }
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

    fn members() -> Vec<String> {
        ["@ann:a.org", "@bob:a.org", "@bob:b.org"]
            .map(String::from)
            .to_vec()
    }

    #[test]
    fn a_short_name_finds_its_member() {
        assert_eq!(resolve("@Ann", &members()).unwrap(), "@ann:a.org");
        assert_eq!(resolve("bob:b.org", &members()).unwrap(), "@bob:b.org");
    }

    #[test]
    fn an_unknown_or_ambiguous_name_is_refused() {
        assert!(resolve("carol", &members()).is_err());
        assert!(resolve("bob", &members()).is_err());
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
