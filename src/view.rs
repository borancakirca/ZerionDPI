//! What the panel looks like: where its controls are and how pages are drawn.

use crate::paint::{Canvas, Color};
use std::time::Duration;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;
use zeriondpi::controller::{Phase, Status};
use zeriondpi::probe::{self, Report};
use zeriondpi::roblox::State;

pub const BACKGROUND: Color = 0x15171c;
const HEADER: Color = 0x0f1115;
pub const CARD: Color = 0x20242c;
const PRESSED: Color = 0x2f3541;
const BUTTON: Color = 0x2a2f39;
const BORDER: Color = 0x343b48;
pub const TEXT: Color = 0xf2f4f8;
const MUTED: Color = 0x9aa3b2;
const GREEN: Color = 0x2db56f;
/// Dark enough for white text on it.
const GREEN_BUTTON: Color = 0x1b7f4b;
const GREEN_PRESSED: Color = 0x166a3e;
const AMBER: Color = 0xd9982b;
const RED: Color = 0xd4504c;
const GREY: Color = 0x4a5160;
const FOCUS: Color = 0x8ab4ff;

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
}

// Ids of the controls; `TAB + n` shows page n.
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tab,
    Primary,
    Secondary,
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

pub const SIZE: (i32, i32) = (760, 520);
pub const LOG_TEXT: Place = [44, 162, 676, 268];
const LOG_CARD: Place = [32, 152, 696, 288];

