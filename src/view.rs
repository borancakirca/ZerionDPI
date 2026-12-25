//! What the panel looks like: where its controls are and how pages are drawn.

use crate::paint::{Canvas, Color};
use std::time::Duration;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;
use zeriondpi::apps::Apps;
use zeriondpi::controller::{Phase, Status};
use zeriondpi::probe::{self, Report};
use zeriondpi::roblox::State;

pub const BACKGROUND: Color = 0x0f1218;
const SIDEBAR: Color = 0x151923;
pub const CARD: Color = 0x1b202c;
const BUTTON: Color = 0x2a3142;
const BORDER: Color = 0x2b3244;
pub const TEXT: Color = 0xf3f5fa;
const MUTED: Color = 0xa0a9bd;
/// Dark enough for white text on it.
const ACCENT: Color = 0x4f5bd5;
const GREEN: Color = 0x34c77b;
const AMBER: Color = 0xe0a63a;
const RED: Color = 0xe05d5d;
const GREY: Color = 0x596277;
const FOCUS: Color = 0x9db8ff;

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
}

impl Page {
    pub const ALL: [Page; 5] = [Page::Status, Page::Test, Page::Log, Page::Settings, Page::Help];

    /// In Windows' own icon font.
    fn icon(self) -> &'static str {
        match self {
            Page::Status => "\u{e80f}",
            Page::Test => "\u{e9d9}",
            Page::Log => "\u{e81c}",
            Page::Settings => "\u{e713}",
            Page::Help => "\u{e897}",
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
    pub text: &'static str,
}

/// Left, top, width, height in 96 dpi pixels.
pub type Place = [i32; 4];

const fn control(id: usize, page: Option<Page>, kind: Kind, place: Place, text: &'static str) -> Control {
    Control { id, page, kind, place, text }
}

pub const SIZE: (i32, i32) = (880, 560);
const SIDE: i32 = 200;
pub const LOG_TEXT: Place = [240, 116, 604, 352];
const LOG_CARD: Place = [224, 104, 632, 376];

/// In the order of the Tab key.
pub const CONTROLS: [Control; 21] = {
    use Kind::*;
    use Page as P;
    [
        control(TAB, None, Tab, [12, 84, 176, 40], "Durum"),
        control(TAB + 1, None, Tab, [12, 128, 176, 40], "Bağlantı testi"),
        control(TAB + 2, None, Tab, [12, 172, 176, 40], "Günlük"),
        control(TAB + 3, None, Tab, [12, 216, 176, 40], "Ayarlar"),
        control(TAB + 4, None, Tab, [12, 260, 176, 40], "Yardım"),
        control(NEWER, None, Primary, [12, 460, 176, 38], "Yeni sürümü indir"),
        control(TOGGLE, Some(P::Status), Primary, [700, 46, 136, 42], "Aç"),
        control(RECONNECT, Some(P::Status), Secondary, [700, 96, 136, 34], "Yeniden bağlan"),
        control(CHOICE, Some(P::Status), Choice, [228, 200, 206, 38], "Discord ve Roblox"),
        control(CHOICE + 1, Some(P::Status), Choice, [437, 200, 206, 38], "Sadece Discord"),
        control(CHOICE + 2, Some(P::Status), Choice, [646, 200, 206, 38], "Sadece Roblox"),
        control(ROBLOX, Some(P::Status), Secondary, [564, 338, 276, 36], "Roblox'u aç"),
        control(TEST, Some(P::Test), Primary, [720, 32, 136, 42], "Testi başlat"),
        control(COPY_TEST, Some(P::Test), Secondary, [224, 496, 140, 40], "Raporu kopyala"),
        control(COPY_LOG, Some(P::Log), Secondary, [224, 496, 150, 40], "Günlüğü kopyala"),
        control(LOG_FOLDER, Some(P::Log), Secondary, [386, 496, 120, 40], "Klasörü aç"),
        control(AUTOSTART, Some(P::Settings), Switch, [224, 104, 632, 56], "Bilgisayar açılınca başlat"),
        control(README, Some(P::Help), Link, [224, 104, 632, 56], "BENİ OKU: kullanım ve sorun giderme"),
        control(REPORT_PROBLEM, Some(P::Help), Link, [224, 170, 632, 56], "Sorun bildir (GitHub)"),
        control(RELEASES, Some(P::Help), Link, [224, 236, 632, 56], "Yeni sürüm var mı bak (GitHub)"),
        control(LICENSES, Some(P::Help), Link, [224, 302, 632, 56], "Lisanslar"),
    ]
};

/// What is behind a button, for its corners.
fn behind(id: usize) -> Color {
    match id {
        TOGGLE | RECONNECT | ROBLOX | CHOICE..=133 => CARD,
        NEWER | TAB..=115 => SIDEBAR,
        _ => BACKGROUND,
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
        0 => "1 dakikadan az".into(),
        m @ 1..60 => format!("{m} dakika"),
        m if m % 60 == 0 => format!("{} saat", m / 60),
        m => format!("{} sa {} dk", m / 60, m % 60),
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
        c.fill_rounded(&r, self.s(10.0), CARD);
        c.outline_rounded(&r, self.s(10.0), self.s(1.0), border);
    }

    fn phase_color(&self) -> Color {
        match self.status.phase {
            Phase::Off => GREY,
            Phase::Starting => AMBER,
            Phase::On => GREEN,
            Phase::Failed => RED,
        }
    }

    /// The round switch that is also the program's icon.
    fn mark(&self, c: &Canvas, x: f32, y: f32, radius: f32, color: Color) {
        let ((x, y), r) = (self.at(x, y), self.s(radius));
        c.circle(x, y, r, color);
        c.arc((x, y), r * 0.4, (-50.0, 280.0), r * 0.11, TEXT);
        c.line((x, y - r * 0.52), (x, y - r * 0.05), r * 0.11, TEXT);
    }

    fn check(&self, c: &Canvas, x: f32, y: f32, ok: bool) {
        let w = self.s(2.0);
        if ok {
            c.line(self.at(x, y), self.at(x + 4.0, y + 4.0), w, GREEN);
            c.line(self.at(x + 4.0, y + 4.0), self.at(x + 11.0, y - 4.0), w, GREEN);
        } else {
            c.line(self.at(x + 1.0, y - 4.0), self.at(x + 9.0, y + 4.0), w, RED);
            c.line(self.at(x + 9.0, y - 4.0), self.at(x + 1.0, y + 4.0), w, RED);
        }
    }

    pub fn draw(&self, c: &Canvas) {
        c.fill_rect(&scaled(self.dpi, [0, 0, SIDE, SIZE.1 + 1]), SIDEBAR);
        self.mark(c, 38.0, 42.0, 15.0, self.phase_color());
        self.text(c, "ZerionDPI", [64, 22, 128, 40], self.fonts.bold, TEXT, ONE_LINE);
        c.circle(self.s(29.0), self.s(526.0), self.s(4.0), self.phase_color());
        let state = format!("{}  ·  {}", self.phase_name(), env!("CARGO_PKG_VERSION"));
        self.text(c, &state, [42, 514, 150, 24], self.fonts.small, MUTED, ONE_LINE);
        match self.page {
            Page::Status => self.draw_status(c),
            Page::Test => self.draw_test(c),
            Page::Log => {
                self.heading(c, "Günlük", "ZerionDPI'ın yaptığı işlemler. Yalnızca bu bilgisayarda durur.");
                self.card(c, LOG_CARD, BORDER);
            }
            Page::Settings => self.draw_settings(c),
            Page::Help => {
                let version = concat!("Sürüm ", env!("CARGO_PKG_VERSION"), ". Ücretsiz ve açık kaynaklı.");
                self.heading(c, "Yardım", version);
                let note = "ZerionDPI'ın Discord veya Roblox ile bağlantısı yoktur.";
                self.text(c, note, [224, 374, 632, 24], self.fonts.small, MUTED, ONE_LINE);
            }
        }
    }

    fn heading(&self, c: &Canvas, title: &str, detail: &str) {
        self.text(c, title, [224, 24, 480, 38], self.fonts.title, TEXT, ONE_LINE);
        self.text(c, detail, [224, 62, 484, 24], self.fonts.text, MUTED, ONE_LINE);
    }

    fn phase_name(&self) -> &'static str {
        match self.status.phase {
            Phase::Off => "Kapalı",
            Phase::Starting => "Açılıyor",
            Phase::On => "Çalışıyor",
            Phase::Failed => "Bağlanamadı",
        }
    }

