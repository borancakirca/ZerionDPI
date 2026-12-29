//! Passes Discord's update requests on to Discord.
//!
//! The updater ignores Discord's own proxy switch and only knows the proxy of
//! the whole computer, which we do not touch. Instead Discord's settings file
//! names us as its update server (see `discord_settings`), and we fetch what
//! it asks for. Packages carry checksums in a list that we receive over a
//! certificate-checked connection.

use crate::net::SplitStream;
use crate::say;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub type Upstream = native_tls::TlsStream<SplitStream>;

const UPDATE_SERVER: &str = "updates.discord.com";
/// `/_h/<host>/<path>` stands for `https://<host>/<path>`.
const HOST_PREFIX: &str = "/_h/";
const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_HEAD: usize = 32 * 1024;
const MAX_REWRITTEN: u64 = 16 * 1024 * 1024;

/// Time to unpack a download before the next one or a restart.
const SETTLE: Duration = Duration::from_secs(10);

/// Downloads under way, and when the last one ended.
static DOWNLOADS: Mutex<(usize, Option<Instant>)> = Mutex::new((0, None));

struct Download;

impl Download {
    fn begin() -> Download {
        DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner()).0 += 1;
        Download
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        let mut d = DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner());
        *d = (d.0 - 1, Some(Instant::now()));
    }
}

/// Whether Discord is installing an update and should not be interrupted.
pub fn in_progress() -> bool {
    let (active, ended) = *DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner());
    active > 0 || ended.is_some_and(|t| t.elapsed() < SETTLE)
}

pub fn handle(
    mut client: TcpStream,
    request: &str,
    open: impl FnOnce(&str) -> io::Result<Upstream>,
) -> io::Result<()> {
    let base = format!("127.0.0.1:{}", client.local_addr()?.port());
    let Some(target) = parse(request, &base) else {
        return reply(&mut client, "404 Not Found");
    };
    let _download = (target.host != UPDATE_SERVER).then(Download::begin);
    let mut server = match open(&target.host) {
        Ok(s) => s,
        Err(e) => {
            let host = &target.host;
            say!(
                "Güncelleme sunucusuna ulaşılamadı: {host} ({e})",
                "Update server not reached: {host} ({e})"
            );
            return reply(&mut client, "502 Bad Gateway");
        }
    };
    let (host, path) = (&target.host, target.path.split('?').next().unwrap_or(""));
    say!("Discord güncellemesi: {host}{path}", "Discord update: {host}{path}");
    server.get_ref().set_timeout(TIMEOUT)?;
    server.write_all(target.head.as_bytes())?;
    io::copy(&mut (&client).take(target.body_len), &mut server)?;
    let answered = answer(&mut server, &mut client, &base);
    let _ = server.shutdown();
    answered
}

fn reply(client: &mut TcpStream, status: &str) -> io::Result<()> {
    write!(client, "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
}

#[derive(Debug, PartialEq)]
struct Target {
    host: String,
    path: String,
    /// The request to send to `host`.
    head: String,
    body_len: u64,
}

fn is_update_host(host: &str) -> bool {
    host == UPDATE_SERVER || host.ends_with(".discordapp.net")
}

pub(crate) fn header<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let (key, value) = line.split_once(':')?;
    key.eq_ignore_ascii_case(name).then_some(value.trim())
}

