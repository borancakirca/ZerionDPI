//! The background thread behind the on/off switch: runs the engine and makes
//! sure the chosen apps (Discord, Roblox), and nothing else, use it.

use crate::apps::Apps;
use crate::discord::Discord;
use crate::engine::{Engine, DEFAULT_PORT};
use crate::lang::tr;
use crate::releases::{self, Release};
use crate::roblox::{self, Verdict, Watch};
use crate::{discord, proxy, say, text, updates};
use std::net::TcpListener;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(10);
/// Restarting Discord more often than this means it is not working; stop.
const MAX_RESTARTS: usize = 3;
const RESTART_WINDOW: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Off,
    Starting,
    On,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub phase: Phase,
    pub detail: String,
    /// The apps that are looked after.
    pub apps: Apps,
    /// Discord is running and uses ZerionDPI.
    pub connected: bool,
    pub roblox: roblox::State,
    /// A newer ZerionDPI that can be downloaded.
    pub newer: Option<String>,
    pub update: Update,
    /// The bypass method in use, and since when. `None` while off.
    pub running: Option<(&'static str, Instant)>,
}

/// How far the update is that the user asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Update {
    #[default]
    None,
    Downloading(u8),
    /// The installer is open and is about to close this program.
    Installing,
    Failed,
}

enum Command {
    /// With `open`, the chosen app is opened too.
    On {
        open: bool,
    },
    Apps(Apps),
    /// Installs or opens Roblox, turning on first if needed.
    Roblox,
    /// Installs the newer version.
    Update,
    /// Something that the status shows has changed.
    Refresh,
    Off,
    Quit,
}

pub struct Controller {
    commands: Sender<Command>,
    status: Arc<Mutex<Status>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Controller {
    /// `changed` is called from the background thread after a status change.
    pub fn new(changed: impl Fn() + Send + Sync + 'static) -> Controller {
        let apps = Apps::load();
        let status = Arc::new(Mutex::new(Status {
            phase: Phase::Off,
            detail: off_text(apps).into(),
            apps,
            connected: false,
            roblox: roblox_at_rest(),
            newer: None,
            update: Update::None,
            running: None,
        }));
        let (commands, rx) = mpsc::channel();
        let newer = Arc::new(Mutex::new(None));
        look_for_newer(newer.clone(), commands.clone());
        let worker = Worker {
            own: commands.clone(),
            status: status.clone(),
            changed: Arc::new(changed),
            apps,
            engine: None,
            started: Instant::now(),
            connected: false,
            open_discord: false,
            restarts: Vec::new(),
            roblox: roblox_at_rest(),
            open_roblox: false,
            watch: Watch::default(),
            install: Arc::default(),
            newer,
            update: Arc::default(),
        };
        let thread = std::thread::spawn(move || worker.run(rx));
        Controller { commands, status, thread: Mutex::new(Some(thread)) }
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn turn_on(&self, open: bool) {
        let _ = self.commands.send(Command::On { open });
    }

    pub fn choose(&self, apps: Apps) {
        let _ = self.commands.send(Command::Apps(apps));
    }

    pub fn open_roblox(&self) {
        let _ = self.commands.send(Command::Roblox);
    }

    pub fn update(&self) {
        let _ = self.commands.send(Command::Update);
    }

    /// After a change of language.
    pub fn refresh(&self) {
        let _ = self.commands.send(Command::Refresh);
    }

    pub fn turn_off(&self) {
        let _ = self.commands.send(Command::Off);
    }

    /// Turns off and waits until everything is cleaned up.
    pub fn quit(&self) {
        let _ = self.commands.send(Command::Quit);
        if let Some(t) = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = t.join();
        }
    }
}

fn off_text(apps: Apps) -> &'static str {
    match apps {
        Apps::Both => tr(
            "Aç'a basınca Discord da açılır. Roblox'un kendi düğmesi var.",
            "Turning on opens Discord too. Roblox has its own button.",
        ),
        Apps::Discord => tr("Aç'a basınca Discord da açılır.", "Turning on opens Discord too."),
        Apps::Roblox => tr("Aç'a basınca Roblox da açılır.", "Turning on opens Roblox too."),
    }
}

