//! The local HTTPS (CONNECT) proxy that only Discord and Roblox are told about.

use crate::hosts::{is_ours, is_roblox};
use crate::tls::{self, Strategy};
use crate::{log, net, say, text, updates};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const HELLO_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_REQUEST: usize = 16 * 1024;

/// When Roblox last connected through us; tells whether a running one does.
static ROBLOX_USED: Mutex<Option<Instant>> = Mutex::new(None);

pub fn roblox_used() -> Option<Instant> {
    *ROBLOX_USED.lock().unwrap_or_else(|e| e.into_inner())
}

type Lookup = dyn Fn(&str, u16) -> io::Result<Vec<SocketAddr>> + Send + Sync;

pub struct Proxy {
    lookup: Box<Lookup>,
    preferred: Strategy,
    /// Methods that worked for hosts where the preferred one did not.
    learned: Mutex<HashMap<String, Strategy>>,
    stopped: AtomicBool,
    verbose: bool,
}

impl Proxy {
    pub fn new(lookup: Box<Lookup>, preferred: Strategy, verbose: bool) -> Arc<Self> {
        Arc::new(Proxy {
            lookup,
            preferred,
            learned: Mutex::default(),
            stopped: AtomicBool::new(false),
            verbose,
        })
    }

    /// Makes `serve` return after the next incoming connection.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }

