//! Tests which bypass method works on this connection, using real,
//! certificate-checked HTTPS requests to Discord and Roblox.

use crate::dns::Resolver;
use crate::lang::tr;
use crate::tls::Strategy;
use crate::{net, text};
use std::io::{self, Read, Write};
use std::thread;
use std::time::{Duration, Instant};

pub const DISCORD: &[&str] =
    &["discord.com", "gateway.discord.gg", "cdn.discordapp.com", "updates.discord.com"];
pub const ROBLOX: &[&str] = &["www.roblox.com", "apis.roblox.com", "gamejoin.roblox.com"];
pub const ALL: &[&str] = &[
    "discord.com",
    "gateway.discord.gg",
    "cdn.discordapp.com",
    "updates.discord.com",
    "www.roblox.com",
    "apis.roblox.com",
    "gamejoin.roblox.com",
];
const TIMEOUT: Duration = Duration::from_secs(5);

pub struct Report {
    pub strategy: Strategy,
    pub hosts: &'static [&'static str],
    /// One result per entry of `hosts`.
    pub results: Vec<io::Result<Duration>>,
}

impl Report {
    pub fn passed(&self) -> usize {
        self.results.iter().filter(|r| r.is_ok()).count()
    }
}

/// Tests the given methods against every host, all at the same time.
pub fn run(dns: &Resolver, hosts: &'static [&'static str], strategies: &[Strategy]) -> Vec<Report> {
    thread::scope(|s| {
        // Look names up once so the methods do not race to fill the cache.
        let lookups: Vec<_> = hosts.iter().map(|&h| s.spawn(move || dns.resolve(h))).collect();
        for lookup in lookups {
            let _ = lookup.join();
        }
        let start = |st| hosts.iter().map(|&h| s.spawn(move || request(dns, h, st))).collect::<Vec<_>>();
        let jobs: Vec<_> = strategies.iter().map(|&st| (st, start(st))).collect();
        jobs.into_iter()
            .map(|(strategy, jobs)| Report {
                strategy,
                hosts,
                results: jobs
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

/// The results as text, for the command line and for problem reports.
/// `reports` starts with the one for `Strategy::Direct`.
pub fn describe(reports: &[Report]) -> String {
    let mut out = String::new();
    for r in reports {
        out += &format!("{}\n", r.strategy.name());
        for (host, result) in r.hosts.iter().zip(&r.results) {
            out += &match result {
                Ok(t) => format!("  {host:<22} {}   {} ms\n", tr("açık", "open"), t.as_millis()),
                Err(e) => format!("  {host:<22} {} ({e})\n", tr("KAPALI", "CLOSED")),
            };
        }
    }
    out += "\n";
    if reports.first().is_some_and(|r| r.passed() == r.hosts.len()) {
        out +=
            tr("Bu bağlantıda isim engeli görünmüyor.\n", "This connection does not seem to be blocked.\n");
    }
    out += &match best(reports.get(1..).unwrap_or_default()) {
        Some(b) => {
            let (name, passed, total) = (b.strategy.name(), b.passed(), b.hosts.len());
            text!("Seçilecek yöntem: {name} ({passed}/{total})", "Method to use: {name} ({passed}/{total})")
        }
        None => tr("Hiçbir yöntem çalışmadı.", "No method worked.").into(),
    };
    out
}

fn request(dns: &Resolver, host: &str, strategy: Strategy) -> io::Result<Duration> {
    let addrs = net::discord_addrs(dns, host, 443)?;
    let start = Instant::now();
    let mut s = net::connect_tls(host, &addrs, strategy, TIMEOUT)?;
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
        Report { strategy, hosts: DISCORD, results }
    }

    #[test]
    fn picks_most_hosts_then_preference_order() {
        let r = [report(Strategy::Record, 2), report(Strategy::RecordMulti, 4), report(Strategy::Tcp, 4)];
        assert_eq!(best(&r).unwrap().strategy, Strategy::RecordMulti);
        assert!(best(&[report(Strategy::Record, 0)]).is_none());
    }

    #[test]
    fn describes_the_block_and_the_choice() {
        let blocked = describe(&[report(Strategy::Direct, 0), report(Strategy::Record, 4)]);
        assert!(blocked.contains("discord.com            KAPALI (x)"));
        assert!(blocked.ends_with("\n\nSeçilecek yöntem: record (4/4)"));
        let open = describe(&[report(Strategy::Direct, 4), report(Strategy::Record, 0)]);
        assert!(open.ends_with("isim engeli görünmüyor.\nHiçbir yöntem çalışmadı."));
    }
}
