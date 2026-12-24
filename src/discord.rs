//! Finds, stops and starts the Discord desktop app on Windows.

use std::path::{Path, PathBuf};

pub struct Install {
    pub exe_name: &'static str,
    pub exe: PathBuf,
}

const EDITIONS: [(&str, &str); 3] =
    [("Discord", "Discord.exe"), ("DiscordPTB", "DiscordPTB.exe"), ("DiscordCanary", "DiscordCanary.exe")];

/// The first installed edition under `%LOCALAPPDATA%`.
pub fn find(local_app_data: &Path) -> Option<Install> {
    EDITIONS.into_iter().find_map(|(dir, exe_name)| {
        let exe = newest_app(&local_app_data.join(dir), exe_name)?;
        Some(Install { exe_name, exe })
    })
}

/// Discord keeps each version in its own `app-1.0.9123` folder.
fn newest_app(dir: &Path, exe_name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let version = parse_version(e.file_name().to_str()?)?;
            let exe = e.path().join(exe_name);
            exe.is_file().then_some((version, exe))
        })
        .max()
        .map(|(_, exe)| exe)
}

fn parse_version(folder: &str) -> Option<Vec<u32>> {
    folder.strip_prefix("app-")?.split('.').map(|n| n.parse().ok()).collect()
}

#[cfg(windows)]
mod windows {
    use super::Install;
    use std::io;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::thread::sleep;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;

    impl Install {
        pub fn is_running(&self) -> bool {
            // SAFETY: the snapshot handle is checked and closed, and `entry`
            // is a plain C struct whose size field is set as the API requires.
            unsafe {
                let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
                if snapshot == INVALID_HANDLE_VALUE {
                    return false;
                }
                let mut entry: PROCESSENTRY32W = std::mem::zeroed();
                entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
                let mut found = false;
                let mut more = Process32FirstW(snapshot, &mut entry) != 0;
                while more && !found {
                    let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
                    let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    found = name.eq_ignore_ascii_case(self.exe_name);
                    more = Process32NextW(snapshot, &mut entry) != 0;
                }
                CloseHandle(snapshot);
                found
            }
        }

        /// Discord ignores polite close requests (it hides in the tray), and a
        /// running copy would swallow the new one's settings.
        pub fn stop(&self) -> io::Result<()> {
            Command::new("taskkill")
                .args(["/F", "/IM", self.exe_name])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()?;
            for _ in 0..25 {
                if !self.is_running() {
                    return Ok(());
                }
                sleep(Duration::from_millis(200));
            }
            Err(io::Error::other("Discord kapatılamadı"))
        }

        /// The switch covers the app; the variable covers its updater, which
        /// ignores the switch. Both apply to this process tree only.
        pub fn start(&self, port: u16) -> io::Result<()> {
            Command::new(&self.exe)
                .arg(format!("--proxy-server=https=127.0.0.1:{port}"))
                .env("HTTPS_PROXY", format!("http://127.0.0.1:{port}"))
                .env("NO_PROXY", "localhost,127.0.0.1,::1")
                .creation_flags(DETACHED_PROCESS)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map(drop)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_newest_version_numerically() {
        let root = std::env::temp_dir().join(format!("zeriondpi-test-{}", std::process::id()));
        for v in ["app-1.0.999", "app-1.0.9123", "app-1.0.9200", "packages"] {
            std::fs::create_dir_all(root.join("Discord").join(v)).unwrap();
        }
        // 9200 is a half-finished update without an exe.
        for v in ["app-1.0.999", "app-1.0.9123"] {
            std::fs::write(root.join("Discord").join(v).join("Discord.exe"), "").unwrap();
        }
        let found = find(&root).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found.exe_name, "Discord.exe");
        assert!(found.exe.ends_with("app-1.0.9123/Discord.exe"));
    }
}
