//! DNS over HTTPS. The ISP answers Discord lookups with a block page address,
//! so Discord names are never sent to the system resolver.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const SERVERS: &[(&str, Ipv4Addr)] = &[
    ("cloudflare-dns.com", Ipv4Addr::new(1, 1, 1, 1)),
    ("dns.google", Ipv4Addr::new(8, 8, 8, 8)),
    ("dns.quad9.net", Ipv4Addr::new(9, 9, 9, 9)),
    ("cloudflare-dns.com", Ipv4Addr::new(1, 0, 0, 1)),
];
const TIMEOUT: Duration = Duration::from_secs(3);

/// The next server is asked too when one takes longer than this.
const PATIENCE: Duration = Duration::from_millis(400);
/// An answer may be used this long after it ran out, while a new one is on
/// its way. Nobody waits for a lookup then.
const GRACE: Duration = Duration::from_secs(3600);

type Answer = (Vec<Ipv4Addr>, u32);

#[derive(Clone, Default)]
pub struct Resolver(Arc<Mutex<HashMap<String, Entry>>>);

#[derive(Clone)]
struct Entry {
    ips: Vec<Ipv4Addr>,
    expires: Instant,
    refreshing: bool,
}

impl Resolver {
    pub fn resolve(&self, host: &str) -> io::Result<Vec<Ipv4Addr>> {
        self.resolve_with(host, ask)
    }

    fn resolve_with(&self, host: &str, ask: fn(&str) -> io::Result<Answer>) -> io::Result<Vec<Ipv4Addr>> {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        let now = Instant::now();
        let mut old = None;
        if let Some(entry) = self.lock().get_mut(&host) {
            if now < entry.expires {
                return Ok(entry.ips.clone());
            }
            if now < entry.expires + GRACE {
                if !std::mem::replace(&mut entry.refreshing, true) {
                    let (own, host) = (self.clone(), host.clone());
                    std::thread::spawn(move || {
                        if own.look_up(&host, ask).is_err() {
                            if let Some(entry) = own.lock().get_mut(&host) {
                                entry.refreshing = false;
                            }
                        }
                    });
                }
                return Ok(entry.ips.clone());
            }
            old = Some(entry.ips.clone());
        }
        // An old address beats no address when DNS is briefly unreachable.
        self.look_up(&host, ask).or_else(|e| old.ok_or(e))
    }

