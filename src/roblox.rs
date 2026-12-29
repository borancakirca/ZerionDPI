//! Installs and starts Roblox so that its web requests use ZerionDPI.
//!
//! Roblox has no proxy switch, but its programs read `HTTPS_PROXY`. That is
//! given only to the one process we start, never to Windows. The game's files
//! and memory are not touched, and its own traffic (UDP) does not come through
//! here.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    NotInstalled,
    Closed,
    Downloading(u8),
    Installing,
    Opening,
    Connected,
    /// Running, but not through us.
    Outside,
    Failed,
}

const PLAYER: &str = "RobloxPlayerBeta";

/// A Roblox that uses us does so well within this time after its start.
const FIRST_USE: Duration = Duration::from_secs(6);
/// More patience with one that we started: it may be updating.
const OUR_FIRST_USE: Duration = Duration::from_secs(40);

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Closed,
    Opening,
    Connected,
    /// It was just opened from its own icon or the website, without us.
    Restart,
    Outside,
}

/// Works out from the outside whether the running Roblox uses ZerionDPI.
#[derive(Default)]
pub struct Watch {
    /// Has looked at least once, so a Roblox that appears now is new.
    looked: bool,
    since: Option<Instant>,
    fresh: bool,
    started: Option<Instant>,
}

impl Watch {
    /// We started it, or tried to; it is not restarted again.
    pub fn started(&mut self, now: Instant) {
        self.started = Some(now);
    }

    /// `used` is when Roblox last connected through ZerionDPI.
    pub fn look(&mut self, running: bool, used: Option<Instant>, now: Instant) -> Verdict {
        let looked = std::mem::replace(&mut self.looked, true);
        let ours = self.started.map(|t| now.duration_since(t));
        if !running {
            self.since = None;
            if ours.is_some_and(|t| t < FIRST_USE) {
                return Verdict::Opening;
            }
            self.started = None;
            return Verdict::Closed;
        }
        let since = *self.since.get_or_insert_with(|| {
            self.fresh = looked;
            now
        });
        // It may have connected shortly before we noticed that it runs.
        if used.is_some_and(|u| u + FIRST_USE >= since) {
            return Verdict::Connected;
        }
        match ours {
            Some(t) if t < OUR_FIRST_USE => Verdict::Opening,
            None if self.fresh && now.duration_since(since) < FIRST_USE => Verdict::Opening,
            None if self.fresh => Verdict::Restart,
            _ => Verdict::Outside,
        }
    }
}

/// What follows the program's name in a command line.
fn arguments(command_line: &str) -> &str {
    let rest = match command_line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').map(|(_, rest)| rest),
        None => command_line.split_once(' ').map(|(_, rest)| rest),
    };
    rest.unwrap_or_default().trim()
}

/// The newest player in the given folders, each with one folder per version.
fn newest_player(folders: &[PathBuf]) -> Option<PathBuf> {
    let modified = |p: &Path| p.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    folders
        .iter()
        .filter_map(|f| std::fs::read_dir(f).ok())
        .flat_map(|versions| versions.flatten())
        .map(|v| v.path().join(format!("{PLAYER}.exe")))
        .filter(|exe| exe.is_file())
        .max_by_key(|exe| modified(exe))
}

