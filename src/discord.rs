//! Finds, stops and starts the Discord desktop app on Windows.

use std::path::{Path, PathBuf};

const EDITIONS: [&str; 3] = ["Discord", "DiscordPTB", "DiscordCanary"];

/// Switches that a restarted Discord must get again: opened straight to the
/// tray, as at sign-in, and the first start after installation. Without the
/// second one a new Discord never registers itself and stays on "checking for
/// updates" for good.
const KEPT: [&str; 2] = ["--start-minimized", "--squirrel-firstrun"];

/// A running Discord.
pub struct Discord {
    pub edition: &'static str,
    pub exe: PathBuf,
    /// Started by us, so its connections go through ZerionDPI.
    pub connected: bool,
    /// Which of `KEPT` it was started with.
    pub switches: Vec<&'static str>,
}

/// The newest exe of the first installed edition under `%LOCALAPPDATA%`.
fn find_in(local_app_data: &Path) -> Option<PathBuf> {
    EDITIONS.iter().find_map(|name| newest_app(&local_app_data.join(name), &format!("{name}.exe")))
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

/// The launcher next to the `app-` folders has the same name as the app.
fn app_exe(exe: PathBuf) -> PathBuf {
    let app = exe.parent().zip(exe.file_name().and_then(|n| n.to_str()));
    app.and_then(|(dir, name)| newest_app(dir, name)).unwrap_or(exe)
}

fn proxy_switch(port: u16) -> String {
    format!("--proxy-server=https=127.0.0.1:{port}")
}

/// Reads (connected, kept switches) from a Discord command line. `None` for
/// the helper processes that belong to a main one, and for the short steps of
/// the installer (`--squirrel-install` and others), which must not be cut off.
fn classify(command_line: &str, port: u16) -> Option<(bool, Vec<&'static str>)> {
    let has = |switch: &str| command_line.split_whitespace().any(|a| a.trim_matches('"') == switch);
    let switches: Vec<_> = KEPT.into_iter().filter(|s| has(s)).collect();
    let installing = command_line.contains("--squirrel-") && !has("--squirrel-firstrun");
    if command_line.contains("--type=") || installing {
        return None;
    }
    Some((has(&proxy_switch(port)), switches))
}

#[cfg(windows)]
pub use self::windows::{disconnect_updates, find_installed, running, start, stop, use_for_updates};

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::discord_settings;
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, UNICODE_STRING};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_TERMINATE,
    };

    const DETACHED_PROCESS: u32 = 0x0000_0008;

    struct Process(HANDLE);

    impl Process {
        fn open(pid: u32, access: u32) -> Option<Process> {
            // SAFETY: a null result is turned into None, any other is owned here.
            let handle = unsafe { OpenProcess(access, 0, pid) };
            (!handle.is_null()).then_some(Process(handle))
        }

        fn command_line(&self) -> Option<String> {
            // u64 elements keep the UNICODE_STRING at the start aligned.
            let mut buf = vec![0u64; 9 * 1024];
            let size = (buf.len() * 8) as u32;
            let mut used = 0;
            // SAFETY: the kernel writes at most `size` bytes: a UNICODE_STRING
            // whose pointer refers to text later in the same buffer.
            unsafe {
                let status = NtQueryInformationProcess(
                    self.0,
                    ProcessCommandLineInformation,
                    buf.as_mut_ptr().cast::<c_void>(),
                    size,
                    &mut used,
                );
                if status < 0 {
                    return None;
                }
                let text = &*buf.as_ptr().cast::<UNICODE_STRING>();
                if text.Buffer.is_null() {
                    return None;
                }
                let chars = std::slice::from_raw_parts(text.Buffer, text.Length as usize / 2);
                Some(String::from_utf16_lossy(chars))
            }
        }

        fn exe(&self) -> Option<PathBuf> {
            let mut buf = vec![0u16; 32 * 1024];
            let mut len = buf.len() as u32;
            // SAFETY: `len` is the buffer's capacity in characters.
            let ok = unsafe { QueryFullProcessImageNameW(self.0, 0, buf.as_mut_ptr(), &mut len) };
            (ok != 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            // SAFETY: the handle is owned and closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Process ids of every Discord process. Other programs are only seen by
    /// name in the system's list; they are never opened.
    fn processes() -> Vec<(u32, &'static str)> {
        let mut found = Vec::new();
        // SAFETY: the snapshot handle is checked and closed, and `entry` is a
        // plain C struct whose size field is set as the API requires.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return found;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snapshot, &mut entry) != 0;
            while more {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
                if let Some(stem) = name.strip_suffix(".exe") {
                    if let Some(edition) = EDITIONS.iter().find(|e| e.eq_ignore_ascii_case(stem)) {
                        found.push((entry.th32ProcessID, *edition));
                    }
                }
                more = Process32NextW(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
        }
        found
    }

    /// The main process of each running Discord.
    pub fn running(port: u16) -> Vec<Discord> {
        processes()
            .into_iter()
            .filter_map(|(pid, edition)| {
                let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
                let (connected, switches) = classify(&process.command_line()?, port)?;
                let exe = app_exe(process.exe()?);
                Some(Discord { edition, exe, connected, switches })
            })
            .collect()
    }

    /// Discord hides in the tray when asked politely, so it is ended directly.
    pub fn stop(edition: &str) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let left: Vec<_> = processes().into_iter().filter(|(_, e)| *e == edition).collect();
            if left.is_empty() {
                return Ok(());
            }
            if Instant::now() > deadline {
                return Err(io::Error::other(format!("{edition} kapatılamadı")));
            }
            for (pid, _) in left {
                if let Some(p) = Process::open(pid, PROCESS_TERMINATE) {
                    // SAFETY: the handle is valid and has terminate access.
                    unsafe { TerminateProcess(p.0, 0) };
                }
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    fn app_data() -> io::Result<PathBuf> {
        std::env::var_os("APPDATA").map(PathBuf::from).ok_or_else(|| io::Error::other("APPDATA yok"))
    }

    /// Must happen while Discord is closed: it reads the file once, at start.
    pub fn use_for_updates(port: u16) -> io::Result<()> {
        discord_settings::set_update_server(&app_data()?, port)
    }

    pub fn disconnect_updates() -> io::Result<()> {
        discord_settings::clear_update_server(&app_data()?)
    }

    pub fn find_installed() -> Option<PathBuf> {
        find_in(std::env::var_os("LOCALAPPDATA")?.as_ref())
    }

    /// The switch is given to this one process, not to Windows, and programs
    /// that Discord opens do not inherit it.
    pub fn start(exe: &Path, port: u16, switches: &[&str]) -> io::Result<()> {
        Command::new(exe)
            .arg(proxy_switch(port))
            .args(switches)
            .creation_flags(DETACHED_PROCESS)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(drop)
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
        let found = find_in(&root);
        let from_launcher = app_exe(root.join("Discord").join("Discord.exe"));
        let running = root.join("Discord/app-1.0.999/Discord.exe");
        assert_eq!(app_exe(running.clone()), running);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found.as_ref(), Some(&from_launcher));
        assert!(found.unwrap().ends_with("app-1.0.9123/Discord.exe"));
    }

    #[test]
    fn tells_our_discord_from_others() {
        let c = |s| classify(s, 18650);
        assert_eq!(c(r#""C:\x\Discord.exe" --proxy-server=https=127.0.0.1:18650"#), Some((true, vec![])));
        assert_eq!(c(r#""C:\x\Discord.exe" --start-minimized"#), Some((false, vec!["--start-minimized"])));
        // Another tool's proxy, or our own from an earlier port.
        assert_eq!(c(r#"Discord.exe --proxy-server=https=127.0.0.1:1865"#), Some((false, vec![])));
        assert_eq!(c(r#"Discord.exe --type=renderer --proxy-server=https=127.0.0.1:18650"#), None);
    }

    #[test]
    fn lets_the_installer_finish_and_keeps_the_first_run() {
        let c = |s| classify(s, 18650);
        assert_eq!(c(r#""C:\x\Discord.exe" --squirrel-install 1.0.9275"#), None);
        assert_eq!(c(r#""C:\x\Discord.exe" --squirrel-updated 1.0.9275"#), None);
        assert_eq!(
            c(r#""C:\x\Discord.exe" --squirrel-firstrun"#),
            Some((false, vec!["--squirrel-firstrun"]))
        );
    }
}
