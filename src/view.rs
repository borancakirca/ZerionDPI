//! What the panel looks like: where its controls are and how pages are drawn.

use crate::paint::{Canvas, Color};
use std::time::Duration;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;
use zeriondpi::apps::Apps;
use zeriondpi::controller::{Phase, Status};
use zeriondpi::lang::tr;
use zeriondpi::latency::{self, Grade, Samples, Target};
use zeriondpi::probe::{self, Report};
use zeriondpi::roblox::State;
use zeriondpi::settings::Settings;
use zeriondpi::text;

/// Text and shapes on a colored background.
const WHITE: Color = 0xffffff;
/// Dark enough for white text on it.
const ACCENT: Color = 0x4f5bd5;

pub struct Theme {
    pub background: Color,
    sidebar: Color,
    pub card: Color,
    button: Color,
    border: Color,
    pub text: Color,
    muted: Color,
    green: Color,
    amber: Color,
    red: Color,
    grey: Color,
    focus: Color,
}

const DARK: Theme = Theme {
    background: 0x0f1218,
    sidebar: 0x151923,
    card: 0x1b202c,
    button: 0x2a3142,
    border: 0x2b3244,
    text: 0xf3f5fa,
    muted: 0xa0a9bd,
    green: 0x34c77b,
    amber: 0xe0a63a,
    red: 0xe05d5d,
    grey: 0x596277,
    focus: 0x9db8ff,
};

const LIGHT: Theme = Theme {
    background: 0xf4f6fb,
    sidebar: 0xe8ecf5,
    card: 0xffffff,
    button: 0xe2e7f2,
    border: 0xd2d9e7,
    text: 0x1a1f2b,
    muted: 0x566074,
    green: 0x1c9a57,
    amber: 0xb87a10,
    red: 0xc84141,
    grey: 0x8a93a6,
    focus: 0x2f49c8,
};

pub fn theme(light: bool) -> &'static Theme {
    if light {
        &LIGHT
    } else {
        &DARK
    }
}

/// `share` percent of `b` in `a`.
fn mix(a: Color, b: Color, share: u32) -> Color {
    let part = |shift: u32| {
        let (a, b) = (a >> shift & 0xff, b >> shift & 0xff);
        ((a * (100 - share) + b * share) / 100) << shift
    };
    part(16) | part(8) | part(0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Status,
    Test,
    Log,
    Settings,
    Help,
    Latency,
}

impl Page {
    /// In the order of the tabs' ids.
    pub const ALL: [Page; 6] =
        [Page::Status, Page::Test, Page::Log, Page::Settings, Page::Help, Page::Latency];

    /// In Windows' own icon font.
    fn icon(self) -> &'static str {
        match self {
            Page::Status => "\u{e80f}",
            Page::Test => "\u{e9d9}",
            Page::Log => "\u{e81c}",
            Page::Settings => "\u{e713}",
            Page::Help => "\u{e897}",
            Page::Latency => "\u{ec4a}",
        }
    }
}

// Ids of the controls; `TAB + n` shows page n, `CHOICE + n` is app choice n.
pub const TOGGLE: usize = 101;
pub const AUTOSTART: usize = 102;
pub const RECONNECT: usize = 104;
pub const TEST: usize = 105;
pub const COPY_TEST: usize = 106;
pub const COPY_LOG: usize = 107;
pub const LOG_FOLDER: usize = 108;
pub const ROBLOX: usize = 109;
pub const TAB: usize = 111;
pub const README: usize = 121;
pub const REPORT_PROBLEM: usize = 122;
pub const RELEASES: usize = 123;
pub const LICENSES: usize = 124;
pub const NEWER: usize = 125;
pub const CHOICE: usize = 131;
pub const NOTIFY: usize = 141;
pub const LIGHT_THEME: usize = 142;
pub const ENGLISH: usize = 143;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tab,
    Primary,
    Secondary,
    /// One of the app choices.
    Choice,
    Switch,
    Link,
}

pub struct Control {
    pub id: usize,
    /// `None` is on every page.
    pub page: Option<Page>,
    pub kind: Kind,
    pub place: Place,
    turkish: &'static str,
    english: &'static str,
}

impl Control {
    pub fn text(&self) -> &'static str {
        tr(self.turkish, self.english)
    }
}

/// Left, top, width, height in 96 dpi pixels.
pub type Place = [i32; 4];

const fn control(
    id: usize,
    page: Option<Page>,
    kind: Kind,
    place: Place,
    (turkish, english): (&'static str, &'static str),
) -> Control {
    Control { id, page, kind, place, turkish, english }
}

