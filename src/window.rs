//! The window, the tray icon and what their buttons do.

use crate::autostart;
use crate::paint::{self, Canvas, Color};
use std::cell::{Cell, OnceCell};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED};
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use zeriondpi::controller::{Controller, Phase};
use zeriondpi::log;

const CLASS: PCWSTR = w!("ZerionDPI.Window");

const WM_STATUS: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
/// Sent by a second copy of the program.
const WM_SHOW: u32 = WM_APP + 3;
const WM_EXIT: u32 = WM_APP + 4;

const TOGGLE: usize = 101;
const AUTOSTART: usize = 102;
const LOG: usize = 103;
const MENU_SHOW: usize = 201;
const MENU_EXIT: usize = 202;

const BACKGROUND: Color = 0x15171c;
const CARD: Color = 0x20242c;
const CARD_PRESSED: Color = 0x2a2f39;
const TEXT: Color = 0xf2f4f8;
const MUTED: Color = 0x9aa3b2;
const GREEN: Color = 0x2db56f;
const AMBER: Color = 0xd9982b;
const RED: Color = 0xd4504c;
const GREY: Color = 0x4a5160;
const FOCUS: Color = 0x8ab4ff;

// Layout in 96 dpi pixels: left, top, width, height.
const SIZE: (i32, i32) = (340, 432);
const R_TOGGLE: [i32; 4] = [106, 28, 128, 128];
const R_TITLE: [i32; 4] = [20, 168, 300, 34];
const R_DETAIL: [i32; 4] = [28, 204, 284, 40];
const R_AUTOSTART: [i32; 4] = [20, 260, 300, 48];
const R_LOG: [i32; 4] = [20, 318, 300, 48];
const R_NOTE: [i32; 4] = [20, 378, 300, 40];

struct Ui {
    window: Cell<HWND>,
    toggle: Cell<HWND>,
    autostart: Cell<HWND>,
    log: Cell<HWND>,
    dpi: Cell<u32>,
    title_font: Cell<HFONT>,
    text_font: Cell<HFONT>,
    small_font: Cell<HFONT>,
    controller: OnceCell<Controller>,
    taskbar_created: u32,
    told_about_tray: Cell<bool>,
}

thread_local! {
    static UI: OnceCell<Ui> = const { OnceCell::new() };
}

