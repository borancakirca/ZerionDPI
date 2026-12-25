//! "Start with Windows": one value under the current user's Run key.

use std::io;
use std::ptr::null_mut;
use windows_sys::core::w;
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

const KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NAME: PCWSTR = w!("ZerionDPI");

/// Passed by Windows at sign-in: start switched on, in the tray.
pub const ARGUMENT: &str = "--autostart";

pub fn is_enabled() -> bool {
    // SAFETY: with no buffer the call only reports whether the value exists.
    let result = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, KEY, NAME, RRF_RT_REG_SZ, null_mut(), null_mut(), null_mut())
    };
    result == ERROR_SUCCESS
}

pub fn set_enabled(on: bool) -> io::Result<()> {
    let result = if on {
        let command = format!("\"{}\" {ARGUMENT}", std::env::current_exe()?.display());
        let data: Vec<u16> = command.encode_utf16().chain([0]).collect();
        // SAFETY: `data` is a null-terminated string and its size is in bytes.
        unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, KEY, NAME, REG_SZ, data.as_ptr().cast(), data.len() as u32 * 2)
        }
    } else {
        // SAFETY: both arguments are constant null-terminated strings.
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, NAME) } {
            ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
            other => other,
        }
    };
    match result {
        ERROR_SUCCESS => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}
