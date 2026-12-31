use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{
    files::{age, remove, write_whole},
    home::Home,
};

const PROJECT: &str = "project.json";
const SESSION_VARIABLE: &str = "CLAUDE_CODE_SESSION_ID";
const SESSION_LIFETIME: Duration = Duration::from_secs(60 * 24 * 60 * 60);

#[derive(Serialize, Deserialize)]
struct Project {
    folder: PathBuf,
}

pub struct Homes {
    base: PathBuf,
    fixed: bool,
}

impl Homes {
    pub fn open() -> Result<Self> {
        if let Some(path) = env::var_os("TALK_HOME") {
            return Ok(Self {
                base: path.into(),
                fixed: true,
            });
        }
        let base = match env::var_os("TALK_DATA") {
            Some(path) => path.into(),
            None => dirs::data_local_dir()
                .context("cannot find this user's data folder; set TALK_HOME")?
                .join("talk"),
        };
        Ok(Self { base, fixed: false })
    }

    pub fn current(&self) -> Result<Home> {
        if self.fixed {
            return Home::open(self.base.clone());
        }
        if let Some(home) = self.of_session()? {
            return Ok(home);
        }
        let here = env::current_dir()?;
        self.around(&here)?.with_context(|| {
            format!(
                "no login belongs to {}; go to the project folder that joined, or join from here",
                here.display()
            )
        })
    }

    pub fn for_joining(&self, folder: &Path) -> Result<Home> {
        if self.fixed {
            return Home::open(self.base.clone());
        }
        let folder = canonical(folder)?;
        match self.at(&folder)? {
            Some(home) => Ok(home),
            None => self.create(&folder),
        }
    }

    pub fn for_listening(&self, folder: &Path) -> Result<Option<Home>> {
        if self.fixed {
            return Home::open(self.base.clone()).map(Some);
        }
        let folder = canonical(folder)?;
        let home = match self.around(&folder)? {
            Some(home) => home,
            None => match self.unclaimed()? {
                Some(home) => {
                    home.save(PROJECT, &Project { folder })?;
                    home
                }
                None => return Ok(None),
            },
        };
        self.remember_session(&home)?;
        Ok(Some(home))
    }

    fn all(&self) -> Result<Vec<(PathBuf, Home)>> {
        let mut roots = vec![self.base.clone()];
        let projects = self.base.join("projects");
        if projects.is_dir() {
            for entry in fs::read_dir(projects)? {
                roots.push(entry?.path());
            }
        }
        let mut homes = vec![];
        for root in roots.into_iter().filter(|root| root.join(PROJECT).exists()) {
            let home = Home::open(root)?;
            if let Some(project) = home.load::<Project>(PROJECT)? {
                homes.push((project.folder, home));
            }
        }
        Ok(homes)
    }

    fn at(&self, folder: &Path) -> Result<Option<Home>> {
        let found = self.all()?.into_iter().find(|(owner, _)| owner == folder);
        Ok(found.map(|(_, home)| home))
    }

    fn around(&self, folder: &Path) -> Result<Option<Home>> {
        let folder = canonical(folder)?;
        let closest = self
            .all()?
            .into_iter()
            .filter(|(owner, _)| folder.starts_with(owner))
            .max_by_key(|(owner, _)| owner.components().count());
        Ok(closest.map(|(_, home)| home))
    }

    fn unclaimed(&self) -> Result<Option<Home>> {
        let is_login = self.base.join("login.json").exists();
        if is_login && !self.base.join(PROJECT).exists() {
            return Home::open(self.base.clone()).map(Some);
        }
        Ok(None)
    }

    fn create(&self, folder: &Path) -> Result<Home> {
        let projects = self.base.join("projects");
        fs::create_dir_all(&projects)?;
        for number in 1..10_000 {
            let root = projects.join(number.to_string());
            if fs::create_dir(&root).is_ok() {
                let home = Home::open(root)?;
                home.save(
                    PROJECT,
                    &Project {
                        folder: folder.to_owned(),
                    },
                )?;
                return Ok(home);
            }
        }
        bail!("cannot create a login folder in {}", projects.display())
    }

    fn of_session(&self) -> Result<Option<Home>> {
        let Some(file) = self.session_file() else {
            return Ok(None);
        };
        let Ok(root) = fs::read_to_string(file) else {
            return Ok(None);
        };
        let root = PathBuf::from(root);
        if root.join(PROJECT).exists() {
            return Home::open(root).map(Some);
        }
        Ok(None)
    }

    fn remember_session(&self, home: &Home) -> Result<()> {
        let Some(file) = self.session_file() else {
            return Ok(());
        };
        let sessions = self.base.join("sessions");
        fs::create_dir_all(&sessions)?;
        for entry in fs::read_dir(&sessions)? {
            let path = entry?.path();
            if age(&path) > SESSION_LIFETIME {
                remove(&path)?;
            }
        }
        let root = home.root().to_str().context("unreadable folder name")?;
        write_whole(&file, root.as_bytes())
    }

    fn session_file(&self) -> Option<PathBuf> {
        let id = env::var(SESSION_VARIABLE).ok()?;
        let is_plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        is_plain.then(|| self.base.join("sessions").join(id))
    }
}

fn canonical(folder: &Path) -> Result<PathBuf> {
    fs::canonicalize(folder).with_context(|| format!("cannot open {}", folder.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> (Homes, PathBuf) {
        let root = env::temp_dir().join(format!("talk-homes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("shop/src")).unwrap();
        fs::create_dir_all(root.join("shop/garden/src")).unwrap();
        fs::create_dir_all(root.join("shopping")).unwrap();
        let homes = Homes {
            base: root.join("data"),
            fixed: false,
        };
        (homes, fs::canonicalize(root).unwrap())
    }

    #[test]
    fn each_project_has_its_own_login() {
        let (homes, root) = scratch("own");
        let shop = homes.for_joining(&root.join("shop")).unwrap();
        let garden = homes.for_joining(&root.join("shop/garden")).unwrap();
        assert_ne!(shop.root(), garden.root());
        let again = homes.for_joining(&root.join("shop")).unwrap();
        assert_eq!(shop.root(), again.root());
    }

    #[test]
    fn a_folder_inside_a_project_uses_the_closest_login() {
        let (homes, root) = scratch("closest");
        let shop = homes.for_joining(&root.join("shop")).unwrap();
        let garden = homes.for_joining(&root.join("shop/garden")).unwrap();
        let found = |folder: &str| homes.around(&root.join(folder)).unwrap().unwrap();
        assert_eq!(found("shop/src").root(), shop.root());
        assert_eq!(found("shop/garden/src").root(), garden.root());
    }

    #[test]
    fn a_foreign_folder_has_no_login() {
        let (homes, root) = scratch("foreign");
        homes.for_joining(&root.join("shop")).unwrap();
        assert!(homes.around(&root.join("shopping")).unwrap().is_none());
        assert!(homes.around(&root).unwrap().is_none());
    }

    #[test]
    fn a_login_from_before_projects_goes_to_the_first_listener_only() {
        let (homes, root) = scratch("before");
        fs::create_dir_all(&homes.base).unwrap();
        fs::write(homes.base.join("login.json"), "{}").unwrap();
        let first = homes.for_listening(&root.join("shop")).unwrap().unwrap();
        assert_eq!(first.root(), homes.base);
        assert!(
            homes
                .for_listening(&root.join("shopping"))
                .unwrap()
                .is_none()
        );
    }
}
