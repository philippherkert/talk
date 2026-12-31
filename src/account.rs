use anyhow::{Context, Result, bail, ensure};
use matrix_sdk::{
    Client, Room, RoomState,
    authentication::matrix::MatrixSession,
    config::{RequestConfig, SyncSettings},
    ruma::OwnedRoomId,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::{code::JoinCode, home::Home, inbox::Inbox};

const LOGIN: &str = "login.json";
const INBOX: &str = "inbox.json";
const KEYS: &str = "keys";

#[derive(Serialize, Deserialize)]
struct Login {
    server: String,
    room: OwnedRoomId,
    session: MatrixSession,
    fingerprint: String,
}

pub struct Account {
    pub client: Client,
    pub room: Room,
    pub user: String,
}

pub fn has_joined(home: &Home) -> bool {
    home.path(LOGIN).exists()
}

pub async fn join(home: &Home, code: &JoinCode) -> Result<Account> {
    ensure!(
        !has_joined(home),
        "this computer already has a login; run `talk leave` first if you want to replace it"
    );
    forget_keys(home)?;
    let client = connect(home, &code.server).await?;
    client
        .matrix_auth()
        .login_token(&code.token)
        .initial_device_display_name("talk")
        .send()
        .await
        .context("the server did not accept the code: it was used already or has expired; ask for a new one")?;
    let login = Login {
        server: code.server.clone(),
        room: code.room.parse()?,
        session: client
            .matrix_auth()
            .session()
            .context("the server returned no session")?,
        fingerprint: fingerprint(&client).await?,
    };
    home.save(LOGIN, &login)?;
    enter(home, client, login.room).await
}

pub async fn resume(home: &Home) -> Result<Account> {
    let login: Login = home
        .load(LOGIN)?
        .context("not joined yet: run `talk join <code>`")?;
    ensure!(
        home.path(KEYS).exists(),
        "the encryption keys are gone; run `talk leave` and join with a new code"
    );
    let client = connect(home, &login.server).await?;
    client.restore_session(login.session).await?;
    ensure!(
        fingerprint(&client).await? == login.fingerprint,
        "the encryption keys do not belong to this login; run `talk leave` and join with a new code"
    );
    enter(home, client, login.room).await
}

pub async fn leave(home: &Home) -> Result<()> {
    if let Some(login) = home.load::<Login>(LOGIN)? {
        let client = connect(home, &login.server).await?;
        client.restore_session(login.session).await?;
        if let Err(error) = client.matrix_auth().logout().await {
            eprintln!("the server did not confirm the logout: {error}");
        }
    }
    for name in [LOGIN, INBOX, "status.json"] {
        let path = home.path(name);
        if path.exists() {
            std::fs::remove_file(path)?;
        }
    }
    let messages = home.path("messages");
    if messages.exists() {
        std::fs::remove_dir_all(messages)?;
    }
    forget_keys(home)
}

pub fn load_inbox(home: &Home) -> Result<Inbox> {
    home.load(INBOX)?
        .context("the reading position is missing; run `talk leave` and join with a new code")
}

pub fn save_inbox(home: &Home, inbox: &Inbox) -> Result<()> {
    home.save(INBOX, inbox)
}

async fn enter(home: &Home, client: Client, room_id: OwnedRoomId) -> Result<Account> {
    if home.load::<Inbox>(INBOX)?.is_none() {
        client
            .encryption()
            .bootstrap_cross_signing_if_needed(None)
            .await
            .context("the server did not accept this device's signature")?;
        client.join_room_by_id(&room_id).await.context(
            "the server did not let this account into the room; ask whoever gave you the code",
        )?;
        let start = client.sync_once(SyncSettings::new()).await?;
        save_inbox(
            home,
            &Inbox {
                cursor: start.next_batch,
                ..Inbox::default()
            },
        )?;
    }
    let room = client
        .get_room(&room_id)
        .context("the room of this login is unknown")?;
    if room.state() != RoomState::Joined {
        bail!("this account is no longer in the room");
    }
    ensure!(
        room.latest_encryption_state().await?.is_encrypted(),
        "the room is not encrypted; talk does not send readable text to a server"
    );
    let user = client.user_id().context("no user id")?.to_string();
    Ok(Account { client, room, user })
}

async fn connect(home: &Home, server: &str) -> Result<Client> {
    let requests = RequestConfig::new()
        .timeout(Duration::from_secs(30))
        .retry_limit(2);
    Client::builder()
        .homeserver_url(server)
        .request_config(requests)
        .sqlite_store(home.path(KEYS), None)
        .build()
        .await
        .with_context(|| format!("cannot reach {server}"))
}

async fn fingerprint(client: &Client) -> Result<String> {
    client
        .encryption()
        .ed25519_key()
        .await
        .context("this device has no encryption key")
}

fn forget_keys(home: &Home) -> Result<()> {
    let path = home.path(KEYS);
    if path.exists() {
        std::fs::remove_dir_all(path)?;
    }
    Ok(())
}
