//! The background thread behind the on/off switch: runs the engine and makes
//! sure Discord, and nothing else, uses it.

use crate::discord::{self, Discord};
use crate::engine::{Engine, DEFAULT_PORT};
use crate::{log, updates};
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
    /// Discord is running and uses ZerionDPI.
    pub connected: bool,
    /// The bypass method in use, and since when. `None` while off.
    pub running: Option<(&'static str, Instant)>,
}

enum Command {
    On { open_discord: bool },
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
    pub fn new(changed: impl Fn() + Send + 'static) -> Controller {
        let status = Arc::new(Mutex::new(Status {
            phase: Phase::Off,
            detail: OFF.into(),
            connected: false,
            running: None,
        }));
        let (commands, rx) = mpsc::channel();
        let worker = Worker {
            status: status.clone(),
            changed: Box::new(changed),
            engine: None,
            started: Instant::now(),
            connected: false,
            open_discord: false,
            restarts: Vec::new(),
        };
        let thread = std::thread::spawn(move || worker.run(rx));
        Controller { commands, status, thread: Mutex::new(Some(thread)) }
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn turn_on(&self, open_discord: bool) {
        let _ = self.commands.send(Command::On { open_discord });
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

const OFF: &str = "Discord'u açmak için düğmeye bas.";

struct Worker {
    status: Arc<Mutex<Status>>,
    changed: Box<dyn Fn() + Send>,
    engine: Option<Engine>,
    started: Instant,
    connected: bool,
    open_discord: bool,
    restarts: Vec<Instant>,
}

impl Worker {
    fn run(mut self, commands: Receiver<Command>) {
        // In case the last run crashed before it could do this itself.
        let _ = discord::disconnect_updates();
        let mut on = false;
        let mut retry_at = Instant::now();
        loop {
            let command = if on {
                commands.recv_timeout(POLL)
            } else {
                commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match command {
                Ok(Command::On { open_discord }) => {
                    on = true;
                    self.open_discord = open_discord;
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
            self.look_after_discord();
        }
    }

    fn set(&self, phase: Phase, detail: &str) {
        let running = self.engine.as_ref().map(|e| (e.method().name(), self.started));
        let new = Status { phase, detail: detail.into(), connected: self.connected, running };
        let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
        if *status != new {
            *status = new;
            drop(status);
            (self.changed)();
        }
    }

    fn start(&mut self) -> Result<(), String> {
        log!("ZerionDPI açılıyor");
        self.set(Phase::Starting, "Bağlantın test ediliyor...");
        // Loopback only: other devices on the network can not reach it.
        let listener = TcpListener::bind(("127.0.0.1", DEFAULT_PORT))
            .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
            .map_err(|e| format!("Yerel port açılamadı ({e})."))?;
        let engine = Engine::start(listener, None, true)?;
        // Also for a Discord that is opened from its own icon later.
        self.route_updates(engine.port());
        self.engine = Some(engine);
        self.started = Instant::now();
        self.restarts.clear();
        log!("ZerionDPI açık. Yalnızca Discord bu bağlantıyı kullanır.");
        Ok(())
    }

    fn route_updates(&self, port: u16) {
        if let Err(e) = discord::use_for_updates(port) {
            log!("Discord'un güncelleme ayarı yazılamadı: {e}");
        }
    }

    fn stop(&mut self) {
        self.connected = false;
        let Some(engine) = self.engine.take() else {
            self.set(Phase::Off, OFF);
            return;
        };
        // Left running, Discord would keep trying a connection that is gone.
        for app in discord::running(engine.port()).into_iter().filter(|d| d.connected) {
            log!("{} kapatılıyor", app.edition);
            if let Err(e) = discord::stop(app.edition) {
                log!("{e}");
            }
        }
        if let Err(e) = discord::disconnect_updates() {
            log!("Discord'un güncelleme ayarı geri alınamadı: {e}");
        }
        drop(engine);
        log!("ZerionDPI kapandı");
        self.set(Phase::Off, OFF);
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
        self.set(Phase::On, "Discord'u her zamanki gibi açabilirsin.");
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