pub fn run(argument: Option<&str>) {
    // SAFETY: plain Win32 calls on the main thread with valid constant strings.
    unsafe {
        CreateMutexW(null(), 0, w!(r"Local\ZerionDPI"));
        let already_running = GetLastError() == ERROR_ALREADY_EXISTS;
        if argument == Some("--quit") {
            return quit_other();
        }
        if already_running {
            let other = FindWindowW(CLASS, null());
            if argument != Some(autostart::ARGUMENT) && !other.is_null() {
                AllowSetForegroundWindow(ASFW_ANY);
                PostMessageW(other, WM_SHOW, 0, 0);
            }
            return;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if let Some(path) = log::default_path() {
        let _ = log::to_file(&path);
    }
    std::panic::set_hook(Box::new(|p| log::line(format_args!("Beklenmeyen hata: {p}"))));
    paint::init();

    // SAFETY: the window procedure matches the class, and every handle is used
    // on this thread only (PostMessageW is allowed from any thread).
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hIcon: icon(true, SM_CXICON),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(paint::colorref(BACKGROUND)),
            lpszClassName: CLASS,
            ..std::mem::zeroed()
        };
        RegisterClassW(&class);
        let dpi = GetDpiForSystem();
        UI.with(|cell| {
            let _ = cell.set(Ui {
                window: Cell::new(null_mut()),
                toggle: Cell::new(null_mut()),
                autostart: Cell::new(null_mut()),
                log: Cell::new(null_mut()),
                dpi: Cell::new(dpi),
                title_font: Cell::new(null_mut()),
                text_font: Cell::new(null_mut()),
                small_font: Cell::new(null_mut()),
                controller: OnceCell::new(),
                taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
                told_about_tray: Cell::new(false),
            });
        });
        let (width, height) = outer_size(dpi);
        let window = CreateWindowExW(
            0,
            CLASS,
            w!("ZerionDPI"),
            STYLE,
            (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            MessageBoxW(null_mut(), w!("Pencere açılamadı."), w!("ZerionDPI"), MB_ICONERROR);
            return;
        }
        let dark = 1;
        DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const dark).cast(), 4);

        with_ui(|ui| {
            let target = window as isize;
            let _ = ui.controller.set(Controller::new(move || {
                PostMessageW(target as HWND, WM_STATUS, 0, 0);
            }));
            ui.tray(NIM_ADD, None);
            if argument == Some(autostart::ARGUMENT) {
                // Discord is left alone until it is opened.
                ui.controller().turn_on(false);
            } else {
                ShowWindow(window, SW_SHOW);
                SetFocus(ui.toggle.get());
            }
        });

        let mut msg = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(window, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

const STYLE: u32 = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;

/// Asks the running copy to exit and waits for it; used by the installer.
fn quit_other() {
    // In case the last copy crashed before it could do this itself.
    let _ = zeriondpi::discord::disconnect_updates();
    let deadline = Instant::now() + Duration::from_secs(15);
    // SAFETY: only looks up a window by class and posts to it.
    unsafe {
        let mut window = FindWindowW(CLASS, null());
        if !window.is_null() {
            PostMessageW(window, WM_EXIT, 0, 0);
        }
        while !window.is_null() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
            window = FindWindowW(CLASS, null());
        }
    }
}

fn with_ui<R: Default>(f: impl FnOnce(&Ui) -> R) -> R {
    UI.with(|cell| cell.get().map(f).unwrap_or_default())
}

unsafe fn icon(on: bool, size: SYSTEM_METRICS_INDEX) -> HICON {
    let id = if on { 1 } else { 2 };
    let size = GetSystemMetrics(size);
    let icon = LoadImageW(GetModuleHandleW(null()), id as PCWSTR, IMAGE_ICON, size, size, LR_SHARED);
    if icon.is_null() {
        LoadIconW(null_mut(), IDI_APPLICATION)
    } else {
        icon
    }
}

fn outer_size(dpi: u32) -> (i32, i32) {
    let scale = |v: i32| v * dpi as i32 / 96;
    let mut r = RECT { left: 0, top: 0, right: scale(SIZE.0), bottom: scale(SIZE.1) };
    // SAFETY: `r` is valid for the call.
    unsafe { AdjustWindowRectExForDpi(&mut r, STYLE, 0, 0, dpi) };
    (r.right - r.left, r.bottom - r.top)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Copies into a fixed, null-terminated field, cutting what does not fit.
fn copy_wide(field: &mut [u16], text: &str) {
    let room = field.len() - 1;
    for (to, from) in field[..room].iter_mut().zip(text.encode_utf16()) {
        *to = from;
    }
}

unsafe extern "system" fn window_proc(window: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => with_ui(|ui| ui.create(window)),
        WM_COMMAND => with_ui(|ui| ui.command(wp & 0xffff)),
        WM_DRAWITEM => {
            with_ui(|ui| ui.draw_button(&*(lp as *const DRAWITEMSTRUCT)));
            return 1;
        }
        WM_PAINT => {
            let mut ps = std::mem::zeroed();
            let dc = BeginPaint(window, &mut ps);
            with_ui(|ui| ui.draw_window(dc));
            EndPaint(window, &ps);
        }
        WM_STATUS => with_ui(|ui| ui.status_changed()),
        WM_SHOW => with_ui(|ui| ui.show()),
        WM_EXIT => with_ui(|ui| ui.exit()),
        WM_TRAY => match lp as u32 {
            WM_LBUTTONUP => with_ui(|ui| ui.show()),
            WM_RBUTTONUP | WM_CONTEXTMENU => with_ui(|ui| ui.tray_menu()),
            _ => {}
        },
        WM_CLOSE => with_ui(|ui| ui.close()),
        WM_DPICHANGED => {
            let r = &*(lp as *const RECT);
            with_ui(|ui| ui.set_dpi((wp & 0xffff) as u32));
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(window, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, flags);
            InvalidateRect(window, null(), 1);
        }
        // Signing out or shutting down: put Discord's settings back.
        WM_ENDSESSION if wp != 0 => with_ui(|ui| ui.controller().quit()),
        WM_DESTROY => PostQuitMessage(0),
        _ => {
            // Explorer restarted and forgot our tray icon.
            if msg != 0 && with_ui(|ui| ui.taskbar_created == msg) {
                with_ui(|ui| ui.tray(NIM_ADD, None));
            }
            return DefWindowProcW(window, msg, wp, lp);
        }
    }
    0
}

// SAFETY (all methods): called on the window's own thread with handles that
// live as long as the window.
impl Ui {
    fn controller(&self) -> &Controller {
        self.controller.get().expect("set before any message that needs it")
    }

    fn phase(&self) -> Phase {
        self.controller.get().map_or(Phase::Off, |c| c.status().phase)
    }

    unsafe fn create(&self, window: HWND) {
        self.window.set(window);
        let button = |id: usize, text: PCWSTR| {
            CreateWindowExW(
                0,
                w!("BUTTON"),
                text,
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                0,
                0,
                window,
                id as HMENU,
                GetModuleHandleW(null()),
                null(),
            )
        };
        self.toggle.set(button(TOGGLE, w!("Aç")));
        self.autostart.set(button(AUTOSTART, w!("Bilgisayar açılınca başlat")));
        self.log.set(button(LOG, w!("İşlemleri göster")));
        self.set_dpi(GetDpiForWindow(window));
    }

    fn px(&self, v: i32) -> i32 {
        v * self.dpi.get() as i32 / 96
    }

    fn rect(&self, [x, y, w, h]: [i32; 4]) -> RECT {
        RECT { left: self.px(x), top: self.px(y), right: self.px(x + w), bottom: self.px(y + h) }
    }

    unsafe fn set_dpi(&self, dpi: u32) {
        self.dpi.set(dpi);
        for (font, size, weight) in [
            (&self.title_font, 24, FW_SEMIBOLD),
            (&self.text_font, 15, FW_NORMAL),
            (&self.small_font, 13, FW_NORMAL),
        ] {
            let new = CreateFontW(
                -self.px(size),
                0,
                0,
                0,
                weight as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                0,
                w!("Segoe UI"),
            );
            DeleteObject(font.replace(new));
        }
        for (button, place) in [(&self.toggle, R_TOGGLE), (&self.autostart, R_AUTOSTART), (&self.log, R_LOG)]
        {
            let r = self.rect(place);
            MoveWindow(button.get(), r.left, r.top, r.right - r.left, r.bottom - r.top, 1);
        }
    }

    unsafe fn command(&self, id: usize) {
        match id {
            TOGGLE if self.phase() == Phase::Off => self.controller().turn_on(true),
            TOGGLE => self.controller().turn_off(),
            AUTOSTART => {
                if let Err(e) = autostart::set_enabled(!autostart::is_enabled()) {
                    self.error(&format!("Başlangıç ayarı değiştirilemedi: {e}"));
                }
                InvalidateRect(self.autostart.get(), null(), 0);
            }
            LOG => self.show_log(),
            _ => {}
        }
    }

    unsafe fn error(&self, text: &str) {
        MessageBoxW(self.window.get(), wide(text).as_ptr(), w!("ZerionDPI"), MB_ICONWARNING);
    }

    /// Opens a console window that follows the log.
    unsafe fn show_log(&self) {
        const CREATE_NEW_CONSOLE: u32 = 0x10;
        let opened = std::env::current_exe().and_then(|exe| {
            let cli = exe.with_file_name("ZerionDPI-cli.exe");
            Command::new(cli).arg("log").creation_flags(CREATE_NEW_CONSOLE).spawn()
        });
        if let Err(e) = opened {
            self.error(&format!("İşlem penceresi açılamadı: {e}"));
        }
    }

    unsafe fn status_changed(&self) {
        let name = if self.phase() == Phase::Off { w!("Aç") } else { w!("Kapat") };
        SetWindowTextW(self.toggle.get(), name); // read by screen readers
        InvalidateRect(self.toggle.get(), null(), 0);
        let mut text = self.rect(R_TITLE);
        text.bottom = self.rect(R_DETAIL).bottom;
        InvalidateRect(self.window.get(), &text, 1);
        self.tray(NIM_MODIFY, None);
    }

    unsafe fn show(&self) {
        ShowWindow(self.window.get(), SW_SHOWNORMAL);
        SetForegroundWindow(self.window.get());
    }

    unsafe fn close(&self) {
        if self.phase() == Phase::Off {
            return self.exit();
        }
        ShowWindow(self.window.get(), SW_HIDE);
        if !self.told_about_tray.replace(true) {
            self.tray(NIM_MODIFY, Some("Arka planda açık. Kapatmak için bu simgeye sağ tıkla."));
        }
    }

    unsafe fn exit(&self) {
        ShowWindow(self.window.get(), SW_HIDE);
        self.controller().quit();
        self.tray(NIM_DELETE, None);
        DestroyWindow(self.window.get());
    }

    unsafe fn tray(&self, action: u32, balloon: Option<&str>) {
        let on = self.phase() == Phase::On;
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.window.get();
        data.uID = 1;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = icon(on, SM_CXSMICON);
        copy_wide(&mut data.szTip, if on { "ZerionDPI açık" } else { "ZerionDPI kapalı" });
        if let Some(text) = balloon {
            data.uFlags |= NIF_INFO;
            copy_wide(&mut data.szInfoTitle, "ZerionDPI");
            copy_wide(&mut data.szInfo, text);
        }
        Shell_NotifyIconW(action, &data);
    }

    unsafe fn tray_menu(&self) {
        let menu = CreatePopupMenu();
        let toggle = if self.phase() == Phase::Off { w!("Aç") } else { w!("Kapat") };
        AppendMenuW(menu, MF_STRING, TOGGLE, toggle);
        AppendMenuW(menu, MF_STRING, MENU_SHOW, w!("Pencereyi göster"));
        AppendMenuW(menu, MF_STRING, LOG, w!("İşlemleri göster"));
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("Çıkış"));
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        // Without this the menu stays open when the user clicks elsewhere.
        SetForegroundWindow(self.window.get());
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, at.x, at.y, 0, self.window.get(), null());
        DestroyMenu(menu);
        match chosen as usize {
            MENU_SHOW => self.show(),
            MENU_EXIT => self.exit(),
            id => self.command(id),
        }
    }

    unsafe fn draw_window(&self, dc: HDC) {
        let Some(controller) = self.controller.get() else { return };
        let status = controller.status();
        let title = match status.phase {
            Phase::Off => "Kapalı",
            Phase::Starting => "Açılıyor",
            Phase::On => "Açık",
            Phase::Failed => "Bağlanamadı",
        };
        let c = Canvas::new(dc);
        let one_line = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
        c.text(title, &self.rect(R_TITLE), self.title_font.get(), TEXT, one_line);
        let wrapped = DT_CENTER | DT_WORDBREAK | DT_NOPREFIX;
        c.text(&status.detail, &self.rect(R_DETAIL), self.text_font.get(), MUTED, wrapped);
        let note = "Yalnızca Discord'u etkiler.\nKapatınca Discord da kapanır.";
        c.text(note, &self.rect(R_NOTE), self.small_font.get(), MUTED, wrapped);
    }

    unsafe fn draw_button(&self, item: &DRAWITEMSTRUCT) {
        let (dc, r) = (item.hDC, item.rcItem);
        let background = CreateSolidBrush(paint::colorref(BACKGROUND));
        FillRect(dc, &r, background);
        DeleteObject(background);

        let c = Canvas::new(dc);
        let s = |v: f32| v * self.dpi.get() as f32 / 96.0;
        let pressed = item.itemState & ODS_SELECTED != 0;
        let focused = item.itemState & ODS_FOCUS != 0 && item.itemState & ODS_NOFOCUSRECT == 0;
        let middle = (r.bottom as f32 / 2.0, r.right as f32 / 2.0);

        if item.CtlID as usize == TOGGLE {
            let color = match self.phase() {
                Phase::Off => GREY,
                Phase::Starting => AMBER,
                Phase::On => GREEN,
                Phase::Failed => RED,
            };
            let (y, x) = middle;
            if focused {
                c.arc((x, y), s(61.0), (0.0, 360.0), s(2.0), FOCUS);
            }
            c.circle(x, y, s(if pressed { 53.0 } else { 56.0 }), color);
            c.arc((x, y), s(22.0), (-50.0, 280.0), s(6.0), TEXT);
            c.line((x, y - s(29.0)), (x, y - s(3.0)), s(6.0), TEXT);
            return;
        }

        c.fill_rounded(&r, s(10.0), if pressed { CARD_PRESSED } else { CARD });
        if focused {
            c.outline_rounded(&r, s(10.0), s(2.0), FOCUS);
        }
        let mut label = r;
        label.left += self.px(16);
        let format = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
        let right = r.right as f32 - s(16.0);
        let y = middle.0;
        if item.CtlID as usize == AUTOSTART {
            c.text("Bilgisayar açılınca başlat", &label, self.text_font.get(), TEXT, format);
            let on = autostart::is_enabled();
            let track = RECT {
                left: (right - s(40.0)) as i32,
                top: (y - s(11.0)) as i32,
                right: right as i32,
                bottom: (y + s(11.0)) as i32,
            };
            c.fill_rounded(&track, s(10.5), if on { GREEN } else { GREY });
            let knob = if on { right - s(11.5) } else { right - s(29.0) };
            c.circle(knob, y - 0.5, s(8.0), TEXT);
        } else {
            c.text("İşlemleri göster", &label, self.text_font.get(), TEXT, format);
            let (x, d) = (right - s(6.0), s(5.0));
            c.line((x - d, y - d), (x, y), s(2.0), MUTED);
            c.line((x, y), (x - d, y + d), s(2.0), MUTED);
        }
    }
}
