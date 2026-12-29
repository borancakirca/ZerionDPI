//! The window, the tray icon and what their buttons do.

use crate::autostart;
use crate::paint::{self, Canvas};
use crate::view::{self, ButtonState, Fonts, Page, Test, View, CONTROLS, SIZE};
use std::cell::{Cell, OnceCell, RefCell};
use std::fs::File;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::{
    SetWindowTheme, DRAWITEMSTRUCT, EM_GETSEL, EM_REPLACESEL, EM_SCROLLCARET, EM_SETLIMITTEXT, EM_SETSEL,
    ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED,
};
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus, VK_SHIFT, VK_TAB};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use zeriondpi::apps::Apps;
use zeriondpi::controller::{Controller, Phase, Status, Update};
use zeriondpi::dns::Resolver;
use zeriondpi::lang::{self, tr};
use zeriondpi::latency::{Monitor, Samples, Target, Watch};
use zeriondpi::roblox::State;
use zeriondpi::settings::Settings;
use zeriondpi::tls::Strategy;
use zeriondpi::{log, probe, say, text};

const CLASS: PCWSTR = w!("ZerionDPI.Window");

const WM_STATUS: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
/// Sent by a second copy of the program.
const WM_SHOW: u32 = WM_APP + 3;
const WM_EXIT: u32 = WM_APP + 4;
const WM_TESTED: u32 = WM_APP + 5;
const WM_MEASURED: u32 = WM_APP + 6;

/// Given by the installer after an update while Discord was open.
const RESUME: &str = "--resume";

const LOG_VIEW: usize = 103;
const MENU_SHOW: usize = 201;
const MENU_EXIT: usize = 202;
const MENU_LOG: usize = 203;
const TIMER: usize = 1;
const HOVER_TIMER: usize = 2;

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