/// In the order of the Tab key.
pub const CONTROLS: [Control; 18] = {
    use Kind::*;
    use Page as P;
    [
        control(TAB, None, Tab, [172, 0, 76, 56], "Durum"),
        control(TAB + 1, None, Tab, [252, 0, 126, 56], "Bağlantı testi"),
        control(TAB + 2, None, Tab, [382, 0, 82, 56], "Günlük"),
        control(TAB + 3, None, Tab, [468, 0, 82, 56], "Ayarlar"),
        control(TAB + 4, None, Tab, [554, 0, 82, 56], "Yardım"),
        control(NEWER, None, Secondary, [644, 11, 96, 34], "Yeni sürüm"),
        control(TOGGLE, Some(P::Status), Primary, [608, 80, 120, 42], "Aç"),
        control(RECONNECT, Some(P::Status), Secondary, [460, 80, 136, 42], "Yeniden bağlan"),
        control(ROBLOX, Some(P::Status), Secondary, [524, 290, 188, 34], "Roblox'u aç"),
        control(TEST, Some(P::Test), Primary, [596, 80, 132, 42], "Testi başlat"),
        control(COPY_TEST, Some(P::Test), Secondary, [32, 454, 140, 40], "Raporu kopyala"),
        control(COPY_LOG, Some(P::Log), Secondary, [32, 454, 150, 40], "Günlüğü kopyala"),
        control(LOG_FOLDER, Some(P::Log), Secondary, [194, 454, 120, 40], "Klasörü aç"),
        control(AUTOSTART, Some(P::Settings), Switch, [32, 152, 696, 56], "Bilgisayar açılınca başlat"),
        control(README, Some(P::Help), Link, [32, 152, 696, 56], "BENİ OKU: kullanım ve sorun giderme"),
        control(REPORT_PROBLEM, Some(P::Help), Link, [32, 218, 696, 56], "Sorun bildir (GitHub)"),
        control(RELEASES, Some(P::Help), Link, [32, 284, 696, 56], "Yeni sürüm var mı bak (GitHub)"),
        control(LICENSES, Some(P::Help), Link, [32, 350, 696, 56], "Lisanslar"),
    ]
};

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
        // One pixel wider than the window, so that no edge shows.
        c.fill_rect(&scaled(self.dpi, [0, 0, SIZE.0 + 1, 56]), HEADER);
        self.mark(c, 44.0, 28.0, 13.0, self.phase_color());
        self.text(c, "ZerionDPI", [66, 0, 104, 56], self.fonts.bold, TEXT, ONE_LINE);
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
                self.text(c, note, [32, 424, 696, 24], self.fonts.small, MUTED, ONE_LINE);
            }
        }
    }

    fn heading(&self, c: &Canvas, title: &str, detail: &str) {
        self.text(c, title, [32, 74, 416, 38], self.fonts.title, TEXT, ONE_LINE);
        self.text(c, detail, [32, 112, 540, 24], self.fonts.text, MUTED, ONE_LINE);
    }

    fn draw_status(&self, c: &Canvas) {
        let status = self.status;
        let title = match status.phase {
            Phase::Off => "Kapalı",
            Phase::Starting => "Açılıyor",
            Phase::On => "Çalışıyor",
            Phase::Failed => "Bağlanamadı",
        };
        self.text(c, title, [32, 74, 416, 38], self.fonts.title, TEXT, ONE_LINE);
        self.text(c, &status.detail, [32, 112, 416, 44], self.fonts.text, MUTED, WRAPPED);

        // The computer, with one way through ZerionDPI and one past it.
        let through =
            if status.connected || status.roblox == State::Connected { GREEN } else { self.phase_color() };
        let roblox = status.roblox == State::Connected;
        let branch = |on| if on { GREEN } else { GREY };
        c.curve(self.at(148.0, 280.0), self.at(300.0, 240.0), self.s(4.0), through);
        c.curve(self.at(388.0, 240.0), self.at(500.0, 193.0), self.s(4.0), branch(status.connected));
        c.curve(self.at(388.0, 240.0), self.at(500.0, 286.0), self.s(4.0), branch(roblox));
        c.curve(self.at(148.0, 288.0), self.at(300.0, 372.0), self.s(4.0), GREY);
        c.line(self.at(300.0, 372.0), self.at(500.0, 372.0), self.s(4.0), GREY);
        let line = |x1, y1, x2, y2| c.line(self.at(x1, y1), self.at(x2, y2), self.s(3.0), TEXT);
        line(74.0, 262.0, 74.0, 290.0);
        line(74.0, 262.0, 118.0, 262.0);
        line(118.0, 262.0, 118.0, 290.0);
        line(64.0, 296.0, 128.0, 296.0);
        let centered = ONE_LINE | DT_CENTER;
        self.text(c, "Bilgisayarın", [36, 306, 120, 24], self.fonts.bold, TEXT, centered);
        c.circle(self.s(346.0), self.s(240.0), self.s(46.0), BACKGROUND);
        self.mark(c, 346.0, 240.0, 40.0, self.phase_color());

        let discord = match (status.phase, status.connected) {
            (_, true) => "Bağlı. Mesajlar, resimler",
            (Phase::On, _) => "Açılması bekleniyor",
            (Phase::Starting, _) => "Hazırlanıyor",
            _ => "Bağlı değil",
        };
        let games = "Doğrudan gider, dokunulmaz";
        let progress;
        let roblox_text = match status.roblox {
            State::NotInstalled => "Kurulu değil",
            State::Closed => "Kapalı",
            State::Downloading(percent) => {
                progress = format!("İndiriliyor: %{percent}");
                &progress
            }
            State::Installing => "Kuruluyor, bitince açılır",
            State::Opening => "Açılıyor",
            State::Connected => "Bağlı",
            State::Outside => "ZerionDPI dışında açık",
            State::Failed => "Olmadı. Günlük'e bak",
        };
        let border = |on| if on { GREEN } else { BORDER };
        for (y, h, border, name, detail) in [
            (162, 62, border(status.connected), "Discord", discord),
            (236, 98, border(roblox), "Roblox", roblox_text),
            (346, 56, BORDER, "Diğer oyun ve programlar", games),
        ] {
            self.card(c, [508, y, 220, h], border);
            self.text(c, name, [526, y + 7, 190, 24], self.fonts.bold, TEXT, ONE_LINE);
            self.text(c, detail, [526, y + 30, 190, 20], self.fonts.small, MUTED, ONE_LINE);
        }

        if roblox {
            let note = "Oyun doğrudan bağlanır";
            self.text(c, note, [526, 296, 196, 20], self.fonts.small, MUTED, ONE_LINE);
        }

        c.line(self.at(32.0, 410.0), self.at(728.0, 410.0), self.s(1.0), BORDER);
        let running = status.running;
        let facts = [
            ("Yöntem", running.map_or("-".into(), |(method, _)| method.to_string())),
            ("Adresler", if running.is_some() { "Şifreli DNS" } else { "-" }.into()),
            ("Açık kalma süresi", running.map_or("-".into(), |(_, since)| uptime(since.elapsed()))),
            ("Başlangıç", if self.autostart { "Otomatik" } else { "Elle" }.into()),
        ];
        for (x, (name, value)) in [32, 210, 388, 566].into_iter().zip(&facts) {
            self.text(c, name, [x, 422, 170, 20], self.fonts.small, MUTED, ONE_LINE);
            self.text(c, value, [x, 442, 170, 24], self.fonts.bold, TEXT, ONE_LINE);
        }
        self.text(c, "Son işlem", [32, 480, 70, 22], self.fonts.small, MUTED, ONE_LINE);
        let last = if self.last_event.is_empty() { "Henüz işlem yok" } else { self.last_event };
        self.text(c, last, [104, 480, 624, 22], self.fonts.small, TEXT, ONE_LINE);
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
        self.card(c, [32, 152, 342, 288], BORDER);
        self.card(c, [386, 152, 342, 288], BORDER);
        self.text(c, "Yöntemler", [52, 164, 300, 28], self.fonts.bold, TEXT, ONE_LINE);
        self.text(c, "Discord ve Roblox sunucuları", [406, 164, 300, 28], self.fonts.bold, TEXT, ONE_LINE);
        let Test::Done(reports) = self.test else {
            for x in [52, 406] {
                self.text(c, "Henüz sonuç yok", [x, 198, 300, 28], self.fonts.text, MUTED, ONE_LINE);
            }
            return;
        };
        let row = |x: i32, i: usize, ok: bool, name: &str, result: &str| {
            let y = 200 + 32 * i as i32;
            self.check(c, x as f32, y as f32 + 14.0, ok);
            self.text(c, name, [x + 24, y, 180, 28], self.fonts.text, TEXT, ONE_LINE);
            let right = ONE_LINE | DT_RIGHT;
            self.text(c, result, [x + 190, y, 112, 28], self.fonts.text, MUTED, right);
        };
        let total = reports[0].hosts.len();
        for (i, r) in reports.iter().enumerate() {
            let name = if i == 0 { "ZerionDPI olmadan" } else { r.strategy.name() };
            let result = match r.passed() {
                0 => "çalışmıyor".into(),
                n if n == total => "çalışıyor".into(),
                n => format!("{n}/{total} açık"),
            };
            row(52, i, r.passed() == total, name, &result);
        }
        let Some(best) = probe::best(&reports[1..]).or(reports.get(1)) else { return };
        for (i, (host, result)) in best.hosts.iter().zip(&best.results).enumerate() {
            let text = result.as_ref().map_or("ulaşılamadı".into(), |t| format!("{} ms", t.as_millis()));
            row(406, i, result.is_ok(), host, &text);
        }
    }

    fn draw_settings(&self, c: &Canvas) {
        self.heading(c, "Ayarlar", "Yönetici izni gerekmez.");
        self.card(c, [32, 224, 696, 216], BORDER);
        let title = "Bilgisayarında neyi değiştirir?";
        self.text(c, title, [52, 238, 656, 28], self.fonts.bold, TEXT, ONE_LINE);
        let text =
            "Discord'un ayar dosyasına güncellemeler için tek satır ekler. ZerionDPI kapanınca siler.\n\n\
             Açtığı Roblox'a, yalnızca o çalışırken geçerli bir proxy bilgisi verir. Oyuna dokunmaz.\n\n\
             Yukarıdaki seçenek açıksa sana ait bir başlangıç kaydı ekler. Seçeneği kapatınca siler.\n\n\
             Sürücü, DNS, sistem proxy'si ve sertifikalar aynı kalır.";
        self.text(c, text, [52, 272, 656, 160], self.fonts.text, MUTED, WRAPPED);
    }

    /// `r` is the whole button, starting at 0, 0.
    pub fn draw_button(&self, c: &Canvas, control: &Control, text: &str, r: &RECT, state: ButtonState) {
        let (w, h) = (r.right as f32, r.bottom as f32);
        let middle = h / 2.0;
        // While on, the switch steps back behind the state it shows.
        let on = control.id == TOGGLE && self.status.phase != Phase::Off;
        let kind = if on { Kind::Secondary } else { control.kind };

        if kind == Kind::Tab {
            c.fill_rect(r, HEADER);
            let selected = control.id == TAB + self.page as usize;
            let color = if selected || state.pressed { TEXT } else { MUTED };
            c.text(text, r, self.fonts.text, color, ONE_LINE | DT_CENTER);
            if selected {
                let (y, inset) = (h - self.s(2.5), self.s(14.0));
                c.line((inset, y), (w - inset, y), self.s(3.0), GREEN);
            }
            if state.focused {
                let inner = RECT { left: 2, top: 8, right: r.right - 2, bottom: r.bottom - 8 };
                c.outline_rounded(&inner, self.s(6.0), self.s(2.0), FOCUS);
            }
            return;
        }

        c.fill_rect(
            r,
            match control.id {
                NEWER => HEADER,
                ROBLOX => CARD,
                _ => BACKGROUND,
            },
        );
        let fill = match (kind, state.pressed) {
            (Kind::Primary, false) => GREEN_BUTTON,
            (Kind::Primary, true) => GREEN_PRESSED,
            (_, true) => PRESSED,
            (Kind::Secondary, false) => BUTTON,
            _ => CARD,
        };
        c.fill_rounded(r, self.s(10.0), fill);
        if state.focused {
            let edge = self.s(1.0) as i32;
            let inner = RECT { left: edge, top: edge, right: r.right - edge, bottom: r.bottom - edge };
            c.outline_rounded(&inner, self.s(9.0), self.s(2.0), FOCUS);
        }
        if matches!(kind, Kind::Primary | Kind::Secondary) {
            return c.text(text, r, self.fonts.bold, TEXT, ONE_LINE | DT_CENTER);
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
