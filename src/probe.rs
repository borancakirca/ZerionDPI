//! Tests which bypass method works on this connection, using real,
//! certificate-checked HTTPS requests to Discord.

use crate::dns::Resolver;
use crate::net::{self, SplitStream};
use crate::tls::Strategy;
use std::io::{self, Read, Write};
use std::thread;
use std::time::{Duration, Instant};

pub const HOSTS: [&str; 4] =
    ["discord.com", "gateway.discord.gg", "cdn.discordapp.com", "updates.discord.com"];
const TIMEOUT: Duration = Duration::from_secs(5);

pub struct Report {
    pub strategy: Strategy,
    /// One result per entry of `HOSTS`.
    pub results: Vec<io::Result<Duration>>,
}

impl Report {
    pub fn passed(&self) -> usize {
        self.results.iter().filter(|r| r.is_ok()).count()
    }
}

/// Tests the given methods against every host, all at the same time.
pub fn run(dns: &Resolver, strategies: &[Strategy]) -> Vec<Report> {
    thread::scope(|s| {
        // Look names up once so the methods do not race to fill the cache.
        for lookup in HOSTS.map(|h| s.spawn(move || dns.resolve(h))) {
            let _ = lookup.join();
        }
        let jobs: Vec<_> =
            strategies.iter().map(|&st| (st, HOSTS.map(|h| s.spawn(move || request(dns, h, st))))).collect();
        jobs.into_iter()
            .map(|(strategy, hosts)| Report {
                strategy,
                results: hosts
                    .into_iter()
                    .map(|j| j.join().unwrap_or_else(|_| Err(io::Error::other("probe crashed"))))
                    .collect(),
            })
            .collect()
    })
}

/// The method that reaches the most hosts; ties go to the earlier one.
pub fn best(reports: &[Report]) -> Option<&Report> {
    reports.iter().rev().max_by_key(|r| r.passed()).filter(|r| r.passed() > 0)
}

fn request(dns: &Resolver, host: &str, strategy: Strategy) -> io::Result<Duration> {
    let addrs = net::discord_addrs(dns, host, 443)?;
    let start = Instant::now();
    let tcp = net::connect(&addrs)?;
    tcp.set_read_timeout(Some(TIMEOUT))?;
    tcp.set_write_timeout(Some(TIMEOUT))?;
    let tls = native_tls::TlsConnector::new().map_err(io::Error::other)?;
    let mut s =
        tls.connect(host, SplitStream::new(tcp, strategy)).map_err(|e| io::Error::other(e.to_string()))?;
    write!(s, "GET / HTTP/1.1\r\nHost: {host}\r\nUser-Agent: ZerionDPI\r\nConnection: close\r\n\r\n")?;
    let mut head = [0u8; 5];
    s.read_exact(&mut head)?;
    if &head != b"HTTP/" {
        return Err(io::Error::other("not an HTTP answer"));
    }
    Ok(start.elapsed())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(strategy: Strategy, ok: usize) -> Report {
        let results =
            (0..4).map(|i| if i < ok { Ok(Duration::ZERO) } else { Err(io::Error::other("x")) }).collect();
        Report { strategy, results }
    }

    #[test]
    fn picks_most_hosts_then_preference_order() {
        let r = [report(Strategy::Record, 2), report(Strategy::RecordMulti, 4), report(Strategy::Tcp, 4)];
        assert_eq!(best(&r).unwrap().strategy, Strategy::RecordMulti);
        assert!(best(&[report(Strategy::Record, 0)]).is_none());
    }
}