fn is_download_host(host: &str) -> bool {
    ["roblox.com", "rbxcdn.com"]
        .iter()
        .any(|d| host.strip_suffix(d).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')))
}

#[cfg(windows)]
pub use self::windows::{clean_up, find_installed, install, is_installing, is_running, restart, start};

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::http::Download;
    use crate::{processes, signature};
    use std::io;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const INSTALLER: &str = "RobloxPlayerInstaller";
    const INSTALLER_URL: &str = "https://www.roblox.com/download/client?os=win";
    const MAX_INSTALLER: usize = 128 * 1024 * 1024;

    /// For the user, or for the whole computer when an administrator did it.
    pub fn find_installed() -> Option<PathBuf> {
        let folders: Vec<_> = ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(|f| PathBuf::from(f).join("Roblox").join("Versions"))
            .collect();
        newest_player(&folders)
    }

    pub fn is_running() -> bool {
        !processes::named(&[PLAYER]).is_empty()
    }

    pub fn is_installing() -> bool {
        !processes::named(&[INSTALLER]).is_empty()
    }

    fn command(exe: &Path, port: u16) -> Command {
        let mut command = Command::new(exe);
        command
            .env("HTTPS_PROXY", format!("http://127.0.0.1:{port}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    pub fn start(exe: &Path, port: u16) -> io::Result<()> {
        command(exe, port).arg("--app").spawn().map(drop)
    }

    /// Opens the running Roblox again through us, on the same page or game.
    pub fn restart(exe: &Path, port: u16) -> io::Result<()> {
        // Can hold a login ticket from the website, so it is never logged.
        let line = processes::named(&[PLAYER])
            .into_iter()
            .find_map(|(pid, _)| processes::Process::open(pid)?.command_line());
        processes::stop(PLAYER)?;
        match line.as_deref().map(arguments) {
            None | Some("") => start(exe, port),
            Some(arguments) => command(exe, port).raw_arg(arguments).spawn().map(drop),
        }
    }

    fn installer() -> PathBuf {
        std::env::temp_dir().join("ZerionDPI").join(format!("{INSTALLER}.exe"))
    }

    /// Removes the downloaded installer, unless it is still running.
    pub fn clean_up() {
        let _ = std::fs::remove_file(installer());
    }

    /// Downloads Roblox's own installer and opens it. It starts the game when
    /// it is done, which then uses ZerionDPI too.
    pub fn install(port: u16, progress: &mut dyn FnMut(u8)) -> io::Result<()> {
        let mut download =
            Download { port: Some(port), allowed: is_download_host, max_size: MAX_INSTALLER, progress };
        let bytes = download.get(INSTALLER_URL)?;
        let file = installer();
        std::fs::create_dir_all(file.with_file_name(""))?;
        std::fs::write(&file, bytes)?;
        match signature::organization(&file) {
            Some(o) if o == "Roblox Corporation" => command(&file, port).spawn().map(drop),
            _ => {
                let _ = std::fs::remove_file(&file);
                Err(io::Error::other("indirilen dosyada Roblox imzası yok, çalıştırılmadı"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_newest_player() {
        let root = std::env::temp_dir().join(format!("zeriondpi-roblox-{}", std::process::id()));
        let (a, b) = (root.join("a"), root.join("b"));
        assert_eq!(newest_player(std::slice::from_ref(&a)), None);
        for (dir, age) in [(a.join("version-1"), 100), (b.join("version-2"), 10), (b.join("version-3"), 50)] {
            std::fs::create_dir_all(&dir).unwrap();
            let file = std::fs::File::create(dir.join("RobloxPlayerBeta.exe")).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
        }
        std::fs::create_dir_all(b.join("version-4")).unwrap(); // half-finished
        let found = newest_player(&[a, b.clone(), root.join("missing")]);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, Some(b.join("version-2").join("RobloxPlayerBeta.exe")));
    }

    #[test]
    fn restarts_only_a_roblox_that_was_just_opened_without_us() {
        let start = Instant::now() + Duration::from_secs(1000);
        let at = |s| start + Duration::from_secs(s);
        // Was already running when we began: never touched.
        let mut w = Watch::default();
        assert_eq!(w.look(true, None, at(0)), Verdict::Outside);
        assert_eq!(w.look(true, None, at(100)), Verdict::Outside);
        // Opened from its icon: restarted once, then left alone.
        let mut w = Watch::default();
        assert_eq!(w.look(false, None, at(0)), Verdict::Closed);
        assert_eq!(w.look(true, None, at(2)), Verdict::Opening);
        assert_eq!(w.look(true, None, at(8)), Verdict::Restart);
        w.started(at(8));
        assert_eq!(w.look(false, None, at(10)), Verdict::Opening);
        assert_eq!(w.look(true, None, at(12)), Verdict::Opening);
        assert_eq!(w.look(true, None, at(60)), Verdict::Outside);
        // Closed and opened again: a new start.
        assert_eq!(w.look(false, None, at(62)), Verdict::Closed);
        assert_eq!(w.look(true, None, at(64)), Verdict::Opening);
        assert_eq!(w.look(true, None, at(70)), Verdict::Restart);
    }

    #[test]
    fn stays_connected_while_the_same_roblox_runs() {
        let start = Instant::now() + Duration::from_secs(1000);
        let at = |s| start + Duration::from_secs(s);
        let mut w = Watch::default();
        w.look(false, None, at(0));
        assert_eq!(w.look(true, Some(at(1)), at(2)), Verdict::Connected);
        assert_eq!(w.look(true, Some(at(1)), at(5000)), Verdict::Connected);
        // The next one does not inherit that.
        assert_eq!(w.look(false, Some(at(1)), at(5002)), Verdict::Closed);
        assert_eq!(w.look(true, Some(at(1)), at(5004)), Verdict::Opening);
    }

    #[test]
    fn keeps_the_arguments_of_a_restarted_roblox() {
        assert_eq!(
            arguments(r#""C:\Program Files\R.exe" roblox-player:1+a "b c""#),
            r#"roblox-player:1+a "b c""#
        );
        assert_eq!(arguments(r"C:\R.exe --app"), "--app");
        assert_eq!(arguments(r#""C:\R.exe""#), "");
        assert_eq!(arguments("R.exe"), "");
    }

    #[test]
    fn downloads_only_from_roblox() {
        assert!(is_download_host("www.roblox.com") && is_download_host("setup.rbxcdn.com"));
        assert!(!is_download_host("roblox.com.evil.net") && !is_download_host("notroblox.com"));
    }
}
