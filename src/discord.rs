//! Finds, stops and starts the Discord desktop app on Windows.

use std::path::{Path, PathBuf};

const EDITIONS: [&str; 3] = ["Discord", "DiscordPTB", "DiscordCanary"];

/// The first start after installation. Until one with this switch is finished,
/// Discord stays on "checking for updates" for good.
const FIRST_RUN: &str = "--squirrel-firstrun";

/// Switches that a restarted Discord must get again: opened straight to the
/// tray, as at sign-in, and the first start.
const KEPT: [&str; 2] = ["--start-minimized", FIRST_RUN];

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

/// What Discord is started with. A first start that never finished, because it
/// was cut off or had no `FIRST_RUN`, is made up for: Discord creates its
/// `modules` folder at the end of it.
fn arguments(exe: &Path, port: u16, switches: &[&'static str]) -> Vec<String> {
    let first = switches.contains(&FIRST_RUN) || !exe.with_file_name("modules").is_dir();
    // Discord looks for this one only in the first place.
    let first = first.then(|| FIRST_RUN.to_owned());
    let others = switches.iter().filter(|s| **s != FIRST_RUN).map(|s| s.to_string());
    first.into_iter().chain([proxy_switch(port)]).chain(others).collect()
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
    let installing = command_line.contains("--squirrel-") && !has(FIRST_RUN);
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
    use crate::processes::{self, Process};
    use std::io;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const DETACHED_PROCESS: u32 = 0x0000_0008;

    /// The main process of each running Discord.
    pub fn running(port: u16) -> Vec<Discord> {
        processes::named(&EDITIONS)
            .into_iter()
            .filter_map(|(pid, edition)| {
                let process = Process::open(pid)?;
                let (connected, switches) = classify(&process.command_line()?, port)?;
                let exe = app_exe(process.exe()?);
                Some(Discord { edition, exe, connected, switches })
            })
            .collect()
    }

    /// Discord hides in the tray when asked politely, so it is ended directly.
    pub fn stop(edition: &'static str) -> io::Result<()> {
        processes::stop(edition)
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
    pub fn start(exe: &Path, port: u16, switches: &[&'static str]) -> io::Result<()> {
        Command::new(exe)
            .args(arguments(exe, port, switches))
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
    fn makes_up_for_an_unfinished_first_start() {
        let root = std::env::temp_dir().join(format!("zeriondpi-first-{}", std::process::id()));
        let exe = root.join("Discord.exe");
        let proxy = "--proxy-server=https=127.0.0.1:1";
        assert_eq!(arguments(&exe, 1, &["--start-minimized"]), [FIRST_RUN, proxy, "--start-minimized"]);
        assert_eq!(arguments(&exe, 1, &[FIRST_RUN]), [FIRST_RUN, proxy]);
        std::fs::create_dir_all(root.join("modules")).unwrap();
        let healthy = arguments(&exe, 1, &["--start-minimized"]);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(healthy, [proxy, "--start-minimized"]);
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
