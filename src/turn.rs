use anyhow::{Result, bail};
use std::{
    fs::{File, OpenOptions, TryLockError},
    path::PathBuf,
    time::{Duration, Instant},
};

use crate::{files::write_whole, home::Home};

pub struct Turn {
    _lock: File,
    owner_file: PathBuf,
    name: String,
}

impl Turn {
    pub async fn take_over(home: &Home, patience: Duration) -> Result<Self> {
        let owner_file = home.path("owner");
        let name = format!("{}-{:?}", std::process::id(), std::time::SystemTime::now());
        write_whole(&owner_file, name.as_bytes())?;
        let lock = lock_file(home)?;
        let started = Instant::now();
        loop {
            match lock.try_lock() {
                Ok(()) => {
                    return Ok(Self {
                        _lock: lock,
                        owner_file,
                        name,
                    });
                }
                Err(TryLockError::WouldBlock) if started.elapsed() < patience => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                Err(TryLockError::WouldBlock) => {
                    bail!("another talk process holds the keys and does not let go")
                }
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        }
    }

    pub fn is_free(home: &Home) -> Result<bool> {
        match lock_file(home)?.try_lock() {
            Ok(()) => Ok(true),
            Err(TryLockError::WouldBlock) => Ok(false),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    pub fn is_over(&self) -> bool {
        std::fs::read_to_string(&self.owner_file).is_ok_and(|owner| owner != self.name)
    }
}

fn lock_file(home: &Home) -> Result<File> {
    Ok(OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.path("lock"))?)
}
