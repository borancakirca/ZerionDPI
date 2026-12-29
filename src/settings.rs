//! What the user chose on the settings page, except starting with Windows,
//! which Windows itself remembers.

use crate::log;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub english: bool,
    pub light: bool,
    /// Tell about connections while the window is closed.
    pub notify: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { english: false, light: false, notify: true }
    }
}

impl Settings {
    pub fn load() -> Settings {
        path().map(|p| read(&p)).unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        write(&path().ok_or(io::ErrorKind::NotFound)?, self)
    }
}

/// Next to the log, in the folder that uninstalling removes.
fn path() -> Option<PathBuf> {
    Some(log::default_path()?.with_file_name("ayarlar.txt"))
}

fn read(path: &Path) -> Settings {
    let mut settings = Settings::default();
    for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
        match line.trim() {
            "dil=en" => settings.english = true,
            "tema=acik" => settings.light = true,
            "bildirim=kapali" => settings.notify = false,
            _ => {}
        }
    }
    settings
}

fn write(path: &Path, settings: &Settings) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let either = |on, yes, no| if on { yes } else { no };
    let text = format!(
        "dil={}\r\ntema={}\r\nbildirim={}\r\n",
        either(settings.english, "en", "tr"),
        either(settings.light, "acik", "koyu"),
        either(settings.notify, "acik", "kapali"),
    );
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_every_setting() {
        let folder = std::env::temp_dir().join(format!("zeriondpi-settings-{}", std::process::id()));
        let file = folder.join("ayarlar.txt");
        assert_eq!(read(&file), Settings::default());
        for i in 0..8 {
            let settings = Settings { english: i & 1 != 0, light: i & 2 != 0, notify: i & 4 != 0 };
            write(&file, &settings).unwrap();
            assert_eq!(read(&file), settings);
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
