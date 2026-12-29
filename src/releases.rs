//! Looks for a newer ZerionDPI on GitHub and installs it when asked to.
//!
//! Every release has a small file, `surum.txt`, with its version and the
//! SHA-256 of its installer. Nothing is downloaded or installed by itself.

use crate::http::Download;
use std::io;

const PAGE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    sha256: [u8; 32],
}

fn is_github(host: &str) -> bool {
    host == "github.com" || host.ends_with(".githubusercontent.com")
}

/// The newest release, if it is newer than this program.
pub fn newer() -> io::Result<Option<Release>> {
    // GitHub is not blocked. Its API would count everybody behind the same
    // mobile address together; plain files have no such limit.
    let mut download = Download { port: None, allowed: is_github, max_size: 4096, progress: &mut |_| {} };
    let text = download.get(&format!("{PAGE}/latest/download/surum.txt"))?;
    let release = parse(&String::from_utf8_lossy(&text))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "surum.txt anlaşılamadı"))?;
    let newer = numbers(&release.version) > numbers(env!("CARGO_PKG_VERSION"));
    Ok(newer.then_some(release))
}

/// Reads `0.4.0 <64 hex digits>`.
fn parse(text: &str) -> Option<Release> {
    let mut words = text.split_whitespace();
    let (version, hash) = (words.next()?, words.next()?);
    numbers(version)?;
    if words.next().is_some() || hash.len() != 64 || !hash.is_ascii() {
        return None;
    }
    let mut sha256 = [0; 32];
    for (i, byte) in sha256.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hash[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(Release { version: version.to_owned(), sha256 })
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let digits = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    let parts: Vec<u32> =
        version.split('.').map(|n| digits(n).then(|| n.parse().ok())?).collect::<Option<_>>()?;
    parts.try_into().ok()
}

#[cfg(windows)]
pub use self::windows::{clean_up, install};

#[cfg(windows)]
mod windows {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;
    use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};

    const MAX_INSTALLER: usize = 64 * 1024 * 1024;

    fn installer() -> PathBuf {
        std::env::temp_dir().join("ZerionDPI").join("ZerionDPI-Setup.exe")
    }

    /// Removes the installer of the last update, unless it is still running.
    pub fn clean_up() {
        let _ = std::fs::remove_file(installer());
    }

    /// Downloads the installer and starts it. It closes this program, and
    /// `resume` tells it how to start the new one: `open`, `on` or `off`.
    pub fn install(release: &Release, resume: &str, progress: &mut dyn FnMut(u8)) -> io::Result<()> {
        let file = installer();
        let bytes = fetch(release, progress)?;
        std::fs::create_dir_all(file.with_file_name(""))?;
        std::fs::write(&file, bytes)?;
        Command::new(&file)
            // The start-up switch in the app counts, not the choice that was
            // made during the first installation.
            .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/MERGETASKS=!autostart"])
            .arg(format!("/UPDATE={resume}"))
            .spawn()
            .map(drop)
    }

    fn fetch(release: &Release, progress: &mut dyn FnMut(u8)) -> io::Result<Vec<u8>> {
        let url = format!("{PAGE}/download/v{}/ZerionDPI-Setup.exe", release.version);
        let bytes =
            Download { port: None, allowed: is_github, max_size: MAX_INSTALLER, progress }.get(&url)?;
        if sha256(&bytes)? != release.sha256 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "indirilen dosya bozuk, çalıştırılmadı"));
        }
        Ok(bytes)
    }

    fn sha256(data: &[u8]) -> io::Result<[u8; 32]> {
        let mut hash = [0; 32];
        // SAFETY: both lengths are those of the buffers.
        let status = unsafe {
            BCryptHash(
                BCRYPT_SHA256_ALG_HANDLE,
                std::ptr::null(),
                0,
                data.as_ptr(),
                data.len() as u32,
                hash.as_mut_ptr(),
                hash.len() as u32,
            )
        };
        (status == 0).then_some(hash).ok_or_else(|| io::Error::other("SHA-256 hesaplanamadı"))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn hashes_as_the_standard_says() {
            let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
            assert_eq!(sha256(b"abc").unwrap(), parse(&format!("1.0.0 {abc}")).unwrap().sha256);
        }

        /// Needs GitHub, so only the workflow runs it.
        #[test]
        #[ignore]
        fn fetches_a_real_release_and_refuses_a_wrong_hash() {
            let mut release = parse(&format!("0.3.0 {}", "0".repeat(64))).unwrap();
            let mut last = 0;
            let refused = fetch(&release, &mut |p| last = p).unwrap_err();
            assert_eq!((refused.kind(), last), (io::ErrorKind::InvalidData, 100));
            let url = format!("{PAGE}/download/v0.3.0/ZerionDPI-Setup.exe");
            let mut download =
                Download { port: None, allowed: is_github, max_size: MAX_INSTALLER, progress: &mut |_| {} };
            release.sha256 = sha256(&download.get(&url).unwrap()).unwrap();
            assert!(fetch(&release, &mut |_| {}).unwrap().starts_with(b"MZ"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_a_version_and_a_hash() {
        let hash = "0a".repeat(32);
        let release = parse(&format!("0.4.0 {hash}\n")).unwrap();
        assert_eq!((release.version.as_str(), release.sha256), ("0.4.0", [10; 32]));
        for bad in ["", "0.4.0", "0.4 HASH", "v0.4.0 HASH", "0.4.0/../x HASH", "0.4.0 HASH x", "0.4.0 0a"] {
            assert_eq!(parse(&bad.replace("HASH", &hash)), None, "{bad}");
        }
        assert_eq!(parse(&format!("0.4.0 {}", "zz".repeat(32))), None);
    }

    #[test]
    fn compares_versions_as_numbers() {
        assert!(numbers("0.10.0") > numbers("0.9.3"));
        assert!(numbers(env!("CARGO_PKG_VERSION")).is_some());
        assert_eq!((numbers("1.0"), numbers("1.0.0-beta"), numbers("1.+1.0")), (None, None, None));
    }

    #[test]
    fn downloads_only_from_github() {
        assert!(is_github("github.com") && is_github("release-assets.githubusercontent.com"));
        assert!(!is_github("github.com.evil.net") && !is_github("evilgithub.com"));
    }
}
