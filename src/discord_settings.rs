//! Names ZerionDPI as the update server in Discord's own `settings.json`, and
//! takes that back.

use serde_json::{Map, Value};
use std::io;
use std::path::{Path, PathBuf};

/// Folders under `%APPDATA%`.
const FOLDERS: [&str; 3] = ["discord", "discordptb", "discordcanary"];
const KEY: &str = "NEW_UPDATE_ENDPOINT";
const OURS: &str = "http://127.0.0.1:";

/// Applies to every Discord edition that this user has run before.
pub fn set_update_server(app_data: &Path, port: u16) -> io::Result<()> {
    for file in files(app_data) {
        edit(&file, |settings| {
            // Someone who chose their own update server keeps it.
            if !settings.get(KEY).is_none_or(is_ours) {
                return false;
            }
            let value = Value::from(format!("{OURS}{port}/"));
            settings.insert(KEY.into(), value.clone()) != Some(value)
        })?;
    }
    Ok(())
}

pub fn clear_update_server(app_data: &Path) -> io::Result<()> {
    for file in files(app_data) {
        edit(&file, |settings| {
            settings.get(KEY).is_some_and(is_ours) && settings.shift_remove(KEY).is_some()
        })?;
    }
    Ok(())
}

fn is_ours(value: &Value) -> bool {
    value.as_str().is_some_and(|v| v.starts_with(OURS))
}

fn files(app_data: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    FOLDERS.iter().map(|f| app_data.join(f)).filter(|d| d.is_dir()).map(|d| d.join("settings.json"))
}

/// Saves the file only if `change` reports a change. A file that can not be
/// understood is left alone.
fn edit(file: &Path, change: impl FnOnce(&mut Map<String, Value>) -> bool) -> io::Result<()> {
    let mut settings = match std::fs::read(file) {
        Ok(bytes) => serde_json::from_slice::<Map<String, Value>>(&bytes)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Map::new(),
        Err(e) => return Err(e),
    };
    if !change(&mut settings) {
        return Ok(());
    }
    // Write aside and swap, so a crash can not leave half a file.
    let new = file.with_extension("json.zeriondpi");
    std::fs::write(&new, serde_json::to_vec_pretty(&settings)?)?;
    std::fs::rename(&new, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_settings(content: Option<&str>, name: &str, test: impl FnOnce(&Path, &Path)) {
        let root = std::env::temp_dir().join(format!("zeriondpi-{name}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("discord")).unwrap();
        let file = root.join("discord").join("settings.json");
        if let Some(c) = content {
            std::fs::write(&file, c).unwrap();
        }
        test(&root, &file);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn adds_and_removes_only_its_own_key() {
        let original = "{\n  \"z\": 1,\n  \"BACKGROUND_COLOR\": \"#1\",\n  \"a\": [\n    2\n  ]\n}";
        with_settings(Some(original), "keep", |root, file| {
            set_update_server(root, 5).unwrap();
            let text = std::fs::read_to_string(file).unwrap();
            assert!(text.contains(r#""NEW_UPDATE_ENDPOINT": "http://127.0.0.1:5/""#));
            clear_update_server(root).unwrap();
            assert_eq!(std::fs::read_to_string(file).unwrap(), original);
            assert!(!root.join("discordptb").exists());
        });
    }

    #[test]
    fn works_without_a_file() {
        with_settings(None, "new", |root, file| {
            clear_update_server(root).unwrap();
            assert!(!file.exists());
            set_update_server(root, 5).unwrap();
            assert!(file.exists());
        });
    }

    #[test]
    fn leaves_custom_and_broken_settings_alone() {
        for (i, text) in
            [r#"{"NEW_UPDATE_ENDPOINT":"https://example.com/"}"#, "{broken"].into_iter().enumerate()
        {
            with_settings(Some(text), &format!("alone{i}"), |root, file| {
                let _ = set_update_server(root, 5);
                let _ = clear_update_server(root);
                assert_eq!(std::fs::read_to_string(file).unwrap(), text);
            });
        }
    }
}
