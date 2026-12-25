//! Checks who signed a downloaded program.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Security::Cryptography::{CertGetNameStringW, CERT_NAME_ATTR_TYPE};
use windows_sys::Win32::Security::WinTrust::*;

/// The organization in the signature, if Windows trusts the file.
pub fn organization(file: &Path) -> Option<String> {
    let path: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the structures are plain C data that outlive both calls, and the
    // state opened by the first call is closed by the second.
    unsafe {
        let mut info: WINTRUST_FILE_INFO = std::mem::zeroed();
        info.cbStruct = std::mem::size_of::<WINTRUST_FILE_INFO>() as u32;
        info.pcwszFilePath = path.as_ptr();
        let mut data: WINTRUST_DATA = std::mem::zeroed();
        data.cbStruct = std::mem::size_of::<WINTRUST_DATA>() as u32;
        data.dwUIChoice = WTD_UI_NONE;
        data.fdwRevocationChecks = WTD_REVOKE_NONE;
        data.dwUnionChoice = WTD_CHOICE_FILE;
        data.Anonymous.pFile = &mut info;
        data.dwStateAction = WTD_STATEACTION_VERIFY;
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        // No window, and none may be shown.
        let nobody = -1isize as HWND;
        let trusted = WinVerifyTrust(nobody, &mut action, (&raw mut data).cast::<c_void>()) == 0;
        let name = if trusted { signer(&data) } else { None };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(nobody, &mut action, (&raw mut data).cast::<c_void>());
        name
    }
}

/// # Safety
/// `data` must hold the state of a successful verification.
unsafe fn signer(data: &WINTRUST_DATA) -> Option<String> {
    let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
    if provider.is_null() {
        return None;
    }
    let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
    if signer.is_null() || (*signer).csCertChain == 0 || (*signer).pasCertChain.is_null() {
        return None;
    }
    let certificate = (*(*signer).pasCertChain).pCert;
    let organization = c"2.5.4.10".as_ptr().cast::<c_void>();
    let mut name = [0u16; 256];
    let (room, to) = (name.len() as u32, name.as_mut_ptr());
    let length = CertGetNameStringW(certificate, CERT_NAME_ATTR_TYPE, 0, organization, to, room);
    // Includes the terminating zero; 1 means that there is no such name.
    (length > 1).then(|| String::from_utf16_lossy(&name[..length as usize - 1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn does_not_trust_an_unsigned_program() {
        assert_eq!(organization(&std::env::current_exe().unwrap()), None);
        assert_eq!(organization(Path::new("yok.exe")), None);
    }
}