    /// The card of one app: its icon, name and state, with a colored dot.
    fn app(&self, c: &Canvas, x: i32, name: &str, icon: &str, color: Color, state: (&str, Color)) {
        let chosen = color != GREY;
        let border = if state.1 == GREEN { mix(CARD, GREEN, 60) } else { BORDER };
        self.card(c, [x, 256, 308, 134], border);
        let tile = scaled(self.dpi, [x + 16, 272, 44, 44]);
        c.fill_rounded(&tile, self.s(10.0), if chosen { color } else { BUTTON });
        let ink = if chosen { TEXT } else { MUTED };
        c.text(icon, &tile, self.fonts.icons, ink, ONE_LINE | DT_CENTER);
        self.text(c, name, [x + 74, 270, 218, 24], self.fonts.bold, ink, ONE_LINE);
        c.circle(self.s(x as f32 + 79.0), self.s(306.0), self.s(4.0), state.1);
        self.text(c, state.0, [x + 90, 295, 206, 22], self.fonts.small, MUTED, ONE_LINE);
    }

    fn draw_status(&self, c: &Canvas) {
        let status = self.status;
        let color = self.phase_color();
        self.card(c, [224, 24, 632, 128], BORDER);
        c.circle(self.s(282.0), self.s(88.0), self.s(42.0), mix(CARD, color, 22));
        self.mark(c, 282.0, 88.0, 32.0, color);
        self.text(c, self.phase_name(), [342, 40, 346, 38], self.fonts.title, TEXT, ONE_LINE);
        self.text(c, &status.detail, [342, 80, 346, 62], self.fonts.text, MUTED, WRAPPED);

        let question = "Hangisi için çalışsın?";
        self.text(c, question, [224, 164, 632, 26], self.fonts.bold, TEXT, ONE_LINE);
        self.card(c, [224, 196, 632, 46], BORDER);

        let unused = ("Seçili değil, dokunulmaz", GREY);
        let discord = match (status.phase, status.connected) {
            _ if !status.apps.discord() => unused,
            (_, true) => ("Bağlı", GREEN),
            (Phase::On, _) => ("Açılması bekleniyor", AMBER),
            (Phase::Starting, _) => ("Hazırlanıyor", AMBER),
            _ => ("Bağlı değil", GREY),
        };
        let progress;
        let roblox = match status.roblox {
            _ if !status.apps.roblox() => unused,
            State::NotInstalled => ("Kurulu değil", GREY),
            State::Closed => ("Kapalı", GREY),
            State::Downloading(percent) => {
                progress = format!("İndiriliyor: %{percent}");
                (progress.as_str(), AMBER)
            }
            State::Installing => ("Kuruluyor, bitince açılır", AMBER),
            State::Opening => ("Açılıyor", AMBER),
            State::Connected => ("Bağlı", GREEN),
            State::Outside => ("ZerionDPI dışında açık", AMBER),
            State::Failed => ("Olmadı. Günlük'e bak", RED),
        };
        let tile = |chosen, color| if chosen { color } else { GREY };
        self.app(c, 224, "Discord", "\u{e8bd}", tile(status.apps.discord(), 0x5865f2), discord);
        self.app(c, 548, "Roblox", "\u{e7fc}", tile(status.apps.roblox(), 0x2f7fd6), roblox);
        let note = |x, text| {
            self.text(c, text, [x, 338, 276, 36], self.fonts.small, MUTED, ONE_LINE);
        };
        if status.apps.discord() {
            note(240, "Ses doğrudan Discord'a gider");
        }
        if roblox.1 == GREEN {
            note(564, "Oyun doğrudan Roblox'a bağlanır");
        }

        self.card(c, [224, 404, 632, 66], BORDER);
        let running = status.running;
        let facts = [
            ("Yöntem", running.map_or("-".into(), |(method, _)| method.to_string())),
            ("Adresler", if running.is_some() { "Şifreli DNS" } else { "-" }.into()),
            ("Açık kalma süresi", running.map_or("-".into(), |(_, since)| uptime(since.elapsed()))),
            ("Başlangıç", if self.autostart { "Otomatik" } else { "Elle" }.into()),
        ];
        for (x, (name, value)) in [240, 394, 548, 702].into_iter().zip(&facts) {
            self.text(c, name, [x, 414, 146, 20], self.fonts.small, MUTED, ONE_LINE);
            self.text(c, value, [x, 435, 146, 24], self.fonts.bold, TEXT, ONE_LINE);
        }
        self.text(c, "Son işlem", [224, 484, 70, 22], self.fonts.small, MUTED, ONE_LINE);
        let last = if self.last_event.is_empty() { "Henüz işlem yok" } else { self.last_event };
        self.text(c, last, [296, 484, 560, 22], self.fonts.small, TEXT, ONE_LINE);
        let others = "Diğer oyun ve programlar doğrudan bağlanır, ZerionDPI onlara dokunmaz.";
        self.text(c, others, [224, 510, 632, 22], self.fonts.small, MUTED, ONE_LINE);
    }