/// How far the installation of Roblox is.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Install {
    #[default]
    None,
    Downloading(u8),
    Opened,
    Failed,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Asks GitHub at the start and every half day; sooner if it did not answer.
fn look_for_newer(newer: Arc<Mutex<Option<Release>>>, commands: Sender<Command>) {
    std::thread::spawn(move || loop {
        let found = releases::newer();
        let pause = Duration::from_secs(if found.is_ok() { 12 * 3600 } else { 1800 });
        if let Ok(Some(release)) = found {
            if lock(&newer).replace(release.clone()).as_ref() != Some(&release) {
                let version = release.version;
                say!("Yeni sürüm var: {version}", "New version available: {version}");
                let _ = commands.send(Command::Refresh);
            }
        }
        std::thread::sleep(pause);
    });
}

fn roblox_at_rest() -> roblox::State {
    match roblox::find_installed() {
        Some(_) => roblox::State::Closed,
        None => roblox::State::NotInstalled,
    }
}

struct Worker {
    /// For threads that finish something.
    own: Sender<Command>,
    status: Arc<Mutex<Status>>,
    changed: Arc<dyn Fn() + Send + Sync>,
    apps: Apps,
    engine: Option<Engine>,
    started: Instant,
    connected: bool,
    open_discord: bool,
    restarts: Vec<Instant>,
    roblox: roblox::State,
    open_roblox: bool,
    watch: Watch,
    install: Arc<Mutex<Install>>,
    newer: Arc<Mutex<Option<Release>>>,
    update: Arc<Mutex<Update>>,
}

