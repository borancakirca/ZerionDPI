//! Which apps ZerionDPI looks after. The other one is left alone completely.

use crate::lang::tr;
use crate::{log, probe};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Apps {
    #[default]
    Both,
    Discord,
    Roblox,
}

impl Apps {
    pub const ALL: [Apps; 3] = [Apps::Both, Apps::Discord, Apps::Roblox];

    pub fn discord(self) -> bool {
        self != Apps::Roblox
    }

    pub fn roblox(self) -> bool {
        self != Apps::Discord
    }

    pub fn name(self) -> &'static str {
        match self {
            Apps::Both => "Discord ve Roblox",
            Apps::Discord => "Sadece Discord",
            Apps::Roblox => "Sadece Roblox",
        }
    }

    /// The name in the chosen language; `name` is what is saved.
    pub fn label(self) -> &'static str {
        match self {
            Apps::Both => tr(self.name(), "Discord and Roblox"),
            Apps::Discord => tr(self.name(), "Only Discord"),
            Apps::Roblox => tr(self.name(), "Only Roblox"),
        }
    }

    /// The servers that a bypass method has to open.
    pub fn servers(self) -> &'static [&'static str] {
        if self.discord() {
            probe::DISCORD
        } else {
            probe::ROBLOX
        }
    }

    /// The choice of last time, or both.
    pub fn load() -> Apps {
        path().map(|p| read(&p)).unwrap_or_default()
    }

    pub fn save(self) -> io::Result<()> {
        let path = path().ok_or(io::ErrorKind::NotFound)?;
        write(&path, self)
    }
}

/// Next to the log, in the folder that uninstalling removes.
fn path() -> Option<PathBuf> {
    Some(log::default_path()?.with_file_name("uygulamalar.txt"))
}

fn read(path: &Path) -> Apps {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    Apps::ALL.into_iter().find(|a| a.name() == text.trim()).unwrap_or_default()
}

fn write(path: &Path, apps: Apps) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, apps.name())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_choice() {
        let folder = std::env::temp_dir().join(format!("zeriondpi-apps-{}", std::process::id()));
        let file = folder.join("uygulamalar.txt");
        assert_eq!(read(&file), Apps::Both);
        for apps in Apps::ALL {
            write(&file, apps).unwrap();
            assert_eq!(read(&file), apps);
        }
        std::fs::write(&file, "?").unwrap();
        assert_eq!(read(&file), Apps::Both);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn always_looks_after_at_least_one() {
        assert!(Apps::ALL.iter().all(|a| a.discord() || a.roblox()));
        assert!(!Apps::Discord.roblox() && !Apps::Roblox.discord());
        assert!(Apps::Roblox.servers().iter().all(|h| crate::hosts::is_roblox(h)));
    }
}