    fn draw_test(&self, c: &Canvas) {
        let detail = match self.test {
            Test::NotRun => "Yöntemleri hattında dener. Discord, Roblox ve ayarlar etkilenmez.".into(),
            Test::Running => "Deneniyor, birkaç saniye sürer...".into(),
            Test::Done(reports) if reports[0].passed() == reports[0].hosts.len() => {
                "Bu hatta engel görünmüyor.".into()
            }
            Test::Done(reports) => match probe::best(&reports[1..]) {
                Some(b) => format!("Hattına en uygun yöntem: {}", b.strategy.name()),
                None => "Sunuculara ulaşılamadı. İnternet bağlantını kontrol et.".into(),
            },
        };
        self.heading(c, "Bağlantı testi", &detail);
        self.card(c, [224, 104, 308, 376], BORDER);
        self.card(c, [548, 104, 308, 376], BORDER);
        self.text(c, "Yöntemler", [240, 118, 276, 28], self.fonts.bold, TEXT, ONE_LINE);
        self.text(c, "Discord ve Roblox sunucuları", [564, 118, 276, 28], self.fonts.bold, TEXT, ONE_LINE);
        let Test::Done(reports) = self.test else {
            for x in [240, 564] {
                self.text(c, "Henüz sonuç yok", [x, 152, 276, 28], self.fonts.text, MUTED, ONE_LINE);
            }
            return;
        };
        let row = |x: i32, i: usize, ok: bool, name: &str, result: &str| {
            let y = 158 + 42 * i as i32;
            self.check(c, x as f32, y as f32 + 14.0, ok);
            self.text(c, name, [x + 24, y, 166, 28], self.fonts.text, TEXT, ONE_LINE);
            let right = ONE_LINE | DT_RIGHT;
            self.text(c, result, [x + 190, y, 86, 28], self.fonts.text, MUTED, right);
        };
        let total = reports[0].hosts.len();
        for (i, r) in reports.iter().enumerate() {
            let name = if i == 0 { "ZerionDPI olmadan" } else { r.strategy.name() };
            let result = match r.passed() {
                0 => "çalışmıyor".into(),
                n if n == total => "çalışıyor".into(),
                n => format!("{n}/{total} açık"),
            };
            row(240, i, r.passed() == total, name, &result);
        }
        let Some(best) = probe::best(&reports[1..]).or(reports.get(1)) else { return };
        for (i, (host, result)) in best.hosts.iter().zip(&best.results).enumerate() {
            let text = result.as_ref().map_or("ulaşılamadı".into(), |t| format!("{} ms", t.as_millis()));
            row(564, i, result.is_ok(), host, &text);
        }
    }

