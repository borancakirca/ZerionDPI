//! Turns the bypass on and off.

use crate::dns::Resolver;
use crate::lang::tr;
use crate::proxy::Proxy;
use crate::tls::Strategy;
use crate::{net, probe, say};
use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

pub const DEFAULT_PORT: u16 = 18650;

const WARM: [&str; 3] = ["media.discordapp.net", "images-ext-1.discordapp.net", "discordapp.com"];

pub struct Engine {
    proxy: Arc<Proxy>,
    addr: SocketAddr,
    method: Strategy,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// Finds a method that opens `servers` here (unless one is given) and
    /// starts accepting connections on `listener`.
    pub fn start(
        listener: TcpListener,
        servers: &'static [&'static str],
        method: Option<Strategy>,
        verbose: bool,
    ) -> Result<Engine, String> {
        let dns = Resolver::default();
        let method = match method {
            Some(m) => m,
            None => pick_method(&dns, servers)?,
        };
        // Discord asks for these as soon as it opens.
        for host in WARM {
            let dns = dns.clone();
            std::thread::spawn(move || dns.resolve(host));
        }
        let lookup = move |host: &str, port| net::discord_addrs(&dns, host, port);
        Self::serve(listener, method, Proxy::new(Box::new(lookup), method, verbose))
            .map_err(|e| e.to_string())
    }

    fn serve(listener: TcpListener, method: Strategy, proxy: Arc<Proxy>) -> io::Result<Engine> {
        let addr = listener.local_addr()?;
        let server = proxy.clone();
        let thread = std::thread::Builder::new().spawn(move || server.serve(listener))?;
        Ok(Engine { proxy, addr, method, thread: Some(thread) })
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// The method tried first for every connection.
    pub fn method(&self) -> Strategy {
        self.method
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.proxy.stop();
        // Wake the accept loop so that it notices and frees the port.
        if TcpStream::connect_timeout(&self.addr, Duration::from_secs(1)).is_ok() {
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

fn pick_method(dns: &Resolver, servers: &'static [&'static str]) -> Result<Strategy, String> {
    say!("Bağlantı test ediliyor...", "Testing the connection...");
    let reports = probe::run(dns, servers, &Strategy::BYPASS);
    let total = servers.len();
    for r in &reports {
        let (name, passed) = (r.strategy.name(), r.passed());
        say!("  {name:<18} {passed}/{total} sunucu açık", "  {name:<18} {passed}/{total} servers open");
    }
    let best = probe::best(&reports).ok_or(tr(
        "Sunuculara ulaşılamadı. İnternet bağlantını kontrol et.",
        "The servers can not be reached. Check your internet connection.",
    ))?;
    let name = best.strategy.name();
    say!("Seçilen yöntem: {name}", "Chosen method: {name}");
    Ok(best.strategy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn can_be_switched_off_and_on_again_on_the_same_port() {
        let mut addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        for _ in 0..3 {
            let listener = TcpListener::bind(addr).unwrap();
            let lookup = |_: &str, _| Err(io::Error::other("unused"));
            let method = Strategy::Record;
            let engine =
                Engine::serve(listener, method, Proxy::new(Box::new(lookup), method, false)).unwrap();
            addr = engine.addr;
            assert!(TcpStream::connect(addr).is_ok());
            drop(engine);
            assert!(TcpStream::connect(addr).is_err());
        }
    }
}
