use anyhow::{Context, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{archive::Archive, files::write_whole, outbox::Outbox};

const HEARTBEAT_LIMIT: Duration = Duration::from_secs(60);

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Status {
    pub at: u64,
    pub user: String,
    pub room: String,
    pub members: Vec<String>,
    pub last_delivered: Option<String>,
    pub undecryptable: usize,
    pub problem: Option<String>,
}

impl Status {
    pub fn is_fresh(&self) -> bool {
        unix_now().saturating_sub(self.at) < HEARTBEAT_LIMIT.as_secs()
    }
}

pub struct Home {
    root: PathBuf,
}

impl Home {
    pub fn locate() -> Result<Self> {
        let root = match env::var_os("TALK_HOME") {
            Some(path) => PathBuf::from(path),
            None => dirs::data_local_dir()
                .context("cannot find this user's data folder; set TALK_HOME")?
                .join("talk"),
        };
        create_private_dir(&root)?;
        Ok(Self { root })
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    pub fn outbox(&self) -> Result<Outbox> {
        Outbox::open(self.path("outbox"))
    }

    pub fn archive(&self) -> Result<Archive> {
        Archive::open(self.path("messages"))
    }

    pub fn status(&self) -> Result<Option<Status>> {
        self.load("status.json")
    }

    pub fn load<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>> {
        let path = self.path(name);
        if !path.exists() {
            return Ok(None);
        }
        let bytes = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .with_context(|| format!("{} is damaged", path.display()))
    }

    pub fn save<T: Serialize>(&self, name: &str, value: &T) -> Result<()> {
        write_whole(&self.path(name), &serde_json::to_vec(value)?)
    }
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(unix)]
fn create_private_dir(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(path).with_context(|| format!("cannot create {}", path.display()))?;
    Ok(fs::set_permissions(
        path,
        fs::Permissions::from_mode(0o700),
    )?)
}

#[cfg(not(unix))]
fn create_private_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).with_context(|| format!("cannot create {}", path.display()))
}
