use anyhow::{Context, Result};
use std::{fs, io, path::Path, thread, time::Duration};

const ATTEMPTS: u32 = 20;
const PAUSE: Duration = Duration::from_millis(50);

pub fn write_whole(path: &Path, bytes: &[u8]) -> Result<()> {
    let partial = path.with_extension("partial");
    while_others_hold_it(|| fs::write(&partial, bytes))
        .and_then(|()| while_others_hold_it(|| fs::rename(&partial, path)))
        .with_context(|| format!("cannot write {}", path.display()))
}

pub fn remove(path: &Path) -> Result<()> {
    while_others_hold_it(|| fs::remove_file(path))
        .with_context(|| format!("cannot delete {}", path.display()))
}

pub fn age(path: &Path) -> Duration {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|changed| changed.elapsed().ok())
        .unwrap_or_default()
}

fn while_others_hold_it(action: impl Fn() -> io::Result<()>) -> io::Result<()> {
    for _ in 1..ATTEMPTS {
        match action() {
            Err(error) if error.kind() != io::ErrorKind::NotFound => thread::sleep(PAUSE),
            result => return result,
        }
    }
    action()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_short_refusal_is_waited_out() {
        let calls = Cell::new(0);
        let result = while_others_hold_it(|| {
            calls.set(calls.get() + 1);
            if calls.get() < 3 {
                Err(io::ErrorKind::PermissionDenied.into())
            } else {
                Ok(())
            }
        });
        assert!(result.is_ok());
        assert_eq!(calls.get(), 3);
    }

    #[test]
    fn a_lasting_refusal_is_reported() {
        assert!(while_others_hold_it(|| Err(io::ErrorKind::PermissionDenied.into())).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_file_another_program_holds_is_replaced_once_it_lets_go() {
        use std::os::windows::fs::OpenOptionsExt;
        let path = std::env::temp_dir().join(format!("talk-held-{}", std::process::id()));
        fs::write(&path, "old").unwrap();
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let other = path.with_extension("other");
        fs::write(&other, "new").unwrap();
        assert!(fs::rename(&other, &path).is_err());
        let holder = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        write_whole(&path, b"new").unwrap();
        holder.join().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        fs::remove_file(path).unwrap();
        fs::remove_file(other).unwrap();
    }
}