    pub fn serve(self: Arc<Self>, listener: TcpListener) {
        for client in listener.incoming() {
            if self.stopped.load(Ordering::SeqCst) {
                return;
            }
            match client {
                Ok(client) => {
                    let proxy = self.clone();
                    let spawned = thread::Builder::new().stack_size(256 * 1024).spawn(move || {
                        if let Err(e) = proxy.handle(client) {
                            proxy.log(&text!("Bağlantı kapandı: {e}", "Connection closed: {e}"));
                        }
                    });
                    if let Err(e) = spawned {
                        say!("Yeni bağlantı açılamadı: {e}", "No new connection could be opened: {e}");
                    }
                }
                Err(_) => thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    fn log(&self, msg: &str) {
        if self.verbose {
            log!("{msg}");
        }
    }

    fn handle(&self, mut client: TcpStream) -> io::Result<()> {
        client.set_nodelay(true)?;
        client.set_read_timeout(Some(REQUEST_TIMEOUT))?;
        let request = read_request(&mut client)?;
        let Some((host, port)) = connect_target(&request) else {
            return updates::handle(client, &request, |host| self.open_tls(host));
        };

        if !is_ours(&host) {
            // Embeds, fonts and so on: passed through untouched.
            let addrs: io::Result<Vec<_>> = (host.as_str(), port).to_socket_addrs().map(Iterator::collect);
            let server = match addrs.and_then(|a| net::connect(&a)) {
                Ok(s) => s,
                Err(e) => return refuse(&mut client, e),
            };
            client.write_all(ESTABLISHED)?;
            self.log(&text!(
                "{host} bağlandı (engelli değil, dokunulmadı)",
                "{host} connected (not blocked, left alone)"
            ));
            return relay(client, server);
        }

        if is_roblox(&host) {
            *ROBLOX_USED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
        let addrs = match (self.lookup)(&host, port) {
            Ok(a) => a,
            Err(e) => return refuse(&mut client, e),
        };
        client.write_all(ESTABLISHED)?;
        let hello = tls::read_first_record(&mut client)?;
        if hello.is_empty() {
            return Ok(());
        }
        let (server, answer, used) = self.open(&host, &addrs, &hello)?;
        let name = used.name();
        self.log(&text!("{host} bağlandı (yöntem: {name})", "{host} connected (method: {name})"));
        client.write_all(&answer)?;
        relay(client, server)
    }

    /// Every method, starting with the one most likely to work for `host`.
    fn methods(&self, host: &str) -> impl Iterator<Item = Strategy> {
        let first = self.learned.lock().unwrap().get(host).copied().unwrap_or(self.preferred);
        std::iter::once(first).chain(Strategy::BYPASS.into_iter().filter(move |&s| s != first))
    }

    fn remember(&self, host: &str, strategy: Strategy) {
        self.learned.lock().unwrap().insert(host.to_owned(), strategy);
    }

    /// Our own connection to a Discord server, for update requests.
    fn open_tls(&self, host: &str) -> io::Result<updates::Upstream> {
        let addrs = (self.lookup)(host, 443)?;
        let mut last = io::Error::other("no method");
        for (i, strategy) in self.methods(host).enumerate() {
            match net::connect_tls(host, &addrs, strategy, HELLO_TIMEOUT) {
                Ok(s) => {
                    if i > 0 {
                        self.remember(host, strategy);
                    }
                    return Ok(s);
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Tries methods until the server answers the hello. The client has seen
    /// nothing yet, so a failed attempt costs time but not the connection.
    fn open(
        &self,
        host: &str,
        addrs: &[SocketAddr],
        hello: &[u8],
    ) -> io::Result<(TcpStream, Vec<u8>, Strategy)> {
        let mut last = io::Error::other("no method");
        for (i, strategy) in self.methods(host).enumerate() {
            // If the server can not even be reached, no method will help.
            let server = net::connect(addrs)?;
            match exchange_hello(server, hello, strategy) {
                Ok((server, answer)) => {
                    if i > 0 {
                        self.remember(host, strategy);
                    }
                    return Ok((server, answer, strategy));
                }
                Err(e) => {
                    let name = strategy.name();
                    self.log(&text!(
                        "{host}: {name} yöntemi tutmadı ({e}), sıradaki deneniyor",
                        "{host}: method {name} failed ({e}), trying the next"
                    ));
                    last = e;
                }
            }
        }
        Err(last)
    }
}

const ESTABLISHED: &[u8] = b"HTTP/1.1 200 Connection Established\r\n\r\n";

fn refuse(client: &mut TcpStream, e: io::Error) -> io::Result<()> {
    client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
    Err(e)
}

fn exchange_hello(
    mut server: TcpStream,
    hello: &[u8],
    strategy: Strategy,
) -> io::Result<(TcpStream, Vec<u8>)> {
    server.set_read_timeout(Some(HELLO_TIMEOUT))?;
    net::send_hello(&mut server, hello, strategy)?;
    let mut answer = vec![0u8; 16 * 1024];
    let n = server.read(&mut answer)?;
    answer.truncate(n);
    match answer.first() {
        None => Err(io::ErrorKind::UnexpectedEof.into()),
        // A TLS alert instead of a ServerHello.
        Some(0x15) => Err(io::Error::other("TLS alert")),
        Some(_) => Ok((server, answer)),
    }
}

fn read_request(client: &mut TcpStream) -> io::Result<String> {
    // Byte by byte, so nothing after the request is swallowed.
    let mut buf = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        if buf.len() >= MAX_REQUEST || client.read(&mut byte)? == 0 {
            return Err(io::Error::other("bad request"));
        }
        buf.push(byte[0]);
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn connect_target(request: &str) -> Option<(String, u16)> {
    let mut words = request.lines().next()?.split_whitespace();
    if words.next()? != "CONNECT" {
        return None;
    }
    let (host, port) = words.next()?.rsplit_once(':')?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    (!host.is_empty()).then_some((host.to_owned(), port.parse().ok()?))
}

fn relay(client: TcpStream, server: TcpStream) -> io::Result<()> {
    client.set_read_timeout(None)?;
    server.set_read_timeout(None)?;
    let (client_r, server_w) = (client.try_clone()?, server.try_clone()?);
    let upload = thread::Builder::new().stack_size(256 * 1024).spawn(move || pump(client_r, server_w))?;
    pump(server, client);
    let _ = upload.join();
    Ok(())
}

fn pump(mut from: TcpStream, mut to: TcpStream) {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match from.read(&mut buf) {
            Ok(0) => {
                let _ = to.shutdown(Shutdown::Write);
                return;
            }
            Ok(n) if to.write_all(&buf[..n]).is_ok() => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            _ => {
                let _ = from.shutdown(Shutdown::Both);
                let _ = to.shutdown(Shutdown::Both);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tls::tests::{client_hello, payload};
    use std::sync::atomic::AtomicUsize;

    /// Stands in for the ISP and Discord: drops the connection when the first
    /// record holds the whole name (or always, for the first `drop_first`
    /// connections), otherwise answers and echoes.
    fn fake_discord(drop_first: usize) -> (SocketAddr, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        thread::spawn(move || {
            for s in listener.incoming() {
                let mut s = s.unwrap();
                let nth = seen.fetch_add(1, Ordering::SeqCst);
                thread::spawn(move || {
                    let want = payload(&client_hello("discord.com"));
                    let mut got = Vec::new();
                    let mut joined: Vec<u8> = Vec::new();
                    while joined.len() < want.len() {
                        let mut head = [0u8; 5];
                        s.read_exact(&mut head).unwrap();
                        let mut body = vec![0; u16::from_be_bytes([head[3], head[4]]) as usize];
                        s.read_exact(&mut body).unwrap();
                        joined.extend(&body);
                        got.push(body);
                    }
                    assert_eq!(joined, want);
                    if nth < drop_first || got[0].windows(11).any(|w| w == b"discord.com") {
                        return;
                    }
                    s.write_all(b"\x16hello").unwrap();
                    let mut buf = [0u8; 64];
                    while let Ok(n @ 1..) = s.read(&mut buf) {
                        s.write_all(&buf[..n]).unwrap();
                    }
                });
            }
        });
        (addr, count)
    }

    fn start(target: SocketAddr, preferred: Strategy) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let proxy = Proxy::new(Box::new(move |_, _| Ok(vec![target])), preferred, false);
        thread::spawn(move || proxy.serve(listener));
        addr
    }

    fn talk(proxy: SocketAddr) {
        let mut c = TcpStream::connect(proxy).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        c.write_all(b"CONNECT discord.com:443 HTTP/1.1\r\nHost: discord.com:443\r\n\r\n").unwrap();
        let mut ok = vec![0; ESTABLISHED.len()];
        c.read_exact(&mut ok).unwrap();
        assert_eq!(ok, ESTABLISHED);
        c.write_all(&client_hello("discord.com")).unwrap();
        let mut answer = [0u8; 6];
        c.read_exact(&mut answer).unwrap();
        assert_eq!(&answer, b"\x16hello");
        c.write_all(b"ping").unwrap();
        let mut echo = [0u8; 4];
        c.read_exact(&mut echo).unwrap();
        assert_eq!(&echo, b"ping");
    }

    #[test]
    fn gets_past_a_name_filter() {
        let (server, count) = fake_discord(0);
        talk(start(server, Strategy::Record));
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn retries_with_another_method_and_remembers_it() {
        let (server, count) = fake_discord(1);
        let proxy = start(server, Strategy::Record);
        talk(proxy);
        assert_eq!(count.load(Ordering::SeqCst), 2);
        talk(proxy);
        assert_eq!(count.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn refuses_requests_that_are_not_for_updates() {
        let mut c = TcpStream::connect(start("127.0.0.1:1".parse().unwrap(), Strategy::Record)).unwrap();
        c.write_all(b"GET http://discord.com/ HTTP/1.1\r\n\r\n").unwrap();
        let mut answer = String::new();
        c.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 404"));
    }

    #[test]
    fn parses_targets() {
        let t = |s: &str| connect_target(s);
        assert_eq!(t("CONNECT a.b:8443 HTTP/1.1\r\n"), Some(("a.b".into(), 8443)));
        assert_eq!(t("CONNECT [::1]:443 HTTP/1.1\r\n"), Some(("::1".into(), 443)));
        assert_eq!(t("CONNECT a.b HTTP/1.1\r\n"), None);
        assert_eq!(t("CONNECT a.b:99999 HTTP/1.1\r\n"), None);
    }
}
