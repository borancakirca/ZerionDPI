//! HTTPS downloads for ZerionDPI itself. Blocked addresses are asked through our
//! own proxy, so that they open in the same way as for Discord and Roblox.

use crate::net;
use crate::updates::{header, unchunk};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpStream, ToSocketAddrs};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_HEAD: usize = 32 * 1024;
/// Between tries when the server is too busy.
const PAUSES: [Duration; 3] = [Duration::from_secs(2), Duration::from_secs(6), Duration::from_secs(15)];
const MAX_REDIRECTS: usize = 5;

pub struct Download<'a> {
    /// Our own proxy; `None` connects directly.
    pub port: Option<u16>,
    /// Whether a host may be asked; also checked after every redirect.
    pub allowed: fn(&str) -> bool,
    pub max_size: usize,
    /// Called with the percentage that has arrived.
    pub progress: &'a mut dyn FnMut(u8),
}

struct Answer {
    status: u16,
    location: Option<String>,
    body: Vec<u8>,
}

impl Download<'_> {
    pub fn get(&mut self, url: &str) -> io::Result<Vec<u8>> {
        let (mut host, mut path) = split_url(url).ok_or_else(|| bad("geçersiz adres"))?;
        for _ in 0..MAX_REDIRECTS {
            if !(self.allowed)(&host) {
                return Err(io::Error::other(format!("beklenmeyen adres: {host}")));
            }
            let answer =
                patiently(&PAUSES, || self.request(&host, &path), |a| (500..600).contains(&a.status))?;
            match (answer.status, answer.location) {
                (200, _) => return Ok(answer.body),
                (300..400, Some(to)) if to.starts_with('/') => path = to,
                (300..400, Some(to)) => {
                    (host, path) = split_url(&to).ok_or_else(|| bad("geçersiz yönlendirme"))?;
                }
                (status, _) => return Err(io::Error::other(format!("{host} yanıtı: {status}"))),
            }
        }
        Err(bad("çok fazla yönlendirme"))
    }

    fn request(&mut self, host: &str, path: &str) -> io::Result<Answer> {
        let mut tcp = match self.port {
            Some(port) => TcpStream::connect((Ipv4Addr::LOCALHOST, port))?,
            None => net::connect(&(host, 443).to_socket_addrs()?.collect::<Vec<_>>())?,
        };
        tcp.set_read_timeout(Some(TIMEOUT))?;
        tcp.set_write_timeout(Some(TIMEOUT))?;
        if self.port.is_some() {
            write!(tcp, "CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n\r\n")?;
            if status(&read_head(&mut tcp)?) != Some(200) {
                return Err(io::Error::other(format!("{host} adresine ulaşılamadı")));
            }
        }
        let tls = native_tls::TlsConnector::new().map_err(io::Error::other)?;
        let mut tls = tls.connect(host, tcp).map_err(|e| io::Error::other(e.to_string()))?;
        write!(
            tls,
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
             ZerionDPI\r\nAccept: */*\r\nConnection: close\r\n\r\n"
        )?;
        read_answer(&mut tls, self.max_size, self.progress)
    }
}

fn bad(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

/// Host and path of an `https` address; no other port or login is accepted.
fn split_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    let valid = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-';
    if host.is_empty() || !host.chars().all(valid) || path.contains(char::is_whitespace) {
        return None;
    }
    let path = if path.starts_with('/') { path.to_owned() } else { format!("/{path}") };
    Some((host.to_ascii_lowercase(), path))
}

/// Byte by byte, so nothing after the head is swallowed.
fn read_head(from: &mut impl Read) -> io::Result<String> {
    let mut head = Vec::with_capacity(1024);
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= MAX_HEAD || from.read(&mut byte)? == 0 {
            return Err(bad("yanıt eksik"));
        }
        head.push(byte[0]);
    }
    Ok(String::from_utf8_lossy(&head).into_owned())
}

fn status(head: &str) -> Option<u16> {
    head.split(' ').nth(1)?.trim().parse().ok()
}

fn read_answer(from: &mut impl Read, max: usize, progress: &mut dyn FnMut(u8)) -> io::Result<Answer> {
    let head = read_head(from)?;
    let find = |name| head.split("\r\n").skip(1).find_map(|l| header(l, name)).map(str::to_owned);
    let status = status(&head).ok_or_else(|| bad("yanıt anlaşılamadı"))?;
    let mut answer = Answer { status, location: find("Location"), body: Vec::new() };
    if status != 200 {
        return Ok(answer);
    }
    let length: Option<usize> = find("Content-Length").and_then(|v| v.parse().ok());
    let mut chunk = vec![0u8; 64 * 1024];
    while length.is_none_or(|l| answer.body.len() < l) {
        let n = match from.read(&mut chunk) {
            // Without a length, servers may just hang up at the end.
            Err(_) if length.is_none() => 0,
            other => other?,
        };
        if n == 0 {
            break;
        }
        answer.body.extend_from_slice(&chunk[..n]);
        if answer.body.len() > max {
            return Err(bad("dosya beklenenden büyük"));
        }
        if let Some(l) = length.filter(|&l| l > 0) {
            progress((answer.body.len() * 100 / l).min(100) as u8);
        }
    }
    if find("Transfer-Encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        answer.body = unchunk(&answer.body).ok_or_else(|| bad("yanıt eksik"))?;
    } else if length.is_some_and(|l| answer.body.len() != l) {
        return Err(bad("indirme yarım kaldı"));
    }
    Ok(answer)
}

/// Asks again after each pause while the server says that it is too busy.
fn patiently<T>(
    pauses: &[Duration],
    mut ask: impl FnMut() -> io::Result<T>,
    busy: impl Fn(&T) -> bool,
) -> io::Result<T> {
    for &pause in pauses {
        let answer = ask()?;
        if !busy(&answer) {
            return Ok(answer);
        }
        std::thread::sleep(pause);
    }
    ask()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_a_busy_server_again_but_not_forever() {
        let pauses = [Duration::ZERO; 2];
        let run = |answers: [u16; 4]| {
            let mut left = answers.into_iter();
            let status = patiently(&pauses, || Ok(left.next().unwrap()), |&s| s == 503).unwrap();
            (status, 4 - left.len())
        };
        assert_eq!(run([200, 0, 0, 0]), (200, 1));
        assert_eq!(run([503, 200, 0, 0]), (200, 2));
        assert_eq!(run([404, 0, 0, 0]), (404, 1));
        assert_eq!(run([503, 503, 503, 0]), (503, 3));
    }

    #[test]
    fn splits_addresses_strictly() {
        let s = |u| split_url(u).map(|(h, p)| format!("{h} {p}"));
        assert_eq!(s("https://www.Roblox.com/a?b=1").as_deref(), Some("www.roblox.com /a?b=1"));
        assert_eq!(s("https://a.com").as_deref(), Some("a.com /"));
        for u in [
            "http://a.com/",
            "https://a.com:8443/",
            "https://u@a.com/",
            "https:///x",
            "https://a.com/\r\nX: 1",
        ] {
            assert_eq!(s(u), None, "{u}");
        }
    }

    fn answer(text: &str) -> io::Result<(Answer, Vec<u8>)> {
        let mut seen = Vec::new();
        read_answer(&mut text.as_bytes(), 20, &mut |p| seen.push(p)).map(|a| (a, seen))
    }

    #[test]
    fn reads_sized_chunked_and_redirected_answers() {
        let (a, seen) = answer("HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabcd").unwrap();
        assert_eq!((a.status, a.body.as_slice(), seen.as_slice()), (200, &b"abcd"[..], &[100][..]));
        let (a, _) =
            answer("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n0\r\n\r\n").unwrap();
        assert_eq!(a.body, b"ab");
        let (a, _) = answer("HTTP/1.1 302 Found\r\nlocation: https://b.com/\r\n\r\n").unwrap();
        assert_eq!((a.status, a.location.as_deref()), (302, Some("https://b.com/")));
    }

    #[test]
    fn rejects_short_and_oversized_answers() {
        assert!(answer("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabcd").is_err());
        assert!(answer("HTTP/1.1 200 OK\r\n\r\naaaaaaaaaaaaaaaaaaaaaaaaa").is_err());
    }
}
