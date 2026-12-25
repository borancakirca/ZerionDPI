//! What ZerionDPI is doing, in plain lines: to the console for the command
//! line tool, to a small file for the app (shown by "İşlemleri göster").

use std::fmt::Arguments;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// The file starts over at this size; it is a live view, not an archive.
const MAX_SIZE: u64 = 1024 * 1024;

static FILE: Mutex<Option<File>> = Mutex::new(None);

/// `%LOCALAPPDATA%\ZerionDPI\islemler.log`
pub fn default_path() -> Option<PathBuf> {
    Some(Path::new(&std::env::var_os("LOCALAPPDATA")?).join("ZerionDPI").join("islemler.log"))
}

/// Sends further lines to `path`, starting with an empty file.
pub fn to_file(path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = OpenOptions::new().create(true).write(true).truncate(true).open(path)?;
    *FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
    Ok(())
}

pub fn line(text: Arguments) {
    match FILE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        // Logging must never get in the way of the connection itself.
        Some(file) => drop(append(file, &format!("{}{text}\r\n", clock()), MAX_SIZE)),
        None => println!("{text}"),
    }
}

#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => { $crate::log::line(format_args!($($arg)*)) };
}

fn append(file: &mut File, text: &str, max: u64) -> io::Result<()> {
    if file.stream_position()? + text.len() as u64 > max {
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
    }
    file.write_all(text.as_bytes())
}

#[cfg(windows)]
fn clock() -> String {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: SYSTEMTIME is plain data that the call fills in.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!("{:02}:{:02}:{:02}  ", t.wHour, t.wMinute, t.wSecond)
}

#[cfg(not(windows))]
fn clock() -> String {
    String::new()
}

/// Prints the file and then every new line, forever.
pub fn follow(path: &Path) -> io::Result<()> {
    let mut pos = 0;
    loop {
        // Missing until the app runs for the first time.
        if let Ok(mut file) = File::open(path) {
            pos = copy_new(&mut file, pos, &mut io::stdout())?;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Copies whole lines that were added after `pos`; returns the new position.
pub fn copy_new(file: &mut File, mut pos: u64, out: &mut impl Write) -> io::Result<u64> {
    if file.metadata()?.len() < pos {
        pos = 0; // started over
    }
    file.seek(SeekFrom::Start(pos))?;
    let mut new = Vec::new();
    file.read_to_end(&mut new)?;
    // Leave a half-written line for the next round.
    let whole = new.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    out.write_all(String::from_utf8_lossy(&new[..whole]).as_bytes())?;
    out.flush()?;
    Ok(pos + whole as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewer_keeps_up_when_the_file_starts_over() {
        let path = std::env::temp_dir().join(format!("zeriondpi-log-{}", std::process::id()));
        let mut writer = File::create(&path).unwrap();
        let mut reader = File::open(&path).unwrap();
        let mut seen = Vec::new();

        append(&mut writer, "açıldı\r\n", 20).unwrap();
        writer.write_all(b"yar").unwrap();
        let pos = copy_new(&mut reader, 0, &mut seen).unwrap();
        assert_eq!(String::from_utf8_lossy(&seen), "açıldı\r\n");
        writer.write_all(b"im\r\n").unwrap();
        let pos = copy_new(&mut reader, pos, &mut seen).unwrap();
        append(&mut writer, "yeni\r\n", 20).unwrap();
        assert_eq!(writer.metadata().unwrap().len(), 6);
        copy_new(&mut reader, pos, &mut seen).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(String::from_utf8_lossy(&seen), "açıldı\r\nyarim\r\nyeni\r\n");
    }
}
