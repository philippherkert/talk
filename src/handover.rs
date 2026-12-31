use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::{Duration, Instant},
};

use crate::{files::remove, home::Home, turn::Turn};

const RUNNING: &str = "listener.json";
const SUCCESSOR: &str = "successor.json";
const PATIENCE: Duration = Duration::from_secs(60);
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Serialize, Deserialize)]
struct Running {
    version: String,
}

#[derive(Serialize, Deserialize)]
struct Successor {
    program: PathBuf,
}

pub fn announce(home: &Home) -> Result<()> {
    if home.path(SUCCESSOR).exists() {
        remove(&home.path(SUCCESSOR))?;
    }
    home.save(
        RUNNING,
        &Running {
            version: VERSION.into(),
        },
    )
}

pub async fn replace_older_listener(home: &Home) -> Result<()> {
    if !is_older_running(home) || Turn::is_free(home)? {
        return Ok(());
    }
    let program = std::env::current_exe()?;
    home.save(SUCCESSOR, &Successor { program })?;
    let started = Instant::now();
    while is_older_running(home) || !home.status().is_some_and(|status| status.is_fresh()) {
        if started.elapsed() > PATIENCE {
            bail!(
                "the running listener is an older version and did not hand over; restart Claude Code"
            );
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Ok(())
}

pub async fn successor(home: &Home) -> PathBuf {
    loop {
        if let Ok(Some(successor)) = home.load::<Successor>(SUCCESSOR)
            && successor.program.is_file()
        {
            return successor.program;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

pub fn continue_as(program: &Path, project: &Path) -> Result<ExitCode> {
    let mut command = Command::new(program);
    command.arg("listen").arg("--project").arg(project);
    run_instead(command).with_context(|| format!("cannot start {}", program.display()))
}

#[cfg(unix)]
fn run_instead(mut command: Command) -> Result<ExitCode> {
    use std::os::unix::process::CommandExt;
    Err(command.exec().into())
}

#[cfg(not(unix))]
fn run_instead(mut command: Command) -> Result<ExitCode> {
    let success = command.status()?.success();
    Ok(if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn is_older_running(home: &Home) -> bool {
    let running = home.load::<Running>(RUNNING).ok().flatten();
    running.is_some_and(|running| numbers(&running.version) < numbers(VERSION))
}

fn numbers(version: &str) -> Vec<u32> {
    version
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_number() {
        assert!(numbers("0.2.9") < numbers("0.2.10"));
        assert!(numbers("0.9.0") < numbers("0.10.0"));
        assert!(numbers("1.0.0") > numbers("0.99.99"));
    }
}
