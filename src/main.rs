#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod paint;
#[cfg(windows)]
mod view;
#[cfg(windows)]
mod window;

#[cfg(windows)]
fn main() {
    window::run(std::env::args().nth(1).as_deref());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("ZerionDPI penceresi yalnızca Windows'ta çalışır. Burada ZerionDPI-cli kullanılabilir.");
    std::process::exit(1);
}