impl Worker {
    fn run(mut self, commands: Receiver<Command>) {
        // In case the last run crashed before it could do this itself.
        let _ = discord::disconnect_updates();
        roblox::clean_up();
        releases::clean_up();
        let mut on = false;
        let mut retry_at = Instant::now();
        loop {
            let command = if on {
                commands.recv_timeout(POLL)
            } else {
                commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match command {
                Ok(Command::On { open }) => {
                    on = true;
                    self.open_discord = open && self.apps.discord();
                    // Never restarts a game, and never installs one unasked.
                    self.open_roblox = open
                        && self.apps == Apps::Roblox
                        && roblox::find_installed().is_some()
                        && !roblox::is_running();
                    retry_at = Instant::now();
                }
                Ok(Command::Apps(apps)) => {
                    self.choose(apps);
                    if !on {
                        self.set(Phase::Off, off_text(apps));
                    }
                    retry_at = Instant::now();
                }
                Ok(Command::Roblox) if !self.apps.roblox() => {}
                Ok(Command::Roblox) => {
                    if !on {
                        on = true;
                        self.open_discord = false;
                    }
                    self.open_roblox = true;
                    retry_at = Instant::now();
                }
                Ok(Command::Update) => self.install_update(),
                Ok(Command::Refresh) if on => self.repeat(),
                Ok(Command::Refresh) => self.set(Phase::Off, off_text(self.apps)),
                Ok(Command::Off) => {
                    on = false;
                    self.stop();
                }
                Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected) => {
                    self.stop();
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if !on {
                continue;
            }
            if self.engine.is_none() {
                if Instant::now() < retry_at {
                    continue;
                }
                if let Err(e) = self.start() {
                    let seconds = RETRY.as_secs();
                    say!(
                        "{e} {seconds} saniye sonra yeniden denenecek.",
                        "{e} Trying again in {seconds} seconds."
                    );
                    self.set(Phase::Failed, &e);
                    retry_at = Instant::now() + RETRY;
                    continue;
                }
            }
            if self.apps.roblox() {
                self.look_after_roblox();
            }
            if self.apps.discord() {
                self.look_after_discord();
            } else {
                self.set(Phase::On, self.roblox_text());
            }
        }
    }

    fn set(&self, phase: Phase, detail: &str) {
        let running = self.engine.as_ref().map(|e| (e.method().name(), self.started));
        let newer = lock(&self.newer).as_ref().map(|r| r.version.clone());
        let (roblox, update) = (self.roblox, *lock(&self.update));
        let (apps, connected) = (self.apps, self.connected);
        let new = Status { phase, detail: detail.into(), apps, connected, roblox, newer, update, running };
        let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
        if *status != new {
            *status = new;
            drop(status);
            (self.changed)();
        }
    }

    /// The same status with what other threads changed.
    fn repeat(&self) {
        let (phase, detail) = {
            let status = lock(&self.status);
            (status.phase, status.detail.clone())
        };
        self.set(phase, &detail);
    }

    fn install_update(&self) {
        let Some(release) = lock(&self.newer).clone() else { return };
        if !matches!(*lock(&self.update), Update::None | Update::Failed) {
            return;
        }
        *lock(&self.update) = Update::Downloading(0);
        self.repeat();
        let version = &release.version;
        say!("ZerionDPI {version} indiriliyor", "Downloading ZerionDPI {version}");
        // The new one goes on where this one stops.
        let resume = match (&self.engine, self.connected) {
            (None, _) => "off",
            (_, true) => "open",
            (_, false) => "on",
        };
        let (update, own) = (self.update.clone(), self.own.clone());
        std::thread::spawn(move || {
            let mut last = 0;
            let result = releases::install(&release, resume, &mut |percent| {
                if percent != last {
                    last = percent;
                    *lock(&update) = Update::Downloading(percent);
                    let _ = own.send(Command::Refresh);
                }
            });
            let show = |state| {
                *lock(&update) = state;
                let _ = own.send(Command::Refresh);
            };
            let ended = result.and_then(|mut installer| {
                say!("Kurulum açıldı, ZerionDPI yeniden başlayacak", "Installing, ZerionDPI will restart");
                show(Update::Installing);
                installer.wait()
            });
            // An installer that does its work closes this program first.
            match ended {
                Ok(_) => say!("Güncelleme tamamlanmadı", "The update was not completed"),
                Err(e) => say!("Güncelleme olmadı: {e}", "The update failed: {e}"),
            }
            show(Update::Failed);
        });
    }

    /// An app that is no longer chosen is not closed: what is open keeps
    /// working until it is closed, but is not looked after any more.
    fn choose(&mut self, apps: Apps) {
        if apps == self.apps {
            return;
        }
        let name = apps.label();
        say!("Seçim: {name}", "Choice: {name}");
        if let Err(e) = apps.save() {
            say!("Seçim kaydedilemedi: {e}", "The choice could not be saved: {e}");
        }
        let before = std::mem::replace(&mut self.apps, apps);
        if !apps.discord() {
            self.connected = false;
            self.open_discord = false;
            self.disconnect_updates();
        } else if let (false, Some(engine)) = (before.discord(), &self.engine) {
            self.route_updates(engine.port());
        }
        if apps.roblox() != before.roblox() {
            self.open_roblox = false;
            self.roblox = roblox_at_rest();
            self.watch = Watch::default();
        }
    }

    fn start(&mut self) -> Result<(), String> {
        say!("ZerionDPI açılıyor", "ZerionDPI is starting");
        self.set(Phase::Starting, tr("Bağlantın test ediliyor...", "Testing your connection..."));
        // Loopback only: other devices on the network can not reach it.
        let listener = TcpListener::bind(("127.0.0.1", DEFAULT_PORT))
            .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
            .map_err(|e| text!("Yerel port açılamadı ({e}).", "The local port could not be opened ({e})."))?;
        let engine = Engine::start(listener, self.apps.servers(), None, true)?;
        // Also for a Discord that is opened from its own icon later.
        if self.apps.discord() {
            self.route_updates(engine.port());
        }
        self.engine = Some(engine);
        self.started = Instant::now();
        self.restarts.clear();
        let name = self.apps.label();
        say!(
            "ZerionDPI açık. Seçim: {name}. Başka hiçbir program bu bağlantıyı kullanmaz.",
            "ZerionDPI is on. Choice: {name}. No other program uses this connection."
        );
        self.watch = Watch::default();
        Ok(())
    }

    fn route_updates(&self, port: u16) {
        if let Err(e) = discord::use_for_updates(port) {
            say!(
                "Discord'un güncelleme ayarı yazılamadı: {e}",
                "Discord's update setting could not be written: {e}"
            );
        }
    }

    fn disconnect_updates(&self) {
        if let Err(e) = discord::disconnect_updates() {
            say!(
                "Discord'un güncelleme ayarı geri alınamadı: {e}",
                "Discord's update setting could not be undone: {e}"
            );
        }
    }

    fn stop(&mut self) {
        self.connected = false;
        self.open_roblox = false;
        self.roblox = roblox_at_rest();
        let Some(engine) = self.engine.take() else {
            self.set(Phase::Off, off_text(self.apps));
            return;
        };
        // Left running, Discord would keep trying a connection that is gone.
        for app in discord::running(engine.port()).into_iter().filter(|d| d.connected) {
            let name = app.edition;
            say!("{name} kapatılıyor", "Closing {name}");
            if let Err(e) = discord::stop(app.edition) {
                crate::log!("{e}");
            }
        }
        self.disconnect_updates();
        // A game is not closed under its player; it can go on, but Roblox can
        // open nothing new until ZerionDPI is back.
        if roblox::is_running() {
            say!(
                "Roblox açık bırakıldı. ZerionDPI kapalıyken yeni oyun açılmayabilir.",
                "Roblox was left open. New games may not open while ZerionDPI is off."
            );
        }
        drop(engine);
        say!("ZerionDPI kapandı", "ZerionDPI is off");
        self.set(Phase::Off, off_text(self.apps));
    }

    fn look_after_roblox(&mut self) {
        let Some(port) = self.engine.as_ref().map(Engine::port) else { return };
        let before = self.roblox;
        self.roblox = self.roblox_state(port);
        if self.roblox == roblox::State::Connected && before != self.roblox {
            say!("Roblox bağlandı", "Roblox is connected");
        }
    }

    /// What is happening, when Discord is not chosen.
    fn roblox_text(&self) -> &'static str {
        use roblox::State;
        match self.roblox {
            State::NotInstalled => tr(
                "Roblox kurulu değil. Aşağıdan kurabilirsin.",
                "Roblox is not installed. You can install it below.",
            ),
            State::Closed => tr("Roblox'u her zamanki gibi açabilirsin.", "You can open Roblox as usual."),
            State::Downloading(_) => tr("Roblox indiriliyor...", "Downloading Roblox..."),
            State::Installing => tr("Roblox kuruluyor...", "Installing Roblox..."),
            State::Opening => tr("Roblox açılıyor...", "Opening Roblox..."),
            State::Connected => tr("Roblox bağlı.", "Roblox is connected."),
            State::Outside => tr("Roblox ZerionDPI dışında açık.", "Roblox is open without ZerionDPI."),
            State::Failed => {
                tr("Roblox açılamadı. Günlük'e bak.", "Roblox could not be opened. See the log.")
            }
        }
    }

    fn roblox_state(&mut self, port: u16) -> roblox::State {
        use roblox::State;
        let now = Instant::now();
        let install = *lock(&self.install);
        if let Install::Downloading(percent) = install {
            self.open_roblox = false;
            return State::Downloading(percent);
        }
        if roblox::is_installing() {
            self.open_roblox = false;
            if install == Install::Opened {
                // It opens the game itself, which then uses us too.
                self.watch.started(now);
            }
            return State::Installing;
        }
        if install == Install::Opened {
            *lock(&self.install) = Install::None;
            roblox::clean_up();
        }
        let wanted = std::mem::take(&mut self.open_roblox);
        let running = roblox::is_running();
        let verdict = self.watch.look(running, proxy::roblox_used(), now);
        let Some(exe) = roblox::find_installed() else {
            if wanted {
                self.install_roblox(port);
                return State::Downloading(0);
            }
            return if install == Install::Failed { State::Failed } else { State::NotInstalled };
        };
        let result = match verdict {
            Verdict::Connected => return State::Connected,
            Verdict::Closed if wanted => {
                say!("Roblox açılıyor", "Opening Roblox");
                roblox::start(&exe, port)
            }
            Verdict::Outside if wanted => {
                say!("Roblox ZerionDPI ile yeniden başlatılıyor", "Restarting Roblox with ZerionDPI");
                roblox::restart(&exe, port)
            }
            Verdict::Restart => {
                say!("Roblox ZerionDPI ile yeniden başlatılıyor", "Restarting Roblox with ZerionDPI");
                roblox::restart(&exe, port)
            }
            Verdict::Opening => return State::Opening,
            Verdict::Outside => return State::Outside,
            Verdict::Closed => {
                return if self.roblox == State::Failed { State::Failed } else { State::Closed };
            }
        };
        self.watch.started(now);
        match result {
            Ok(()) => State::Opening,
            Err(e) => {
                say!("Roblox açılamadı: {e}", "Roblox could not be opened: {e}");
                State::Failed
            }
        }
    }

    fn install_roblox(&self, port: u16) {
        say!("Roblox indiriliyor", "Downloading Roblox");
        let install = self.install.clone();
        *lock(&install) = Install::Downloading(0);
        std::thread::spawn(move || {
            let result = roblox::install(port, &mut |p| *lock(&install) = Install::Downloading(p));
            *lock(&install) = match result {
                Ok(()) => {
                    say!("Roblox'un kurucusu açıldı", "Roblox's installer is open");
                    Install::Opened
                }
                Err(e) => {
                    say!("Roblox kurulamadı: {e}", "Roblox could not be installed: {e}");
                    Install::Failed
                }
            };
        });
    }

    fn look_after_discord(&mut self) {
        let Some(port) = self.engine.as_ref().map(Engine::port) else { return };
        let apps = discord::running(port);
        self.connected = apps.iter().any(|d| d.connected);
        if self.connected {
            self.open_discord = false;
            return self.set(Phase::On, tr("Discord bağlı.", "Discord is connected."));
        }
        if let Some(app) = apps.into_iter().next() {
            // Opened from its own icon, or restarted by its updater.
            self.open_discord = false;
            return self.connect(app, port);
        }
        if std::mem::take(&mut self.open_discord) {
            match discord::find_installed() {
                Some(exe) => {
                    say!("Discord açılıyor", "Opening Discord");
                    self.route_updates(port);
                    if let Err(e) = discord::start(&exe, port, &[]) {
                        say!("Discord açılamadı: {e}", "Discord could not be opened: {e}");
                        return self.set(
                            Phase::On,
                            tr(
                                "Discord açılamadı, kendi simgesinden aç.",
                                "Discord did not open, use its own icon.",
                            ),
                        );
                    }
                    return self.set(Phase::On, tr("Discord açılıyor...", "Opening Discord..."));
                }
                None => say!("Discord bu bilgisayarda bulunamadı", "Discord was not found on this computer"),
            }
        }
        self.set(
            Phase::On,
            match self.apps.roblox() {
                true => tr(
                    "Discord'u ve Roblox'u her zamanki gibi açabilirsin.",
                    "You can open Discord and Roblox as usual.",
                ),
                false => tr("Discord'u her zamanki gibi açabilirsin.", "You can open Discord as usual."),
            },
        );
    }

    /// Restarts a Discord that is running without us.
    fn connect(&mut self, app: Discord, port: u16) {
        if updates::in_progress() {
            return self.set(Phase::On, tr("Discord güncelleniyor...", "Discord is updating..."));
        }
        self.restarts.retain(|t| t.elapsed() < RESTART_WINDOW);
        if self.restarts.len() >= MAX_RESTARTS {
            return self.set(
                Phase::On,
                tr(
                    "Discord bağlanamadı. ZerionDPI'ı kapatıp aç.",
                    "Discord did not connect. Turn ZerionDPI off and on.",
                ),
            );
        }
        self.restarts.push(Instant::now());
        let name = app.edition;
        say!("{name} ZerionDPI ile yeniden başlatılıyor", "Restarting {name} with ZerionDPI");
        self.set(Phase::On, tr("Discord bağlanıyor...", "Connecting Discord..."));
        let done = discord::stop(app.edition).and_then(|()| {
            self.route_updates(port);
            discord::start(&app.exe, port, &app.switches)
        });
        if let Err(e) = done {
            say!("Discord yeniden başlatılamadı: {e}", "Discord could not be restarted: {e}");
        }
    }
}