pub const SIZE: (i32, i32) = (880, 560);
const SIDE: i32 = 200;
pub const LOG_TEXT: Place = [240, 116, 604, 352];
const LOG_CARD: Place = [224, 104, 632, 376];

/// In the order of the Tab key.
pub const CONTROLS: [Control; 25] = {
    use Kind::*;
    use Page as P;
    [
        control(TAB, None, Tab, [12, 84, 176, 40], ("Durum", "Status")),
        control(TAB + 1, None, Tab, [12, 128, 176, 40], ("Bağlantı testi", "Connection test")),
        control(TAB + 5, None, Tab, [12, 172, 176, 40], ("Gecikme", "Latency")),
        control(TAB + 2, None, Tab, [12, 216, 176, 40], ("Günlük", "Log")),
        control(TAB + 3, None, Tab, [12, 260, 176, 40], ("Ayarlar", "Settings")),
        control(TAB + 4, None, Tab, [12, 304, 176, 40], ("Yardım", "Help")),
        control(NEWER, None, Primary, [12, 460, 176, 38], ("Yeni sürümü kur", "Install update")),
        control(TOGGLE, Some(P::Status), Primary, [700, 46, 136, 42], ("Aç", "Turn on")),
        control(RECONNECT, Some(P::Status), Secondary, [700, 96, 136, 34], ("Yeniden bağlan", "Reconnect")),
        control(
            CHOICE,
            Some(P::Status),
            Choice,
            [228, 200, 206, 38],
            ("Discord ve Roblox", "Discord and Roblox"),
        ),
        control(CHOICE + 1, Some(P::Status), Choice, [437, 200, 206, 38], ("Sadece Discord", "Only Discord")),
        control(CHOICE + 2, Some(P::Status), Choice, [646, 200, 206, 38], ("Sadece Roblox", "Only Roblox")),
        control(ROBLOX, Some(P::Status), Secondary, [564, 338, 276, 36], ("Roblox'u aç", "Open Roblox")),
        control(TEST, Some(P::Test), Primary, [720, 32, 136, 42], ("Testi başlat", "Start test")),
        control(COPY_TEST, Some(P::Test), Secondary, [224, 496, 140, 40], ("Raporu kopyala", "Copy report")),
        control(COPY_LOG, Some(P::Log), Secondary, [224, 496, 150, 40], ("Günlüğü kopyala", "Copy log")),
        control(LOG_FOLDER, Some(P::Log), Secondary, [386, 496, 120, 40], ("Klasörü aç", "Open folder")),
        control(
            AUTOSTART,
            Some(P::Settings),
            Switch,
            [224, 104, 632, 46],
            ("Bilgisayar açılınca başlat", "Start when the computer starts"),
        ),
        control(
            NOTIFY,
            Some(P::Settings),
            Switch,
            [224, 156, 632, 46],
            ("Pencere kapalıyken bildirim göster", "Show notifications while the window is closed"),
        ),
        control(LIGHT_THEME, Some(P::Settings), Switch, [224, 208, 632, 46], ("Açık tema", "Light theme")),
        control(ENGLISH, Some(P::Settings), Switch, [224, 260, 632, 46], ("English", "English")),
        control(
            README,
            Some(P::Help),
            Link,
            [224, 104, 632, 56],
            ("BENİ OKU: kullanım ve sorun giderme", "Read me: usage and problems (in Turkish)"),
        ),
        control(
            REPORT_PROBLEM,
            Some(P::Help),
            Link,
            [224, 170, 632, 56],
            ("Sorun bildir (GitHub)", "Report a problem (GitHub)"),
        ),
        control(
            RELEASES,
            Some(P::Help),
            Link,
            [224, 236, 632, 56],
            ("Bütün sürümler ve yenilikler (GitHub)", "All versions and what is new (GitHub)"),
        ),
        control(LICENSES, Some(P::Help), Link, [224, 302, 632, 56], ("Lisanslar", "Licenses")),
    ]
};

/// What is behind a button, for its corners.
fn behind(theme: &Theme, id: usize) -> Color {
    match id {
        TOGGLE | RECONNECT | ROBLOX | CHOICE..=133 => theme.card,
        NEWER | TAB..=116 => theme.sidebar,
        _ => theme.background,
    }
}

#[derive(Default)]
pub enum Test {
    #[default]
    NotRun,
    Running,
    /// Starts with the report for `Strategy::Direct`.
    Done(Vec<Report>),
}

