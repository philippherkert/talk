use anyhow::{Context, Result, ensure};
use matrix_sdk::{
    Client, Room, RoomState,
    authentication::matrix::MatrixSession,
    config::{RequestConfig, SyncSettings},
    ruma::OwnedRoomId,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::time::Duration;

use crate::{code::JoinCode, home::Home, inbox::Inbox};

const LOGIN: &str = "login.json";
const INBOX: &str = "inbox.json";
const KEYS: &str = "keys";

#[derive(Serialize, Deserialize)]
struct Login {
    server: String,
    #[serde(alias = "room", deserialize_with = "one_or_many")]
    rooms: Vec<OwnedRoomId>,
    session: MatrixSession,
    fingerprint: String,
}

pub struct Account {
    pub client: Client,
    pub rooms: Vec<OwnedRoomId>,
    pub user: String,
}

pub fn has_joined(home: &Home) -> bool {
    home.path(LOGIN).exists()
}

pub async fn join(home: &Home, code: &JoinCode) -> Result<Account> {
    ensure!(
        !has_joined(home),
        "this project already has a login; `talk enter <room>` adds a room, `talk leave` removes the login"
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
        rooms: code
            .rooms
            .iter()
            .map(|room| Ok(room.parse()?))
            .collect::<Result<_>>()?,
        session: client
            .matrix_auth()
            .session()
            .context("the server returned no session")?,
        fingerprint: fingerprint(&client).await?,
    };
    home.save(LOGIN, &login)?;
    enter(home, client, login.rooms).await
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
    enter(home, client, login.rooms).await
}

pub async fn leave(home: &Home) -> Result<()> {
    if let Some(login) = home.load::<Login>(LOGIN)? {
        let client = connect(home, &login.server).await?;
        client.restore_session(login.session).await?;
        if let Err(error) = client.matrix_auth().logout().await {
            eprintln!("the server did not confirm the logout: {error}");
        }
    }
    for name in [LOGIN, INBOX, "status.json", crate::log::FILE] {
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

async fn enter(home: &Home, client: Client, rooms: Vec<OwnedRoomId>) -> Result<Account> {
    if home.load::<Inbox>(INBOX)?.is_none() {
        client
            .encryption()
            .bootstrap_cross_signing_if_needed(None)
            .await
            .context("the server did not accept this device's signature")?;
        for room in &rooms {
            client
                .join_room_by_id(room)
                .await
                .with_context(|| refused(room))?;
        }
        let start = client.sync_once(SyncSettings::new()).await?;
        for room in &rooms {
            usable(&client, room).await?;
        }
        save_inbox(
            home,
            &Inbox {
                cursor: start.next_batch,
                ..Inbox::default()
            },
        )?;
    }
    let user = client.user_id().context("no user id")?.to_string();
    Ok(Account {
        client,
        rooms,
        user,
    })
}

pub async fn add_room(home: &Home, client: &Client, room: &OwnedRoomId) -> Result<()> {
    client
        .join_room_by_id(room)
        .await
        .with_context(|| refused(room))?;
    let mut login: Login = home.load(LOGIN)?.context("not joined yet")?;
    if !login.rooms.contains(room) {
        login.rooms.push(room.clone());
        home.save(LOGIN, &login)?;
    }
    Ok(())
}

pub async fn usable(client: &Client, id: &OwnedRoomId) -> Result<Room> {
    let room = client
        .get_room(id)
        .context("the server does not show this room")?;
    ensure!(
        room.state() == RoomState::Joined,
        "this account is no longer in the room"
    );
    ensure!(
        room.latest_encryption_state().await?.is_encrypted(),
        "the room is not encrypted; talk does not send readable text to a server"
    );
    Ok(room)
}

fn refused(room: &OwnedRoomId) -> String {
    format!("the server did not let this account into {room}; ask whoever runs the room")
}

fn one_or_many<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<OwnedRoomId>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Rooms {
        One(OwnedRoomId),
        Many(Vec<OwnedRoomId>),
    }
    Ok(match Rooms::deserialize(input)? {
        Rooms::One(room) => vec![room],
        Rooms::Many(rooms) => rooms,
    })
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
