use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};

const PREFIX: &str = "talk1_";

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinCode {
    pub server: String,
    pub rooms: Vec<String>,
    pub token: String,
}

impl JoinCode {
    pub fn encode(&self) -> Result<String> {
        self.check()?;
        Ok(format!(
            "{PREFIX}{}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(self)?)
        ))
    }

    pub fn decode(text: &str) -> Result<Self> {
        let compact: String = text.split_whitespace().collect();
        let payload = compact
            .strip_prefix(PREFIX)
            .with_context(|| format!("this is not a talk code: it must start with {PREFIX}"))?;
        let bytes = URL_SAFE_NO_PAD
            .decode(payload)
            .context("the code is damaged; copy it again in full")?;
        let code: Self =
            serde_json::from_slice(&bytes).context("the code is damaged; copy it again in full")?;
        code.check()?;
        Ok(code)
    }

    fn check(&self) -> Result<()> {
        ensure!(
            self.server.starts_with("https://") || is_loopback(&self.server),
            "the server address in the code must start with https://"
        );
        ensure!(
            !self.rooms.is_empty() && self.rooms.iter().all(|room| room.starts_with('!')),
            "the code must name each room by its id, which starts with !"
        );
        ensure!(!self.token.is_empty(), "the code holds no login token");
        Ok(())
    }
}

fn is_loopback(server: &str) -> bool {
    server
        .strip_prefix("http://127.0.0.1:")
        .is_some_and(|port| port.trim_end_matches('/').parse::<u16>().is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(server: &str) -> JoinCode {
        JoinCode {
            server: server.into(),
            rooms: vec!["!room:example.org".into()],
            token: "syl_secret".into(),
        }
    }

    #[test]
    fn survives_the_line_breaks_a_messenger_adds() {
        let code = sample("https://example.org");
        let mut text = code.encode().unwrap();
        text.insert_str(20, "\r\n  ");
        assert_eq!(JoinCode::decode(&text).unwrap(), code);
    }

    #[test]
    fn a_truncated_code_is_refused() {
        let text = sample("https://example.org").encode().unwrap();
        assert!(JoinCode::decode(&text[..text.len() - 5]).is_err());
    }

    #[test]
    fn foreign_text_is_refused() {
        assert!(JoinCode::decode("hello").is_err());
    }

    #[test]
    fn the_token_never_travels_unencrypted() {
        for server in [
            "http://example.org",
            "http://127.0.0.1:80@example.org",
            "http://127.0.0.1:x",
        ] {
            assert!(sample(server).encode().is_err(), "{server}");
        }
        assert!(sample("http://127.0.0.1:8008").encode().is_ok());
    }
}