#[derive(Default)]
pub struct Fonts {
    pub title: HFONT,
    pub bold: HFONT,
    pub text: HFONT,
    pub small: HFONT,
    pub icons: HFONT,
}

pub struct View<'a> {
    pub page: Page,
    pub status: &'a Status,
    pub test: &'a Test,
    pub last_event: &'a str,
    pub autostart: bool,
    pub settings: Settings,
    pub samples: &'a [Samples; 4],
    pub theme: &'static Theme,
    pub fonts: &'a Fonts,
    pub dpi: u32,
}

/// How a button is being used at the moment.
pub struct ButtonState {
    pub pressed: bool,
    pub hovered: bool,
    pub focused: bool,
}

const ONE_LINE: DRAW_TEXT_FORMAT = DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
const WRAPPED: DRAW_TEXT_FORMAT = DT_WORDBREAK | DT_NOPREFIX;

pub fn scaled(dpi: u32, [x, y, w, h]: Place) -> RECT {
    let px = |v: i32| v * dpi as i32 / 96;
    RECT { left: px(x), top: px(y), right: px(x + w), bottom: px(y + h) }
}

pub fn uptime(time: Duration) -> String {
    match time.as_secs() / 60 {
        0 => tr("1 dakikadan az", "under a minute").into(),
        m @ 1..60 => text!("{m} dakika", "{m} min"),
        m => {
            let (h, m) = (m / 60, m % 60);
            match m {
                0 => text!("{h} saat", "{h} h"),
                _ => text!("{h} sa {m} dk", "{h} h {m} min"),
            }
        }
    }
}