    fn look_up(&self, host: &str, ask: fn(&str) -> io::Result<Answer>) -> io::Result<Vec<Ipv4Addr>> {
        let (ips, ttl) = ask(host)?;
        let expires = Instant::now() + Duration::from_secs(ttl.clamp(60, 3600).into());
        self.lock().insert(host.to_owned(), Entry { ips: ips.clone(), expires, refreshing: false });
        Ok(ips)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Entry>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The first good answer. A slow or blocked server does not hold up the rest.
fn ask(host: &str) -> io::Result<Answer> {
    let (tx, answers) = mpsc::channel();
    let mut last = io::Error::other("no DNS server");
    let mut waiting = 0;
    let mut servers = SERVERS.iter();
    loop {
        let next = servers.next();
        if let Some(&(name, ip)) = next {
            let (tx, host) = (tx.clone(), host.to_owned());
            std::thread::spawn(move || drop(tx.send(query(name, ip, &host))));
            waiting += 1;
        }
        let patience = if next.is_some() { PATIENCE } else { TIMEOUT * 4 };
        match answers.recv_timeout(patience) {
            Ok(Ok(answer)) => return Ok(answer),
            Ok(Err(e)) => {
                last = e;
                waiting -= 1;
            }
            Err(_) if next.is_some() => {}
            Err(_) => return Err(last),
        }
        if waiting == 0 && servers.len() == 0 {
            return Err(last);
        }
    }
}

fn query(server: &str, ip: Ipv4Addr, host: &str) -> io::Result<(Vec<Ipv4Addr>, u32)> {
    let body = encode(host).ok_or_else(|| bad("invalid host name"))?;
    let tcp = TcpStream::connect_timeout(&SocketAddr::new(IpAddr::V4(ip), 443), TIMEOUT)?;
    tcp.set_read_timeout(Some(TIMEOUT))?;
    tcp.set_write_timeout(Some(TIMEOUT))?;
    let tls = native_tls::TlsConnector::new().map_err(io::Error::other)?;
    let mut s = tls.connect(server, tcp).map_err(|e| io::Error::other(e.to_string()))?;
    let head = format!(
        "POST /dns-query HTTP/1.1\r\nHost: {server}\r\nContent-Type: application/dns-message\r\n\
         Accept: application/dns-message\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(&[head.as_bytes(), &body].concat())?;
    decode(&read_http_body(&mut s)?).ok_or_else(|| bad("no usable DNS answer"))
}

fn bad(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

fn read_http_body(s: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
            if head.split_whitespace().nth(1) != Some("200") {
                return Err(bad("DNS server returned an error"));
            }
            let len: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse().ok())
                .ok_or_else(|| bad("DNS answer has no length"))?;
            if buf.len() >= end + 4 + len {
                return Ok(buf[end + 4..end + 4 + len].to_vec());
            }
        }
        let n = s.read(&mut chunk)?;
        if n == 0 || buf.len() > 64 * 1024 {
            return Err(bad("incomplete DNS answer"));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// Builds an A query.
fn encode(host: &str) -> Option<Vec<u8>> {
    let mut q = vec![0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in host.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        q.push(label.len() as u8);
        q.extend(label.as_bytes());
    }
    q.extend([0, 0, 1, 0, 1]);
    (q.len() <= 271).then_some(q)
}

/// Returns the public A records and their lowest TTL.
fn decode(msg: &[u8]) -> Option<(Vec<Ipv4Addr>, u32)> {
    let u16_at = |p: usize| Some(u16::from_be_bytes(msg.get(p..p + 2)?.try_into().ok()?));
    if u16_at(2)? & 0x000f != 0 {
        return None; // error code
    }
    let mut pos = 12;
    for _ in 0..u16_at(4)? {
        pos = skip_name(msg, pos)? + 4;
    }
    let (mut ips, mut ttl) = (Vec::new(), u32::MAX);
    for _ in 0..u16_at(6)? {
        pos = skip_name(msg, pos)?;
        let kind = u16_at(pos)?;
        let record_ttl = u32::from_be_bytes(msg.get(pos + 4..pos + 8)?.try_into().ok()?);
        let len = u16_at(pos + 8)? as usize;
        let data = msg.get(pos + 10..pos + 10 + len)?;
        if let (1, Ok(a)) = (kind, <[u8; 4]>::try_from(data)) {
            let ip = Ipv4Addr::from(a);
            if !(ip.is_private() || ip.is_loopback() || ip.is_unspecified() || ip.is_link_local()) {
                ips.push(ip);
                ttl = ttl.min(record_ttl);
            }
        }
        pos += 10 + len;
    }
    (!ips.is_empty()).then_some((ips, ttl))
}

fn skip_name(msg: &[u8], mut pos: usize) -> Option<usize> {
    loop {
        match *msg.get(pos)? {
            0 => return Some(pos + 1),
            n if n & 0xc0 == 0xc0 => return Some(pos + 2),
            n => pos += 1 + n as usize,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn answer(records: &[(u16, &[u8])]) -> Vec<u8> {
        let mut m = encode("discord.com").unwrap();
        m[2] = 0x81;
        m[3] = 0x80;
        m[7] = records.len() as u8;
        for (kind, data) in records {
            m.extend([0xc0, 12]);
            m.extend(kind.to_be_bytes());
            m.extend([0, 1, 0, 0, 0, 200]);
            m.extend((data.len() as u16).to_be_bytes());
            m.extend(*data);
        }
        m
    }

    #[test]
    fn reads_a_records_and_skips_others() {
        let m = answer(&[(5, &[0xc0, 12]), (1, &[162, 159, 128, 233])]);
        assert_eq!(decode(&m), Some((vec![Ipv4Addr::new(162, 159, 128, 233)], 200)));
        for n in 0..m.len() {
            assert_eq!(decode(&m[..n]), None);
        }
    }

    #[test]
    fn rejects_private_addresses_and_bad_names() {
        assert_eq!(decode(&answer(&[(1, &[127, 0, 0, 1])])), None);
        assert!(encode("a..b").is_none());
        assert!(encode(&"x".repeat(64)).is_none());
    }

    #[test]
    fn answers_from_memory_while_it_looks_again() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn slow(_: &str) -> io::Result<Answer> {
            let n = ASKED.fetch_add(1, Ordering::SeqCst) as u8;
            std::thread::sleep(Duration::from_millis(if n == 0 { 0 } else { 200 }));
            Ok((vec![Ipv4Addr::new(9, 9, 9, n)], 60))
        }
        let dns = Resolver::default();
        let ask = || dns.resolve_with("Discord.com.", slow).unwrap()[0].octets()[3];
        assert_eq!((ask(), ask()), (0, 0));
        assert_eq!(ASKED.load(Ordering::SeqCst), 1);
        dns.lock().get_mut("discord.com").unwrap().expires = Instant::now();
        let start = Instant::now();
        assert_eq!((ask(), ask()), (0, 0)); // the old one, at once
        assert!(start.elapsed() < Duration::from_millis(100));
        while ask() == 0 {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(ASKED.load(Ordering::SeqCst), 2); // only one new lookup
    }

    #[test]
    fn reads_http_body_by_length() {
        let mut r: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcd";
        assert_eq!(read_http_body(&mut r).unwrap(), b"abc");
        let mut r: &[u8] = b"HTTP/1.1 403 No\r\nContent-Length: 0\r\n\r\n";
        assert!(read_http_body(&mut r).is_err());
    }
}