fn parse(request: &str, base: &str) -> Option<Target> {
    let mut lines = request.split("\r\n");
    let mut words = lines.next()?.split(' ');
    let (method, path) = (words.next()?, words.next()?);
    if !matches!(method, "GET" | "HEAD" | "POST") || !path.starts_with('/') {
        return None;
    }
    let (host, path) = match path.strip_prefix(HOST_PREFIX) {
        Some(rest) => {
            let (host, _) = rest.split_once('/')?;
            (host, &rest[host.len()..])
        }
        None => (UPDATE_SERVER, path),
    };
    if !is_update_host(host) {
        return None;
    }
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    let (mut body_len, mut for_us) = (0, false);
    for line in lines.filter(|l| !l.is_empty()) {
        if let Some(h) = header(line, "Host") {
            // A web page that points its own name at this computer fails here.
            for_us = h == base;
            continue;
        }
        if let Some(n) = header(line, "Content-Length") {
            body_len = n.parse().ok()?;
        }
        // Compressed lists could not be read and rewritten.
        let ours = ["Connection", "Accept-Encoding", "Transfer-Encoding"];
        if ours.iter().all(|name| header(line, name).is_none()) {
            head.push_str(line);
            head.push_str("\r\n");
        }
    }
    head.push_str("\r\n");
    for_us.then(|| Target { host: host.into(), path: path.into(), head, body_len })
}

