//! The background thread behind the on/off switch: runs the engine and makes
//! sure the chosen apps (Discord, Roblox), and nothing else, use it.

use crate::apps::Apps;
use crate::discord::{self, Discord};
use crate::engine::{Engine, DEFAULT_PORT};
use crate::roblox::{self, Verdict, Watch};
use crate::{log, proxy, releases, updates};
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
    /// The bypass method in use, and since when. `None` while off.
    pub running: Option<(&'static str, Instant)>,
}

enum Command {
    /// With `open`, the chosen app is opened too.
    On {
        open: bool,
    },
    Apps(Apps),
    /// Installs or opens Roblox, turning on first if needed.
    Roblox,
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
            running: None,
        }));
        let (commands, rx) = mpsc::channel();
        let worker = Worker {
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
            newer: Arc::default(),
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
        Apps::Both => "Aç'a basınca Discord da açılır. Roblox'un kendi düğmesi var.",
        Apps::Discord => "Aç'a basınca Discord da açılır.",
        Apps::Roblox => "Aç'a basınca Roblox da açılır.",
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

fn roblox_at_rest() -> roblox::State {
    match roblox::find_installed() {
        Some(_) => roblox::State::Closed,
        None => roblox::State::NotInstalled,
    }
}

struct Worker {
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
    newer: Arc<Mutex<Option<String>>>,
}

impl Worker {
    fn run(mut self, commands: Receiver<Command>) {
        // In case the last run crashed before it could do this itself.
        let _ = discord::disconnect_updates();
        roblox::clean_up();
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
                    log!("{e} {} saniye sonra yeniden denenecek.", RETRY.as_secs());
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
        let (roblox, newer) = (self.roblox, lock(&self.newer).clone());
        let (apps, connected) = (self.apps, self.connected);
        let new = Status { phase, detail: detail.into(), apps, connected, roblox, newer, running };
        let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
        if *status != new {
            *status = new;
            drop(status);
            (self.changed)();
        }
    }

    /// An app that is no longer chosen is not closed: what is open keeps
    /// working until it is closed, but is not looked after any more.
    fn choose(&mut self, apps: Apps) {
        if apps == self.apps {
            return;
        }
        log!("Seçim: {}", apps.name());
        if let Err(e) = apps.save() {
            log!("Seçim kaydedilemedi: {e}");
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
        log!("ZerionDPI açılıyor");
        self.set(Phase::Starting, "Bağlantın test ediliyor...");
        // Loopback only: other devices on the network can not reach it.
        let listener = TcpListener::bind(("127.0.0.1", DEFAULT_PORT))
            .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
            .map_err(|e| format!("Yerel port açılamadı ({e})."))?;
        let engine = Engine::start(listener, self.apps.servers(), None, true)?;
        // Also for a Discord that is opened from its own icon later.
        if self.apps.discord() {
            self.route_updates(engine.port());
        }
        self.engine = Some(engine);
        self.started = Instant::now();
        self.restarts.clear();
        log!("ZerionDPI açık. Seçim: {}. Başka hiçbir program bu bağlantıyı kullanmaz.", self.apps.name());
        self.watch = Watch::default();
        self.look_for_newer();
        Ok(())
    }

    fn look_for_newer(&self) {
        let Some(port) = self.engine.as_ref().map(Engine::port) else { return };
        if lock(&self.newer).is_some() {
            return;
        }
        let newer = self.newer.clone();
        std::thread::spawn(move || {
            if let Some(version) = releases::newer(port) {
                log!("Yeni sürüm var: {version}");
                *lock(&newer) = Some(version); // shown with the next status
            }
        });
    }

    fn route_updates(&self, port: u16) {
        if let Err(e) = discord::use_for_updates(port) {
            log!("Discord'un güncelleme ayarı yazılamadı: {e}");
        }
    }

    fn disconnect_updates(&self) {
        if let Err(e) = discord::disconnect_updates() {
            log!("Discord'un güncelleme ayarı geri alınamadı: {e}");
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
            log!("{} kapatılıyor", app.edition);
            if let Err(e) = discord::stop(app.edition) {
                log!("{e}");
            }
        }
        self.disconnect_updates();
        // A game is not closed under its player; it can go on, but Roblox can
        // open nothing new until ZerionDPI is back.
        if roblox::is_running() {
            log!("Roblox açık bırakıldı. ZerionDPI kapalıyken yeni oyun açılmayabilir.");
        }
        drop(engine);
        log!("ZerionDPI kapandı");
        self.set(Phase::Off, off_text(self.apps));
    }

    fn look_after_roblox(&mut self) {
        let Some(port) = self.engine.as_ref().map(Engine::port) else { return };
        let before = self.roblox;
        self.roblox = self.roblox_state(port);
        if self.roblox == roblox::State::Connected && before != self.roblox {
            log!("Roblox bağlandı");
        }
    }

    /// What is happening, when Discord is not chosen.
    fn roblox_text(&self) -> &'static str {
        use roblox::State;
        match self.roblox {
            State::NotInstalled => "Roblox kurulu değil. Aşağıdan kurabilirsin.",
            State::Closed => "Roblox'u her zamanki gibi açabilirsin.",
            State::Downloading(_) => "Roblox indiriliyor...",
            State::Installing => "Roblox kuruluyor...",
            State::Opening => "Roblox açılıyor...",
            State::Connected => "Roblox bağlı.",
            State::Outside => "Roblox ZerionDPI dışında açık.",
            State::Failed => "Roblox açılamadı. Günlük'e bak.",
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
                log!("Roblox açılıyor");
                roblox::start(&exe, port)
            }
            Verdict::Outside if wanted => {
                log!("Roblox ZerionDPI ile yeniden başlatılıyor");
                roblox::restart(&exe, port)
            }
            Verdict::Restart => {
                log!("Roblox ZerionDPI ile yeniden başlatılıyor");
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
                log!("Roblox açılamadı: {e}");
                State::Failed
            }
        }
    }

    fn install_roblox(&self, port: u16) {
        log!("Roblox indiriliyor");
        let install = self.install.clone();
        *lock(&install) = Install::Downloading(0);
        std::thread::spawn(move || {
            let result = roblox::install(port, &mut |p| *lock(&install) = Install::Downloading(p));
            *lock(&install) = match result {
                Ok(()) => {
                    log!("Roblox'un kurucusu açıldı");
                    Install::Opened
                }
                Err(e) => {
                    log!("Roblox kurulamadı: {e}");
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
            return self.set(Phase::On, "Discord bağlı.");
        }
        if let Some(app) = apps.into_iter().next() {
            // Opened from its own icon, or restarted by its updater.
            self.open_discord = false;
            return self.connect(app, port);
        }
        if std::mem::take(&mut self.open_discord) {
            match discord::find_installed() {
                Some(exe) => {
                    log!("Discord açılıyor");
                    self.route_updates(port);
                    if let Err(e) = discord::start(&exe, port, &[]) {
                        log!("Discord açılamadı: {e}");
                        return self.set(Phase::On, "Discord açılamadı, kendi simgesinden aç.");
                    }
                    return self.set(Phase::On, "Discord açılıyor...");
                }
                None => log!("Discord bu bilgisayarda bulunamadı"),
            }
        }
        self.set(
            Phase::On,
            match self.apps.roblox() {
                true => "Discord'u ve Roblox'u her zamanki gibi açabilirsin.",
                false => "Discord'u her zamanki gibi açabilirsin.",
            },
        );
    }

    /// Restarts a Discord that is running without us.
    fn connect(&mut self, app: Discord, port: u16) {
        if updates::in_progress() {
            return self.set(Phase::On, "Discord güncelleniyor...");
        }
        self.restarts.retain(|t| t.elapsed() < RESTART_WINDOW);
        if self.restarts.len() >= MAX_RESTARTS {
            return self.set(Phase::On, "Discord bağlanamadı. ZerionDPI'ı kapatıp aç.");
        }
        self.restarts.push(Instant::now());
        log!("{} ZerionDPI ile yeniden başlatılıyor", app.edition);
        self.set(Phase::On, "Discord bağlanıyor...");
        let done = discord::stop(app.edition).and_then(|()| {
            self.route_updates(port);
            discord::start(&app.exe, port, &app.switches)
        });
        if let Err(e) = done {
            log!("Discord yeniden başlatılamadı: {e}");
        }
    }
}