impl View<'_> {
    fn s(&self, v: f32) -> f32 {
        v * self.dpi as f32 / 96.0
    }

    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.s(x), self.s(y))
    }

    fn text(
        &self,
        c: &Canvas,
        text: &str,
        place: Place,
        font: HFONT,
        color: Color,
        format: DRAW_TEXT_FORMAT,
    ) {
        c.text(text, &scaled(self.dpi, place), font, color, format);
    }

    fn card(&self, c: &Canvas, place: Place, border: Color) {
        let r = scaled(self.dpi, place);
        c.fill_rounded(&r, self.s(10.0), self.theme.card);
        c.outline_rounded(&r, self.s(10.0), self.s(1.0), border);
    }

    fn phase_color(&self) -> Color {
        match self.status.phase {
            Phase::Off => self.theme.grey,
            Phase::Starting => self.theme.amber,
            Phase::On => self.theme.green,
            Phase::Failed => self.theme.red,
        }
    }

    /// The round switch that is also the program's icon.
    fn mark(&self, c: &Canvas, x: f32, y: f32, radius: f32, color: Color) {
        let ((x, y), r) = (self.at(x, y), self.s(radius));
        c.circle(x, y, r, color);
        c.arc((x, y), r * 0.4, (-50.0, 280.0), r * 0.11, WHITE);
        c.line((x, y - r * 0.52), (x, y - r * 0.05), r * 0.11, WHITE);
    }

    fn check(&self, c: &Canvas, x: f32, y: f32, ok: bool) {
        let w = self.s(2.0);
        if ok {
            c.line(self.at(x, y), self.at(x + 4.0, y + 4.0), w, self.theme.green);
            c.line(self.at(x + 4.0, y + 4.0), self.at(x + 11.0, y - 4.0), w, self.theme.green);
        } else {
            c.line(self.at(x + 1.0, y - 4.0), self.at(x + 9.0, y + 4.0), w, self.theme.red);
            c.line(self.at(x + 9.0, y - 4.0), self.at(x + 1.0, y + 4.0), w, self.theme.red);
        }
    }

    pub fn draw(&self, c: &Canvas) {
        c.fill_rect(&scaled(self.dpi, [0, 0, SIDE, SIZE.1 + 1]), self.theme.sidebar);
        self.mark(c, 38.0, 42.0, 15.0, self.phase_color());
        self.text(c, "ZerionDPI", [64, 22, 128, 40], self.fonts.bold, self.theme.text, ONE_LINE);
        c.circle(self.s(29.0), self.s(526.0), self.s(4.0), self.phase_color());
        let state = format!("{}  ·  {}", self.phase_name(), env!("CARGO_PKG_VERSION"));
        self.text(c, &state, [42, 514, 150, 24], self.fonts.small, self.theme.muted, ONE_LINE);
        match self.page {
            Page::Status => self.draw_status(c),
            Page::Test => self.draw_test(c),
            Page::Log => {
                let detail = tr(
                    "ZerionDPI'ın yaptığı işlemler. Yalnızca bu bilgisayarda durur.",
                    "What ZerionDPI did. It stays on this computer.",
                );
                self.heading(c, tr("Günlük", "Log"), detail);
                self.card(c, LOG_CARD, self.theme.border);
            }
            Page::Settings => self.draw_settings(c),
            Page::Latency => self.draw_latency(c),
            Page::Help => {
                let version = tr(
                    concat!("Sürüm ", env!("CARGO_PKG_VERSION"), ". Ücretsiz ve açık kaynaklı."),
                    concat!("Version ", env!("CARGO_PKG_VERSION"), ". Free and open source."),
                );
                self.heading(c, tr("Yardım", "Help"), version);
                let note = tr(
                    "ZerionDPI'ın Discord veya Roblox ile bağlantısı yoktur.",
                    "ZerionDPI is not affiliated with Discord or Roblox.",
                );
                self.text(c, note, [224, 374, 632, 24], self.fonts.small, self.theme.muted, ONE_LINE);
            }
        }
    }

    fn heading(&self, c: &Canvas, title: &str, detail: &str) {
        self.text(c, title, [224, 24, 480, 38], self.fonts.title, self.theme.text, ONE_LINE);
        self.text(c, detail, [224, 62, 484, 24], self.fonts.text, self.theme.muted, ONE_LINE);
    }

    fn phase_name(&self) -> &'static str {
        match self.status.phase {
            Phase::Off => tr("Kapalı", "Off"),
            Phase::Starting => tr("Açılıyor", "Starting"),
            Phase::On => tr("Çalışıyor", "On"),
            Phase::Failed => tr("Bağlanamadı", "Not connected"),
        }
    }

    /// The card of one app: its icon, name and state, with a colored dot.
    fn app(&self, c: &Canvas, x: i32, name: &str, icon: &str, color: Color, state: (&str, Color)) {
        let chosen = color != self.theme.grey;
        let border = if state.1 == self.theme.green {
            mix(self.theme.card, self.theme.green, 60)
        } else {
            self.theme.border
        };
        self.card(c, [x, 256, 308, 134], border);
        let tile = scaled(self.dpi, [x + 16, 272, 44, 44]);
        c.fill_rounded(&tile, self.s(10.0), if chosen { color } else { self.theme.button });
        let ink = if chosen { self.theme.text } else { self.theme.muted };
        let on_tile = if chosen { WHITE } else { self.theme.muted };
        c.text(icon, &tile, self.fonts.icons, on_tile, ONE_LINE | DT_CENTER);
        self.text(c, name, [x + 74, 270, 218, 24], self.fonts.bold, ink, ONE_LINE);
        c.circle(self.s(x as f32 + 79.0), self.s(306.0), self.s(4.0), state.1);
        self.text(c, state.0, [x + 90, 295, 206, 22], self.fonts.small, self.theme.muted, ONE_LINE);
    }

    fn draw_status(&self, c: &Canvas) {
        let status = self.status;
        let color = self.phase_color();
        self.card(c, [224, 24, 632, 128], self.theme.border);
        c.circle(self.s(282.0), self.s(88.0), self.s(42.0), mix(self.theme.card, color, 22));
        self.mark(c, 282.0, 88.0, 32.0, color);
        self.text(c, self.phase_name(), [342, 40, 346, 38], self.fonts.title, self.theme.text, ONE_LINE);
        self.text(c, &status.detail, [342, 80, 346, 62], self.fonts.text, self.theme.muted, WRAPPED);

        let question = tr("Hangisi için çalışsın?", "Which apps should it work for?");
        self.text(c, question, [224, 164, 632, 26], self.fonts.bold, self.theme.text, ONE_LINE);
        self.card(c, [224, 196, 632, 46], self.theme.border);

        let unused = (tr("Seçili değil, dokunulmaz", "Not chosen, left alone"), self.theme.grey);
        let discord = match (status.phase, status.connected) {
            _ if !status.apps.discord() => unused,
            (_, true) => (tr("Bağlı", "Connected"), self.theme.green),
            (Phase::On, _) => (tr("Açılması bekleniyor", "Waiting for it to open"), self.theme.amber),
            (Phase::Starting, _) => (tr("Hazırlanıyor", "Getting ready"), self.theme.amber),
            _ => (tr("Bağlı değil", "Not connected"), self.theme.grey),
        };
        let progress;
        let roblox = match status.roblox {
            _ if !status.apps.roblox() => unused,
            State::NotInstalled => (tr("Kurulu değil", "Not installed"), self.theme.grey),
            State::Closed => (tr("Kapalı", "Closed"), self.theme.grey),
            State::Downloading(percent) => {
                progress = text!("İndiriliyor: %{percent}", "Downloading: {percent}%");
                (progress.as_str(), self.theme.amber)
            }
            State::Installing => {
                (tr("Kuruluyor, bitince açılır", "Installing, opens when done"), self.theme.amber)
            }
            State::Opening => (tr("Açılıyor", "Opening"), self.theme.amber),
            State::Connected => (tr("Bağlı", "Connected"), self.theme.green),
            State::Outside => (tr("ZerionDPI dışında açık", "Open without ZerionDPI"), self.theme.amber),
            State::Failed => (tr("Olmadı. Günlük'e bak", "Failed. See the log"), self.theme.red),
        };
        let tile = |chosen, color| if chosen { color } else { self.theme.grey };
        self.app(c, 224, "Discord", "\u{e8bd}", tile(status.apps.discord(), 0x5865f2), discord);
        self.app(c, 548, "Roblox", "\u{e7fc}", tile(status.apps.roblox(), 0x2f7fd6), roblox);
        let note = |x, text| {
            self.text(c, text, [x, 338, 276, 36], self.fonts.small, self.theme.muted, ONE_LINE);
        };
        if status.apps.discord() {
            note(240, tr("Ses doğrudan Discord'a gider", "Voice goes straight to Discord"));
        }
        if roblox.1 == self.theme.green {
            note(564, tr("Oyun doğrudan Roblox'a bağlanır", "The game connects straight to Roblox"));
        }

        self.card(c, [224, 404, 632, 66], self.theme.border);
        let running = status.running;
        let target = if status.apps.discord() { Target::Discord } else { Target::Roblox };
        let delay = self.samples[target as usize].last();
        let delay_name = match target {
            Target::Roblox => tr("Roblox gecikmesi", "Roblox latency"),
            _ => tr("Discord gecikmesi", "Discord latency"),
        };
        let facts = [
            (tr("Yöntem", "Method"), running.map_or("-".into(), |(method, _)| method.to_string())),
            (delay_name, delay.map_or("-".into(), |ms| format!("{ms:.0} ms"))),
            (
                tr("Açık kalma süresi", "On for"),
                running.map_or("-".into(), |(_, since)| uptime(since.elapsed())),
            ),
            (
                tr("Başlangıç", "Start"),
                if self.autostart { tr("Otomatik", "Automatic") } else { tr("Elle", "By hand") }.into(),
            ),
        ];
        for (x, (name, value)) in [240, 394, 548, 702].into_iter().zip(&facts) {
            self.text(c, name, [x, 414, 146, 20], self.fonts.small, self.theme.muted, ONE_LINE);
            self.text(c, value, [x, 435, 146, 24], self.fonts.bold, self.theme.text, ONE_LINE);
        }
        self.text(
            c,
            tr("Son işlem", "Latest"),
            [224, 484, 70, 22],
            self.fonts.small,
            self.theme.muted,
            ONE_LINE,
        );
        let last =
            if self.last_event.is_empty() { tr("Henüz işlem yok", "Nothing yet") } else { self.last_event };
        self.text(c, last, [296, 484, 560, 22], self.fonts.small, self.theme.text, ONE_LINE);
        let others = tr(
            "Diğer oyun ve programlar doğrudan bağlanır, ZerionDPI onlara dokunmaz.",
            "Other games and programs connect directly, ZerionDPI does not touch them.",
        );
        self.text(c, others, [224, 510, 632, 22], self.fonts.small, self.theme.muted, ONE_LINE);
    }

    fn draw_test(&self, c: &Canvas) {
        let detail = match self.test {
            Test::NotRun => tr(
                "Yöntemleri hattında dener. Discord, Roblox ve ayarlar etkilenmez.",
                "Tries every method. Discord, Roblox and settings stay as they are.",
            )
            .into(),
            Test::Running => {
                tr("Deneniyor, birkaç saniye sürer...", "Testing, this takes a few seconds...").into()
            }
            Test::Done(reports) if reports[0].passed() == reports[0].hosts.len() => {
                tr("Bu hatta engel görünmüyor.", "This line does not seem to be blocked.").into()
            }
            Test::Done(reports) => match probe::best(&reports[1..]) {
                Some(b) => {
                    let name = b.strategy.name();
                    text!("Hattına en uygun yöntem: {name}", "Best method for your line: {name}")
                }
                None => tr(
                    "Sunuculara ulaşılamadı. İnternet bağlantını kontrol et.",
                    "The servers can not be reached. Check your internet connection.",
                )
                .into(),
            },
        };
        self.heading(c, tr("Bağlantı testi", "Connection test"), &detail);
        self.card(c, [224, 104, 308, 376], self.theme.border);
        self.card(c, [548, 104, 308, 376], self.theme.border);
        self.text(
            c,
            tr("Yöntemler", "Methods"),
            [240, 118, 276, 28],
            self.fonts.bold,
            self.theme.text,
            ONE_LINE,
        );
        let servers = tr("Discord ve Roblox sunucuları", "Discord and Roblox servers");
        self.text(c, servers, [564, 118, 276, 28], self.fonts.bold, self.theme.text, ONE_LINE);
        let Test::Done(reports) = self.test else {
            for x in [240, 564] {
                self.text(
                    c,
                    tr("Henüz sonuç yok", "No results yet"),
                    [x, 152, 276, 28],
                    self.fonts.text,
                    self.theme.muted,
                    ONE_LINE,
                );
            }
            return;
        };
        let row = |x: i32, i: usize, ok: bool, name: &str, result: &str| {
            let y = 158 + 42 * i as i32;
            self.check(c, x as f32, y as f32 + 14.0, ok);
            self.text(c, name, [x + 24, y, 166, 28], self.fonts.text, self.theme.text, ONE_LINE);
            let right = ONE_LINE | DT_RIGHT;
            self.text(c, result, [x + 190, y, 86, 28], self.fonts.text, self.theme.muted, right);
        };
        let total = reports[0].hosts.len();
        for (i, r) in reports.iter().enumerate() {
            let name = if i == 0 { tr("ZerionDPI olmadan", "Without ZerionDPI") } else { r.strategy.name() };
            let result = match r.passed() {
                0 => tr("çalışmıyor", "blocked").into(),
                n if n == total => tr("çalışıyor", "works").into(),
                n => text!("{n}/{total} açık", "{n}/{total} open"),
            };
            row(240, i, r.passed() == total, name, &result);
        }
        let Some(best) = probe::best(&reports[1..]).or(reports.get(1)) else { return };
        for (i, (host, result)) in best.hosts.iter().zip(&best.results).enumerate() {
            let text = result
                .as_ref()
                .map_or(tr("ulaşılamadı", "failed").into(), |t| format!("{} ms", t.as_millis()));
            row(564, i, result.is_ok(), host, &text);
        }
    }

    fn draw_settings(&self, c: &Canvas) {
        self.heading(
            c,
            tr("Ayarlar", "Settings"),
            tr("Yönetici izni gerekmez.", "Admin rights are not needed."),
        );
        self.card(c, [224, 318, 632, 218], self.theme.border);
        let title = tr("Bilgisayarında neyi değiştirir?", "What does it change on your computer?");
        self.text(c, title, [244, 328, 592, 28], self.fonts.bold, self.theme.text, ONE_LINE);
        let text = tr(
            "Discord'un ayar dosyasına tek satır ekler. ZerionDPI kapanınca siler.\n\n\
             Açtığı Roblox'a, yalnızca o çalışırken geçerli bir proxy bilgisi verir.\n\n\
             İlk seçenek açıksa sana ait bir başlangıç kaydı ekler. Kapatınca siler.\n\n\
             Sürücü, DNS, sistem proxy'si ve sertifikalar aynı kalır.",
            "It adds one line to Discord's settings file, and removes it when turned off.\n\n\
             It gives the Roblox that it opens a proxy address, only while that runs.\n\n\
             The first switch adds a start-up entry for your user, and removes it again.\n\n\
             Drivers, DNS, the system proxy and certificates stay the same.",
        );
        self.text(c, text, [244, 360, 592, 172], self.fonts.text, self.theme.muted, WRAPPED);
    }

    fn draw_latency(&self, c: &Canvas) {
        let t = self.theme;
        let detail = tr(
            "Gecikmenin nerede oluştuğunu gösterir. Sayfa açıkken ölçer.",
            "Shows where delay comes from. Measures while this page is open.",
        );
        self.heading(c, tr("Gecikme", "Latency"), detail);

        let (grade, advice) = latency::verdict(self.samples);
        let color = match grade {
            Grade::Unknown => t.grey,
            Grade::Good => t.green,
            Grade::Poor => t.amber,
        };
        self.card(c, [224, 104, 632, 60], t.border);
        c.circle(self.s(246.0), self.s(134.0), self.s(5.0), color);
        // DrawText centers only single lines, so the box fits two lines.
        let advice_place =
            if advice.chars().count() > 78 { [264, 115, 576, 42] } else { [264, 124, 576, 24] };
        self.text(c, &advice, advice_place, self.fonts.text, t.text, WRAPPED);

        let rows = [
            (tr("Modem", "Modem"), tr("Evindeki bağlantı", "Your home network")),
            (tr("İnternet", "Internet"), tr("Hattın (1.1.1.1)", "Your line (1.1.1.1)")),
            ("Discord", tr("Mesaj sunucusu", "Message server")),
            ("Roblox", tr("Site ve giriş sunucusu", "Site and login server")),
        ];
        for ((name, what), (i, samples)) in rows.into_iter().zip(self.samples.iter().enumerate()) {
            let y = 174 + 84 * i as i32;
            self.card(c, [224, y, 632, 76], t.border);
            self.text(c, name, [244, y + 14, 170, 24], self.fonts.bold, t.text, ONE_LINE);
            self.text(c, what, [244, y + 38, 170, 22], self.fonts.small, t.muted, ONE_LINE);
            self.chart(c, [420, y + 14, 190, 48], samples);

            let right = ONE_LINE | DT_RIGHT;
            let Some(average) = samples.average() else {
                let text = match samples.iter().next() {
                    None => "-",
                    Some(_) => tr("yanıt vermiyor", "no answer"),
                };
                self.text(c, text, [630, y + 26, 210, 24], self.fonts.text, t.muted, right);
                continue;
            };
            let now = samples.last().map_or(tr("kayıp", "lost").into(), |ms| format!("{ms:.0} ms"));
            self.text(c, &now, [630, y + 14, 210, 24], self.fonts.bold, t.text, right);
            let (jitter, loss) = (samples.jitter().unwrap_or_default(), samples.loss());
            let more = text!(
                "ort. {average:.0} · oynama {jitter:.0} · kayıp %{loss}",
                "avg {average:.0} · jitter {jitter:.0} · loss {loss}%"
            );
            self.text(c, &more, [620, y + 38, 220, 22], self.fonts.small, t.muted, right);
        }
        let note = tr(
            "Oyun ve ses ZerionDPI'dan geçmez; ZerionDPI ping'ini artırmaz ve düşürmez.",
            "Games and voice do not pass through ZerionDPI; it neither raises nor lowers your ping.",
        );
        self.text(c, note, [224, 516, 632, 24], self.fonts.small, t.muted, ONE_LINE);
    }

    /// The measurements as a line, the newest at the right; lost ones as dots.
    fn chart(&self, c: &Canvas, [x, y, w, h]: Place, samples: &Samples) {
        let highest = samples.iter().flatten().fold(40.0_f32, f32::max);
        let count = samples.iter().count();
        let step = w as f32 / 59.0;
        let bottom = (y + h) as f32;
        c.line(self.at(x as f32, bottom), self.at((x + w) as f32, bottom), self.s(1.0), self.theme.border);
        let mut before = None;
        for (i, sample) in samples.iter().enumerate() {
            let px = (x + w) as f32 - step * (count - 1 - i) as f32;
            let Some(ms) = sample else {
                c.circle(self.s(px), self.s(bottom), self.s(2.0), self.theme.red);
                before = None;
                continue;
            };
            let point = self.at(px, bottom - 2.0 - ms / highest * (h - 4) as f32);
            if let Some(from) = before {
                c.line(from, point, self.s(1.5), self.theme.green);
            }
            before = Some(point);
        }
    }

    fn switched_on(&self, id: usize) -> bool {
        match id {
            AUTOSTART => self.autostart,
            NOTIFY => self.settings.notify,
            LIGHT_THEME => self.settings.light,
            ENGLISH => self.settings.english,
            _ => false,
        }
    }

    /// `r` is the whole button, starting at 0, 0.
    pub fn draw_button(&self, c: &Canvas, control: &Control, text: &str, r: &RECT, state: ButtonState) {
        let (w, middle) = (r.right as f32, r.bottom as f32 / 2.0);
        // While on, the switch steps back behind the state it shows.
        let on = control.id == TOGGLE && self.status.phase != Phase::Off;
        let kind = if on { Kind::Secondary } else { control.kind };
        let selected = match kind {
            Kind::Tab => control.id == TAB + self.page as usize,
            Kind::Choice => Apps::ALL.get(control.id - CHOICE) == Some(&self.status.apps),
            _ => false,
        };
        let behind = behind(self.theme, control.id);
        let fill = match kind {
            Kind::Primary => ACCENT,
            Kind::Choice if selected => ACCENT,
            Kind::Tab if selected => mix(self.theme.sidebar, self.theme.text, 10),
            Kind::Secondary => self.theme.button,
            Kind::Switch | Kind::Link => self.theme.card,
            Kind::Tab | Kind::Choice => behind,
        };
        let fill = match (state.pressed, state.hovered) {
            (true, _) => mix(fill, self.theme.background, 25),
            (_, true) => mix(fill, self.theme.text, 8),
            _ => fill,
        };
        c.fill_rect(r, behind);
        c.fill_rounded(r, self.s(8.0), fill);
        if matches!(kind, Kind::Switch | Kind::Link) {
            c.outline_rounded(r, self.s(8.0), self.s(1.0), self.theme.border);
        }
        if state.focused {
            let edge = self.s(1.0) as i32;
            let inner = RECT { left: edge, top: edge, right: r.right - edge, bottom: r.bottom - edge };
            c.outline_rounded(&inner, self.s(7.0), self.s(2.0), self.theme.focus);
        }
        match kind {
            Kind::Primary | Kind::Secondary | Kind::Choice => {
                let color = match kind {
                    Kind::Secondary => self.theme.text,
                    Kind::Choice if !selected => self.theme.muted,
                    _ => WHITE,
                };
                return c.text(text, r, self.fonts.bold, color, ONE_LINE | DT_CENTER);
            }
            Kind::Tab => {
                let color = if selected || state.hovered { self.theme.text } else { self.theme.muted };
                let (mut icon, mut label) = (*r, *r);
                icon.right = self.s(44.0) as i32;
                label.left = icon.right;
                c.text(
                    Page::ALL[control.id - TAB].icon(),
                    &icon,
                    self.fonts.icons,
                    color,
                    ONE_LINE | DT_CENTER,
                );
                c.text(text, &label, self.fonts.text, color, ONE_LINE);
                if selected {
                    let x = self.s(3.0);
                    c.line((x, middle - self.s(7.0)), (x, middle + self.s(7.0)), self.s(3.0), ACCENT);
                }
                return;
            }
            Kind::Switch | Kind::Link => {}
        }

        let mut label = *r;
        label.left += self.s(20.0) as i32;
        c.text(text, &label, self.fonts.text, self.theme.text, ONE_LINE);
        let right = w - self.s(20.0);
        if kind == Kind::Switch {
            let track = RECT {
                left: (right - self.s(40.0)) as i32,
                top: (middle - self.s(11.0)) as i32,
                right: right as i32,
                bottom: (middle + self.s(11.0)) as i32,
            };
            let on = self.switched_on(control.id);
            c.fill_rounded(&track, self.s(10.5), if on { self.theme.green } else { self.theme.grey });
            let knob = right - self.s(if on { 11.5 } else { 29.0 });
            c.circle(knob, middle - 0.5, self.s(8.0), WHITE);
        } else {
            let d = self.s(5.0);
            c.line((right - d, middle - d), (right, middle), self.s(2.0), self.theme.muted);
            c.line((right, middle), (right - d, middle + d), self.s(2.0), self.theme.muted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_and_choice_has_its_button() {
        let count = |kind| CONTROLS.iter().filter(|c| c.kind == kind).count();
        assert_eq!((count(Kind::Tab), count(Kind::Choice)), (Page::ALL.len(), Apps::ALL.len()));
        for (i, apps) in Apps::ALL.iter().enumerate() {
            assert!(CONTROLS.iter().any(|c| c.id == CHOICE + i && c.turkish == apps.name()));
        }
    }

    #[test]
    fn tells_the_uptime_in_words() {
        let t = |m: u64| uptime(Duration::from_secs(m * 60 + 30));
        assert_eq!(t(0), "1 dakikadan az");
        assert_eq!(t(59), "59 dakika");
        assert_eq!(t(120), "2 saat");
        assert_eq!(t(135), "2 sa 15 dk");
    }

    #[test]
    fn controls_fit_and_do_not_overlap() {
        for (i, a) in CONTROLS.iter().enumerate() {
            let [x, y, w, h] = a.place;
            assert!(x + w <= SIZE.0 && y + h <= SIZE.1, "{}", a.turkish);
            for b in &CONTROLS[i + 1..] {
                assert_ne!(a.id, b.id);
                let [bx, by, bw, bh] = b.place;
                let together = a.page.is_none() || b.page.is_none() || a.page == b.page;
                let apart = x + w <= bx || bx + bw <= x || y + h <= by || by + bh <= y;
                assert!(!together || apart, "{} / {}", a.turkish, b.turkish);
            }
        }
    }
}