/// Points links to Discord's download servers back at us.
fn rewrite(text: &str, base: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("https://") {
        let after = &rest[at + 8..];
        let end = after.find(['/', '"', '?']).unwrap_or(after.len());
        out.push_str(&rest[..at]);
        if is_update_host(&after[..end]) && after[end..].starts_with('/') {
            out.push_str(&format!("http://{base}{HOST_PREFIX}"));
        } else {
            out.push_str("https://");
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn bad(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

/// Copies the server's answer to the client, rewriting links in JSON.
fn answer(server: &mut impl Read, client: &mut impl Write, base: &str) -> io::Result<()> {
    let mut buf = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    let end = loop {
        if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        let n = server.read(&mut chunk)?;
        if n == 0 || buf.len() > MAX_HEAD {
            return Err(bad("incomplete answer from the update server"));
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let start = buf.split_off(end + 4);
    let head = String::from_utf8_lossy(&buf[..end]);
    let find = |name| head.split("\r\n").skip(1).find_map(|l| header(l, name));
    let is_json = find("Content-Type").is_some_and(|v| v.starts_with("application/json"));
    let chunked = find("Transfer-Encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked"));
    let length: Option<u64> = find("Content-Length").and_then(|v| v.parse().ok());

    let mut out = String::new();
    for line in head.split("\r\n") {
        let dropped = header(line, "Connection").is_some()
            || (is_json
                && ["Content-Length", "Transfer-Encoding", "X-Content-Hash"]
                    .iter()
                    .any(|n| header(line, n).is_some()));
        if header(line, "Location").is_some() {
            out.push_str(&rewrite(line, base));
            out.push_str("\r\n");
        } else if !dropped {
            out.push_str(line);
            out.push_str("\r\n");
        }
    }
    out.push_str("Connection: close\r\n");

    let mut body = start.as_slice().chain(server);
    if !is_json {
        client.write_all((out + "\r\n").as_bytes())?;
        return copy_body(&mut body, client, if chunked { None } else { length }, &mut chunk);
    }
    let mut json = Vec::new();
    if chunked {
        body.take(MAX_REWRITTEN).read_to_end(&mut json).or_else(ignore_abrupt_end)?;
        json = unchunk(&json).ok_or_else(|| bad("incomplete answer from the update server"))?;
    } else {
        copy_body(&mut body.take(MAX_REWRITTEN), &mut json, length, &mut chunk)?;
    }
    let json = rewrite(&String::from_utf8_lossy(&json), base);
    out.push_str(&format!("Content-Length: {}\r\n\r\n{json}", json.len()));
    client.write_all(out.as_bytes())
}

/// Servers may drop the connection without TLS's goodbye message.
fn ignore_abrupt_end(e: io::Error) -> io::Result<usize> {
    match e.kind() {
        io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted => {
            Ok(0)
        }
        _ => Err(e),
    }
}

/// Copies `length` bytes, or until the end if it is not known.
fn copy_body(
    from: &mut impl Read,
    to: &mut impl Write,
    length: Option<u64>,
    buf: &mut [u8],
) -> io::Result<()> {
    let mut left = length.unwrap_or(u64::MAX);
    while left > 0 {
        let want = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let n = match from.read(&mut buf[..want]) {
            Err(e) if length.is_none() => ignore_abrupt_end(e)?,
            other => other?,
        };
        if n == 0 {
            // HEAD and 304 answers have a length but no body.
            break;
        }
        to.write_all(&buf[..n])?;
        left -= n as u64;
    }
    Ok(())
}

pub(crate) fn unchunk(mut data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = data.windows(2).position(|w| w == b"\r\n")?;
        let size = std::str::from_utf8(&data[..line_end]).ok()?.split(';').next()?.trim();
        let size = usize::from_str_radix(size, 16).ok()?;
        data = &data[line_end + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(data.get(..size)?);
        data = data.get(size.checked_add(2)?..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "127.0.0.1:18650";

    fn get(path: &str, host: &str) -> Option<Target> {
        parse(&format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nAccept-Encoding: gzip\r\nX: 1\r\n\r\n"), BASE)
    }

    #[test]
    fn maps_requests_to_discord() {
        let t = get("/distributions/app?x=1", BASE).unwrap();
        assert_eq!(
            t.head,
            "GET /distributions/app?x=1 HTTP/1.1\r\nHost: updates.discord.com\r\nConnection: close\r\nX: 1\r\n\r\n"
        );
        let t = get("/_h/stable.dl2.discordapp.net/distro/a", BASE).unwrap();
        assert_eq!((t.host.as_str(), t.path.as_str()), ("stable.dl2.discordapp.net", "/distro/a"));
    }

    #[test]
    fn refuses_other_hosts_and_foreign_pages() {
        assert_eq!(get("/_h/example.com/x", BASE), None);
        assert_eq!(get("/_h/discord.com/api", BASE), None);
        assert_eq!(get("/_h/evildiscordapp.net/x", BASE), None);
        assert_eq!(get("/_h/stable.dl2.discordapp.net", BASE), None);
        assert_eq!(get("/x", "evil.example"), None);
        assert_eq!(parse("GET /x HTTP/1.1\r\n\r\n", BASE), None);
        assert_eq!(parse("DELETE /x HTTP/1.1\r\nHost: 127.0.0.1:18650\r\n\r\n", BASE), None);
    }

    #[test]
    fn rewrites_only_download_links() {
        let json =
            r#"{"url":"https://stable.dl2.discordapp.net/a","b":"https://example.com/c","d":"https://"}"#;
        assert_eq!(
            rewrite(json, BASE),
            r#"{"url":"http://127.0.0.1:18650/_h/stable.dl2.discordapp.net/a","b":"https://example.com/c","d":"https://"}"#
        );
    }

    fn answered(from: &str) -> String {
        let mut out = Vec::new();
        answer(&mut from.as_bytes(), &mut out, BASE).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn rewrites_json_and_fixes_its_length() {
        let link = r#""https://dl.discordapp.net/a""#;
        let want = r#""http://127.0.0.1:18650/_h/dl.discordapp.net/a""#;
        let want = format!("Connection: close\r\nContent-Length: {}\r\n\r\n{want}", want.len());
        let plain = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{link}",
            link.len()
        );
        assert!(answered(&plain).ends_with(&want));
        let chunked = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n{}\r\n{:x}\r\n{}\r\n0\r\n\r\n",
            &link[..5], link.len() - 5, &link[5..]
        );
        let got = answered(&chunked);
        assert!(got.ends_with(&want) && !got.contains("chunked"));
    }

    #[test]
    fn knows_when_an_update_is_being_installed() {
        assert!(!in_progress());
        let d = Download::begin();
        assert!(in_progress());
        drop(d);
        assert!(in_progress()); // still unpacking
    }

    #[test]
    fn passes_packages_through_unchanged() {
        let from =
            "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nContent-Type: application/octet-stream\r\n\r\nabcdEXTRA";
        assert!(answered(from).ends_with("\r\nConnection: close\r\n\r\nabcd"));
    }
}