    fn draw_settings(&self, c: &Canvas) {
        self.heading(c, "Ayarlar", "Yönetici izni gerekmez.");
        self.card(c, [224, 176, 632, 236], BORDER);
        let title = "Bilgisayarında neyi değiştirir?";
        self.text(c, title, [244, 190, 592, 28], self.fonts.bold, TEXT, ONE_LINE);
        let text =
            "Discord'un ayar dosyasına güncellemeler için tek satır ekler. ZerionDPI kapanınca siler.\n\n\
             Açtığı Roblox'a, yalnızca o çalışırken geçerli bir proxy bilgisi verir. Oyuna dokunmaz.\n\n\
             Yukarıdaki seçenek açıksa sana ait bir başlangıç kaydı ekler. Seçeneği kapatınca siler.\n\n\
             Sürücü, DNS, sistem proxy'si ve sertifikalar aynı kalır.";
        self.text(c, text, [244, 226, 592, 176], self.fonts.text, MUTED, WRAPPED);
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
        let behind = behind(control.id);
        let fill = match kind {
            Kind::Primary => ACCENT,
            Kind::Choice if selected => ACCENT,
            Kind::Tab if selected => mix(SIDEBAR, TEXT, 10),
            Kind::Secondary => BUTTON,
            Kind::Switch | Kind::Link => CARD,
            Kind::Tab | Kind::Choice => behind,
        };
        let fill = match (state.pressed, state.hovered) {
            (true, _) => mix(fill, BACKGROUND, 25),
            (_, true) => mix(fill, TEXT, 8),
            _ => fill,
        };
        c.fill_rect(r, behind);
        c.fill_rounded(r, self.s(8.0), fill);
        if matches!(kind, Kind::Switch | Kind::Link) {
            c.outline_rounded(r, self.s(8.0), self.s(1.0), BORDER);
        }
        if state.focused {
            let edge = self.s(1.0) as i32;
            let inner = RECT { left: edge, top: edge, right: r.right - edge, bottom: r.bottom - edge };
            c.outline_rounded(&inner, self.s(7.0), self.s(2.0), FOCUS);
        }
        match kind {
            Kind::Primary | Kind::Secondary | Kind::Choice => {
                let color = if kind == Kind::Choice && !selected { MUTED } else { TEXT };
                return c.text(text, r, self.fonts.bold, color, ONE_LINE | DT_CENTER);
            }
            Kind::Tab => {
                let color = if selected || state.hovered { TEXT } else { MUTED };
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
        c.text(text, &label, self.fonts.text, TEXT, ONE_LINE);
        let right = w - self.s(20.0);
        if kind == Kind::Switch {
            let track = RECT {
                left: (right - self.s(40.0)) as i32,
                top: (middle - self.s(11.0)) as i32,
                right: right as i32,
                bottom: (middle + self.s(11.0)) as i32,
            };
            c.fill_rounded(&track, self.s(10.5), if self.autostart { GREEN } else { GREY });
            let knob = right - self.s(if self.autostart { 11.5 } else { 29.0 });
            c.circle(knob, middle - 0.5, self.s(8.0), TEXT);
        } else {
            let d = self.s(5.0);
            c.line((right - d, middle - d), (right, middle), self.s(2.0), MUTED);
            c.line((right, middle), (right - d, middle + d), self.s(2.0), MUTED);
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
            assert!(CONTROLS.iter().any(|c| c.id == CHOICE + i && c.text == apps.name()));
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
            assert!(x + w <= SIZE.0 && y + h <= SIZE.1, "{}", a.text);
            for b in &CONTROLS[i + 1..] {
                assert_ne!(a.id, b.id);
                let [bx, by, bw, bh] = b.place;
                let together = a.page.is_none() || b.page.is_none() || a.page == b.page;
                let apart = x + w <= bx || bx + bw <= x || y + h <= by || by + bh <= y;
                assert!(!together || apart, "{} / {}", a.text, b.text);
            }
        }
    }
}
