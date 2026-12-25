//! Finds and ends programs by name.

use std::ffi::c_void;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, UNICODE_STRING};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE,
};

pub struct Process(HANDLE);

impl Process {
    /// Only for reading how it was started.
    pub fn open(pid: u32) -> Option<Process> {
        Self::open_for(pid, PROCESS_QUERY_LIMITED_INFORMATION)
    }

    fn open_for(pid: u32, access: u32) -> Option<Process> {
        // SAFETY: a null result is turned into None, any other is owned here.
        let handle = unsafe { OpenProcess(access, 0, pid) };
        (!handle.is_null()).then_some(Process(handle))
    }

    pub fn command_line(&self) -> Option<String> {
        // u64 elements keep the UNICODE_STRING at the start aligned.
        let mut buf = vec![0u64; 9 * 1024];
        let size = (buf.len() * 8) as u32;
        let mut used = 0;
        // SAFETY: the kernel writes at most `size` bytes: a UNICODE_STRING
        // whose pointer refers to text later in the same buffer.
        unsafe {
            let status = NtQueryInformationProcess(
                self.0,
                ProcessCommandLineInformation,
                buf.as_mut_ptr().cast::<c_void>(),
                size,
                &mut used,
            );
            if status < 0 {
                return None;
            }
            let text = &*buf.as_ptr().cast::<UNICODE_STRING>();
            if text.Buffer.is_null() {
                return None;
            }
            let chars = std::slice::from_raw_parts(text.Buffer, text.Length as usize / 2);
            Some(String::from_utf16_lossy(chars))
        }
    }

    pub fn exe(&self) -> Option<PathBuf> {
        let mut buf = vec![0u16; 32 * 1024];
        let mut len = buf.len() as u32;
        // SAFETY: `len` is the buffer's capacity in characters.
        let ok = unsafe { QueryFullProcessImageNameW(self.0, 0, buf.as_mut_ptr(), &mut len) };
        (ok != 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle is owned and closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// Process ids of the given programs (names without `.exe`). Every program is
/// only seen by name in the system's list; none is opened here.
pub fn named(names: &[&'static str]) -> Vec<(u32, &'static str)> {
    let mut found = Vec::new();
    // SAFETY: the snapshot handle is checked and closed, and `entry` is a
    // plain C struct whose size field is set as the API requires.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
            if let Some(stem) = name.strip_suffix(".exe") {
                if let Some(name) = names.iter().find(|n| n.eq_ignore_ascii_case(stem)) {
                    found.push((entry.th32ProcessID, *name));
                }
            }
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    found
}

/// Ends every process with this name directly, without asking it.
pub fn stop(name: &'static str) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = named(&[name]);
        if left.is_empty() {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(io::Error::other(format!("{name} kapatılamadı")));
        }
        for (pid, _) in left {
            if let Some(p) = Process::open_for(pid, PROCESS_TERMINATE) {
                // SAFETY: the handle is valid and has terminate access.
                unsafe { TerminateProcess(p.0, 0) };
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}
