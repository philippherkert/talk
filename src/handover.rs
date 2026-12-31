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
pub const ENDS_WITH_PARENT: &str = "--ends-with-parent";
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
    command.arg(ENDS_WITH_PARENT);
    run_below(command)
}

#[cfg(any(test, not(unix)))]
fn run_below(mut command: Command) -> Result<ExitCode> {
    let mut successor = command.stdin(std::process::Stdio::piped()).spawn()?;
    let _open_while_this_program_lives = successor.stdin.take();
    Ok(if successor.wait()?.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

pub fn end_with_parent() {
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        std::process::exit(0);
    });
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
    use std::{fs::File, process::Stdio, thread::sleep};

    const ROLE: &str = "TALK_TEST_ROLE";
    const LOCK: &str = "TALK_TEST_LOCK";
    const THIS_TEST: &str = "handover::tests::the_new_program_ends_when_the_old_one_is_killed";

    fn play(role: &str, lock: &Path) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", THIS_TEST, "--nocapture"]);
        command.env(ROLE, role).env(LOCK, lock);
        command
    }

    fn becomes(lock: &File, wanted_free: bool) -> bool {
        (0..100).any(|_| {
            let is_free = lock.try_lock().is_ok();
            if is_free {
                lock.unlock().unwrap();
            }
            sleep(Duration::from_millis(100));
            is_free == wanted_free
        })
    }

    #[test]
    fn the_new_program_ends_when_the_old_one_is_killed() {
        let path = std::env::var_os(LOCK).map_or_else(
            || std::env::temp_dir().join(format!("talk-parent-{}", std::process::id())),
            PathBuf::from,
        );
        let lock = File::create(&path).unwrap();
        match std::env::var(ROLE).as_deref() {
            Ok("old") => {
                let _ = run_below(play("new", &path)).unwrap();
            }
            Ok(_) => {
                lock.lock().unwrap();
                end_with_parent();
                sleep(Duration::from_secs(30));
            }
            Err(_) => {
                let mut old = play("old", &path).stdin(Stdio::null()).spawn().unwrap();
                assert!(becomes(&lock, false), "the new program did not start");
                sleep(Duration::from_secs(1));
                assert!(lock.try_lock().is_err(), "the new program ended too early");
                old.kill().unwrap();
                old.wait().unwrap();
                assert!(becomes(&lock, true), "the new program is still running");
                std::fs::remove_file(path).unwrap();
            }
        }
    }

    #[test]
    fn versions_are_compared_by_number() {
        assert!(numbers("0.2.9") < numbers("0.2.10"));
        assert!(numbers("0.9.0") < numbers("0.10.0"));
        assert!(numbers("1.0.0") > numbers("0.99.99"));
    }
}