struct Ui {
    window: Cell<HWND>,
    page: Cell<Page>,
    dpi: Cell<u32>,
    fonts: RefCell<Fonts>,
    log_brush: Cell<HBRUSH>,
    settings: Cell<Settings>,
    monitor: OnceCell<Monitor>,
    samples: RefCell<[Samples; 4]>,
    /// What was last told about, to notice changes.
    told: RefCell<Option<Status>>,
    /// How much of the log file is shown, and its last line.
    log_read: Cell<u64>,
    last_event: RefCell<String>,
    shown_uptime: RefCell<String>,
    test: Arc<Mutex<Test>>,
    controller: OnceCell<Controller>,
    taskbar_created: u32,
    told_about_tray: Cell<bool>,
    /// The button under the mouse.
    hovered: Cell<HWND>,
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
    let settings = Settings::load();
    lang::set_english(settings.english);
    if let Some(path) = log::default_path() {
        let _ = log::to_file(&path);
    }
    std::panic::set_hook(Box::new(|p| say!("Beklenmeyen hata: {p}", "Unexpected error: {p}")));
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
            hbrBackground: CreateSolidBrush(paint::colorref(view::theme(settings.light).background)),
            lpszClassName: CLASS,
            ..std::mem::zeroed()
        };
        RegisterClassW(&class);
        let dpi = GetDpiForSystem();
        UI.with(|cell| {
            let _ = cell.set(Ui {
                window: Cell::new(null_mut()),
                page: Cell::new(Page::Status),
                dpi: Cell::new(dpi),
                fonts: RefCell::default(),
                log_brush: Cell::new(null_mut()),
                settings: Cell::new(settings),
                monitor: OnceCell::new(),
                samples: RefCell::default(),
                told: RefCell::default(),
                log_read: Cell::new(0),
                last_event: RefCell::default(),
                shown_uptime: RefCell::default(),
                test: Arc::default(),
                controller: OnceCell::new(),
                taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
                told_about_tray: Cell::new(false),
                hovered: Cell::new(null_mut()),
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
            let text = wide(tr("Pencere açılamadı.", "The window could not be opened."));
            MessageBoxW(null_mut(), text.as_ptr(), w!("ZerionDPI"), MB_ICONERROR);
            return;
        }
        with_ui(|ui| {
            let target = window as isize;
            let _ = ui.controller.set(Controller::new(move || {
                PostMessageW(target as HWND, WM_STATUS, 0, 0);
            }));
            let _ = ui.monitor.set(Monitor::new(move || {
                PostMessageW(target as HWND, WM_MEASURED, 0, 0);
            }));
            ui.tray(NIM_ADD, None);
            ui.status_changed();
            if argument == Some(autostart::ARGUMENT) {
                // Discord is left alone until it is opened.
                ui.controller().turn_on(false);
            } else {
                ShowWindow(window, SW_SHOW);
                SetFocus(ui.control(view::TOGGLE));
                if argument == Some(RESUME) {
                    ui.controller().turn_on(true);
                }
            }
        });

        let mut msg = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            // A text box keeps the Tab key to itself; nobody could leave it.
            if msg.message == WM_KEYDOWN
                && msg.wParam == VK_TAB as usize
                && GetDlgCtrlID(msg.hwnd) as usize == LOG_VIEW
            {
                let back = GetKeyState(VK_SHIFT as i32) < 0;
                SetFocus(GetNextDlgTabItem(window, msg.hwnd, back as i32));
                continue;
            }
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
        // Everything is painted, in one go, by WM_PAINT.
        WM_ERASEBKGND => return 1,
        WM_CTLCOLORSTATIC => {
            return with_ui(|ui| {
                SetTextColor(wp as HDC, paint::colorref(ui.theme().text));
                SetBkColor(wp as HDC, paint::colorref(ui.theme().card));
                ui.log_brush.get() as LRESULT
            });
        }
        WM_SHOWWINDOW => with_ui(|ui| ui.shown(wp != 0)),
        WM_TIMER if wp == HOVER_TIMER => with_ui(|ui| ui.look_for_mouse()),
        WM_TIMER => with_ui(|ui| ui.refresh()),
        // Also sent for the buttons, whenever the mouse moves over them.
        WM_SETCURSOR => {
            with_ui(|ui| ui.hover(wp as HWND));
            return DefWindowProcW(window, msg, wp, lp);
        }
        WM_TESTED => with_ui(|ui| ui.test_changed()),
        WM_MEASURED => with_ui(|ui| ui.measured()),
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

    fn control(&self, id: usize) -> HWND {
        // SAFETY: only looks up a child window.
        unsafe { GetDlgItem(self.window.get(), id as i32) }
    }

    fn test(&self) -> MutexGuard<'_, Test> {
        self.test.lock().unwrap_or_else(|e| e.into_inner())
    }

    unsafe fn create(&self, window: HWND) {
        self.window.set(window);
        let child = |class: PCWSTR, text: &str, style: u32, id: usize| {
            CreateWindowExW(
                0,
                class,
                wide(text).as_ptr(),
                WS_CHILD | WS_TABSTOP | style,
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
        for c in &CONTROLS {
            child(w!("BUTTON"), c.text(), BS_OWNERDRAW as u32, c.id);
        }
        let style = WS_VSCROLL | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32;
        let log = child(w!("EDIT"), "", style, LOG_VIEW);
        SendMessageW(log, EM_SETLIMITTEXT, 0, 0); // no limit
        self.set_theme();
        self.set_dpi(GetDpiForWindow(window));
        self.arrange();
    }

    fn theme(&self) -> &'static view::Theme {
        view::theme(self.settings.get().light)
    }

    unsafe fn set_theme(&self) {
        let window = self.window.get();
        let light = self.settings.get().light;
        let dark = !light as i32;
        DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const dark).cast(), 4);
        // Windows 10 does not know this one and keeps its own color.
        let caption = paint::colorref(self.theme().background);
        DwmSetWindowAttribute(window, DWMWA_CAPTION_COLOR as u32, (&raw const caption).cast(), 4);
        let bars = if light { w!("Explorer") } else { w!("DarkMode_Explorer") };
        SetWindowTheme(self.control(LOG_VIEW), bars, null());
        let brush = CreateSolidBrush(paint::colorref(self.theme().card));
        let old = self.log_brush.replace(brush);
        if !old.is_null() {
            DeleteObject(old);
        }
    }

    /// Changes one of the settings and shows it everywhere.
    unsafe fn change(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.settings.get();
        change(&mut settings);
        self.settings.set(settings);
        if let Err(e) = settings.save() {
            self.error(&text!("Ayar kaydedilemedi: {e}", "The setting could not be saved: {e}"));
        }
        lang::set_english(settings.english);
        self.set_theme();
        for c in &CONTROLS {
            self.set_text(c.id, c.text());
        }
        self.shown_uptime.take();
        self.controller().refresh();
        self.test_changed();
        self.status_changed();
    }

    unsafe fn set_text(&self, id: usize, text: &str) {
        SetWindowTextW(self.control(id), wide(text).as_ptr());
    }

    unsafe fn set_dpi(&self, dpi: u32) {
        self.dpi.set(dpi);
        let font = |size: i32, weight: u32, name: PCWSTR| {
            CreateFontW(
                -size * dpi as i32 / 96,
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
                name,
            )
        };
        let old = self.fonts.replace(Fonts {
            title: font(26, FW_SEMIBOLD, w!("Segoe UI")),
            bold: font(15, FW_SEMIBOLD, w!("Segoe UI")),
            text: font(15, FW_NORMAL, w!("Segoe UI")),
            small: font(13, FW_NORMAL, w!("Segoe UI")),
            icons: font(17, FW_NORMAL, w!("Segoe MDL2 Assets")),
        });
        SendMessageW(self.control(LOG_VIEW), WM_SETFONT, self.fonts.borrow().small as WPARAM, 0);
        for font in [old.title, old.bold, old.text, old.small, old.icons] {
            DeleteObject(font);
        }
        let places = CONTROLS.iter().map(|c| (c.id, c.place)).chain([(LOG_VIEW, view::LOG_TEXT)]);
        for (id, place) in places {
            let r = view::scaled(dpi, place);
            MoveWindow(self.control(id), r.left, r.top, r.right - r.left, r.bottom - r.top, 1);
        }
    }

    /// Shows the controls that belong to what is on the screen.
    unsafe fn arrange(&self) {
        let page = self.page.get();
        for c in &CONTROLS {
            let visible = c.page.is_none_or(|p| p == page)
                && match c.id {
                    view::RECONNECT => self.phase() != Phase::Off,
                    view::NEWER => self.controller.get().is_some_and(|c| c.status().newer.is_some()),
                    view::ROBLOX => self.roblox_button().is_some(),
                    view::COPY_TEST => matches!(*self.test(), Test::Done(_)),
                    _ => true,
                };
            ShowWindow(self.control(c.id), if visible { SW_SHOW } else { SW_HIDE });
        }
        let log = self.control(LOG_VIEW);
        ShowWindow(log, if page == Page::Log { SW_SHOW } else { SW_HIDE });
        RedrawWindow(self.window.get(), null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
        self.measure();
    }

    /// Measures only what is on the screen.
    unsafe fn measure(&self) {
        let (Some(monitor), Some(controller)) = (self.monitor.get(), self.controller.get()) else { return };
        let status = controller.status();
        let what = match self.page.get() {
            _ if IsWindowVisible(self.window.get()) == 0 || IsIconic(self.window.get()) != 0 => {
                Watch::Nothing
            }
            Page::Latency => Watch::All,
            Page::Status if status.phase != Phase::On => Watch::Nothing,
            Page::Status if status.apps.discord() => Watch::One(Target::Discord),
            Page::Status => Watch::One(Target::Roblox),
            _ => Watch::Nothing,
        };
        monitor.watch(what);
    }

    unsafe fn measured(&self) {
        if let Some(monitor) = self.monitor.get() {
            self.samples.replace(monitor.samples());
        }
        if matches!(self.page.get(), Page::Status | Page::Latency) {
            InvalidateRect(self.window.get(), null(), 0);
        }
    }

    unsafe fn open_page(&self, page: Page) {
        self.page.set(page);
        self.arrange();
        SendMessageW(self.control(LOG_VIEW), EM_SCROLLCARET, 0, 0);
    }

    unsafe fn command(&self, id: usize) {
        match id {
            view::TOGGLE if self.phase() == Phase::Off => self.controller().turn_on(true),
            view::TOGGLE => self.controller().turn_off(),
            view::RECONNECT => {
                self.controller().turn_off();
                self.controller().turn_on(true);
            }
            view::ROBLOX => self.controller().open_roblox(),
            view::AUTOSTART => {
                if let Err(e) = autostart::set_enabled(!autostart::is_enabled()) {
                    self.error(&text!(
                        "Başlangıç ayarı değiştirilemedi: {e}",
                        "The start-up setting could not be changed: {e}"
                    ));
                }
                InvalidateRect(self.control(view::AUTOSTART), null(), 0);
            }
            view::NOTIFY => self.change(|s| s.notify = !s.notify),
            view::LIGHT_THEME => self.change(|s| s.light = !s.light),
            view::ENGLISH => self.change(|s| s.english = !s.english),
            view::NEWER => self.update(),
            view::TEST => self.start_test(),
            view::COPY_TEST => {
                let report = match &*self.test() {
                    Test::Done(reports) => probe::describe(reports),
                    _ => return,
                };
                let title = tr(
                    concat!("ZerionDPI ", env!("CARGO_PKG_VERSION"), " bağlantı testi"),
                    concat!("ZerionDPI ", env!("CARGO_PKG_VERSION"), " connection test"),
                );
                self.copy(&format!("{title}\n\n{report}\n").replace('\n', "\r\n"));
            }
            view::COPY_LOG => {
                let log = self.control(LOG_VIEW);
                SendMessageW(log, EM_SETSEL, 0, -1);
                SendMessageW(log, WM_COPY, 0, 0);
                let end = GetWindowTextLengthW(log);
                SendMessageW(log, EM_SETSEL, end as WPARAM, end as LPARAM);
            }
            view::LOG_FOLDER => {
                if let Some(folder) = log::default_path().and_then(|p| p.parent().map(PathBuf::from)) {
                    self.open(&folder.display().to_string());
                }
            }
            view::README => self.open_document("BENI OKU.txt"),
            view::LICENSES => self.open_document("UCUNCU TARAF LISANSLARI.txt"),
            view::REPORT_PROBLEM => self.open(&format!("{REPOSITORY}/issues/new")),
            view::RELEASES => self.open(&format!("{REPOSITORY}/releases")),
            _ => {
                if let Some(apps) = id.checked_sub(view::CHOICE).and_then(|i| Apps::ALL.get(i)) {
                    self.controller().choose(*apps);
                } else if let Some(page) = id.checked_sub(view::TAB).and_then(|i| Page::ALL.get(i)) {
                    self.open_page(*page);
                }
            }
        }
    }

    unsafe fn error(&self, text: &str) {
        MessageBoxW(self.window.get(), wide(text).as_ptr(), w!("ZerionDPI"), MB_ICONWARNING);
    }

    /// Opens a file, folder or address with the program Windows has for it.
    unsafe fn open(&self, what: &str) {
        let file = wide(what);
        let result =
            ShellExecuteW(self.window.get(), w!("open"), file.as_ptr(), null(), null(), SW_SHOWNORMAL);
        if result as isize <= 32 {
            self.error(&text!("Açılamadı: {what}", "Could not open: {what}"));
        }
    }

    /// The documents are installed next to the program.
    unsafe fn open_document(&self, name: &str) {
        if let Ok(exe) = std::env::current_exe() {
            self.open(&exe.with_file_name(name).display().to_string());
        }
    }

    unsafe fn copy(&self, text: &str) {
        const CF_UNICODETEXT: u32 = 13;
        let text = wide(text);
        if OpenClipboard(self.window.get()) == 0 {
            return self.error(tr(
                "Panoyu başka bir program kullanıyor, yeniden dene.",
                "Another program is using the clipboard, try again.",
            ));
        }
        EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        let to = if memory.is_null() { null_mut() } else { GlobalLock(memory) };
        if !to.is_null() {
            std::ptr::copy_nonoverlapping(text.as_ptr(), to.cast(), text.len());
            GlobalUnlock(memory);
            SetClipboardData(CF_UNICODETEXT, memory); // owns the memory now
        }
        CloseClipboard();
    }

    /// Tries every method in the background. The connection in use is left
    /// alone.
    unsafe fn start_test(&self) {
        if matches!(*self.test(), Test::Running) {
            return;
        }
        *self.test() = Test::Running;
        let (test, window) = (self.test.clone(), self.window.get() as isize);
        std::thread::spawn(move || {
            let mut methods = vec![Strategy::Direct];
            methods.extend(Strategy::BYPASS);
            let reports = probe::run(&Resolver::default(), probe::ALL, &methods);
            let best = probe::best(&reports[1..]).map_or(tr("yok", "none"), |b| b.strategy.name());
            say!(
                "Bağlantı testi bitti, en uygun yöntem: {best}",
                "Connection test done, best method: {best}"
            );
            *test.lock().unwrap_or_else(|e| e.into_inner()) = Test::Done(reports);
            PostMessageW(window as HWND, WM_TESTED, 0, 0);
        });
        self.test_changed();
    }

    unsafe fn test_changed(&self) {
        let text = match *self.test() {
            Test::NotRun => tr("Testi başlat", "Start test"),
            Test::Running => tr("Deneniyor...", "Testing..."),
            Test::Done(_) => tr("Yeniden dene", "Test again"),
        };
        self.set_text(view::TEST, text);
        self.arrange();
    }

    /// What the button on the Roblox card does now; `None` while it is busy.
    fn roblox_button(&self) -> Option<&'static str> {
        let status = self.controller.get()?.status();
        if !status.apps.roblox() {
            return None;
        }
        match status.roblox {
            State::NotInstalled => Some(tr("Roblox'u kur", "Install Roblox")),
            State::Closed => Some(tr("Roblox'u aç", "Open Roblox")),
            State::Outside => Some(tr("ZerionDPI ile yeniden aç", "Reopen with ZerionDPI")),
            State::Failed => Some(tr("Yeniden dene", "Try again")),
            State::Downloading(_) | State::Installing | State::Opening | State::Connected => None,
        }
    }

    unsafe fn status_changed(&self) {
        let Some(status) = self.controller.get().map(Controller::status) else { return };
        if let Some(text) = self.roblox_button() {
            self.set_text(view::ROBLOX, text);
        }
        self.set_text(view::TOGGLE, self.toggle_text());
        let progress;
        let update = match status.update {
            Update::None => tr("Yeni sürümü kur", "Install update"),
            Update::Downloading(percent) => {
                progress = text!("İndiriliyor: %{percent}", "Downloading: {percent}%");
                &progress
            }
            Update::Installing => tr("Kuruluyor...", "Installing..."),
            Update::Failed => tr("Olmadı, yeniden dene", "Failed, try again"),
        };
        self.set_text(view::NEWER, update);
        self.arrange();
        self.tray(NIM_MODIFY, None);
        self.notify(status);
    }

    fn toggle_text(&self) -> &'static str {
        if self.phase() == Phase::Off {
            tr("Aç", "Turn on")
        } else {
            tr("Kapat", "Turn off")
        }
    }

    /// Tells about a change that the closed window can not show.
    unsafe fn notify(&self, status: Status) {
        let Some(before) = self.told.replace(Some(status.clone())) else { return };
        if !self.settings.get().notify || IsWindowVisible(self.window.get()) != 0 {
            return;
        }
        let text = if status.phase == Phase::Failed && before.phase != Phase::Failed {
            status.detail
        } else if status.connected && !before.connected {
            tr("Discord bağlandı.", "Discord is connected.").into()
        } else if status.roblox == State::Connected && before.roblox != State::Connected {
            tr("Roblox bağlandı.", "Roblox is connected.").into()
        } else if let (Some(version), None) = (&status.newer, &before.newer) {
            text!("Yeni sürüm hazır: {version}", "A new version is ready: {version}")
        } else {
            return;
        };
        self.tray(NIM_MODIFY, Some(&text));
    }

    /// Asks first, because the installer closes Discord.
    unsafe fn update(&self) {
        let status = self.controller().status();
        let Some(version) = status.newer else { return };
        if !matches!(status.update, Update::None | Update::Failed) {
            return;
        }
        let mut question =
            text!("ZerionDPI {version} indirilip kurulsun mu?", "Download and install ZerionDPI {version}?");
        if status.connected {
            question += tr(
                "\n\nDiscord bu sırada kapanıp yeniden açılır. Görüşmedeysen önce görüşmeyi bitir.",
                "\n\nDiscord closes and opens again meanwhile. If you are in a call, finish it first.",
            );
        }
        let style = MB_YESNO | MB_ICONQUESTION;
        if MessageBoxW(self.window.get(), wide(&question).as_ptr(), w!("ZerionDPI"), style) == IDYES {
            self.controller().update();
        }
    }

    /// Lights up the button under the mouse.
    unsafe fn hover(&self, over: HWND) {
        let button = CONTROLS.iter().any(|c| self.control(c.id) == over);
        let over = if button { over } else { null_mut() };
        let before = self.hovered.replace(over);
        if before == over {
            return;
        }
        for changed in [before, over].into_iter().filter(|w| !w.is_null()) {
            InvalidateRect(changed, null(), 0);
        }
        if over.is_null() {
            KillTimer(self.window.get(), HOVER_TIMER);
        } else {
            SetTimer(self.window.get(), HOVER_TIMER, 100, None);
        }
    }

    /// Nothing tells us that the mouse left the window, so this looks.
    unsafe fn look_for_mouse(&self) {
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        self.hover(WindowFromPoint(at));
    }

    /// The panel keeps itself up to date only while it is open.
    unsafe fn shown(&self, visible: bool) {
        if visible {
            SetTimer(self.window.get(), TIMER, 500, None);
            self.refresh();
        } else {
            KillTimer(self.window.get(), TIMER);
        }
        // The window counts as visible only after this message.
        PostMessageW(self.window.get(), WM_STATUS, 0, 0);
    }

    unsafe fn refresh(&self) {
        self.measure(); // the window may have been minimized or restored
        let new_lines = self.read_log();
        let running = self.controller.get().and_then(|c| c.status().running);
        let uptime = running.map(|(_, since)| view::uptime(since.elapsed())).unwrap_or_default();
        let new_uptime = *self.shown_uptime.borrow() != uptime;
        if new_uptime {
            self.shown_uptime.replace(uptime);
        }
        if self.page.get() == Page::Status && (new_lines || new_uptime) {
            InvalidateRect(self.window.get(), null(), 0);
        }
    }

    /// Adds what is new in the log file to the log page.
    unsafe fn read_log(&self) -> bool {
        let view = self.control(LOG_VIEW);
        let (mut from, mut to) = (0u32, 0u32);
        SendMessageW(view, EM_GETSEL, &raw mut from as WPARAM, &raw mut to as LPARAM);
        if from != to {
            return false; // being copied by hand; adding text would undo it
        }
        let Some(mut file) = log::default_path().and_then(|p| File::open(p).ok()) else { return false };
        let start = self.log_read.get();
        if file.metadata().is_ok_and(|m| m.len() < start) {
            SetWindowTextW(view, w!("")); // the file started over
        }
        let mut new = Vec::new();
        let Ok(end) = log::copy_new(&mut file, start, &mut new) else { return false };
        self.log_read.set(end);
        let text = String::from_utf8_lossy(&new);
        let Some(last) = text.lines().rfind(|l| !l.trim().is_empty()) else { return false };
        self.last_event.replace(last.to_owned());
        let length = GetWindowTextLengthW(view);
        SendMessageW(view, EM_SETSEL, length as WPARAM, length as LPARAM);
        SendMessageW(view, EM_REPLACESEL, 0, wide(&text).as_ptr() as LPARAM);
        true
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
            self.tray(
                NIM_MODIFY,
                Some(tr(
                    "Arka planda açık. Kapatmak için bu simgeye sağ tıkla.",
                    "Still running. Right-click this icon to close it.",
                )),
            );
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
        let tip = if on {
            tr("ZerionDPI açık", "ZerionDPI is on")
        } else {
            tr("ZerionDPI kapalı", "ZerionDPI is off")
        };
        copy_wide(&mut data.szTip, tip);
        if let Some(text) = balloon {
            data.uFlags |= NIF_INFO;
            copy_wide(&mut data.szInfoTitle, "ZerionDPI");
            copy_wide(&mut data.szInfo, text);
        }
        Shell_NotifyIconW(action, &data);
    }

    unsafe fn tray_menu(&self) {
        let menu = CreatePopupMenu();
        let add = |id, text: &str| AppendMenuW(menu, MF_STRING, id, wide(text).as_ptr());
        add(view::TOGGLE, self.toggle_text());
        add(MENU_SHOW, tr("Pencereyi göster", "Show window"));
        add(MENU_LOG, tr("Günlüğü göster", "Show log"));
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        add(MENU_EXIT, tr("Çıkış", "Exit"));
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        // Without this the menu stays open when the user clicks elsewhere.
        SetForegroundWindow(self.window.get());
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, at.x, at.y, 0, self.window.get(), null());
        DestroyMenu(menu);
        match chosen as usize {
            MENU_SHOW => self.show(),
            MENU_LOG => {
                self.open_page(Page::Log);
                self.show();
            }
            MENU_EXIT => self.exit(),
            id => self.command(id),
        }
    }

    fn with_view(&self, draw: impl FnOnce(&View)) {
        let Some(controller) = self.controller.get() else { return };
        draw(&View {
            page: self.page.get(),
            status: &controller.status(),
            test: &self.test(),
            last_event: &self.last_event.borrow(),
            autostart: autostart::is_enabled(),
            settings: self.settings.get(),
            samples: &self.samples.borrow(),
            theme: self.theme(),
            fonts: &self.fonts.borrow(),
            dpi: self.dpi.get(),
        });
    }

    /// Draws into memory first, so that nothing flickers.
    unsafe fn draw_window(&self, dc: HDC) {
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(self.window.get(), &mut r);
        let memory = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, r.right, r.bottom);
        let old = SelectObject(memory, bitmap);
        {
            let c = Canvas::new(memory);
            c.fill_rect(&r, self.theme().background);
            self.with_view(|v| v.draw(&c));
        }
        BitBlt(dc, 0, 0, r.right, r.bottom, memory, 0, 0, SRCCOPY);
        SelectObject(memory, old);
        DeleteObject(bitmap);
        DeleteDC(memory);
    }

    unsafe fn draw_button(&self, item: &DRAWITEMSTRUCT) {
        let Some(control) = CONTROLS.iter().find(|c| c.id == item.CtlID as usize) else { return };
        let mut text = [0u16; 64];
        let length = GetWindowTextW(item.hwndItem, text.as_mut_ptr(), text.len() as i32);
        let text = String::from_utf16_lossy(&text[..length as usize]);
        let state = ButtonState {
            pressed: item.itemState & ODS_SELECTED != 0,
            hovered: item.hwndItem == self.hovered.get(),
            focused: item.itemState & ODS_FOCUS != 0 && item.itemState & ODS_NOFOCUSRECT == 0,
        };
        let c = Canvas::new(item.hDC);
        self.with_view(|v| v.draw_button(&c, control, &text, &item.rcItem, state));
    }
}
