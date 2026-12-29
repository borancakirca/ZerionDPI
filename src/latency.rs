//! Measures where delay comes from: the modem, the line or the servers.
//!
//! Voice and games do not pass through ZerionDPI, so it can not change their
//! ping; this shows which part of the way to look at.

use crate::dns::Resolver;
use crate::{net, text};
use std::collections::VecDeque;
use std::net::{Ipv4Addr, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const KEPT: usize = 60;
const TIMEOUT: Duration = Duration::from_millis(1500);
const INTERNET: Ipv4Addr = Ipv4Addr::new(1, 1, 1, 1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Modem,
    Internet,
    Discord,
    Roblox,
}

impl Target {
    pub const ALL: [Target; 4] = [Target::Modem, Target::Internet, Target::Discord, Target::Roblox];
}

/// The latest measurements of one target, in milliseconds; `None` was lost.
#[derive(Clone, Default)]
pub struct Samples(VecDeque<Option<f32>>);

impl Samples {
    fn push(&mut self, sample: Option<f32>) {
        if self.0.len() == KEPT {
            self.0.pop_front();
        }
        self.0.push_back(sample);
    }

    pub fn iter(&self) -> impl Iterator<Item = Option<f32>> + '_ {
        self.0.iter().copied()
    }

    fn answered(&self) -> impl Iterator<Item = f32> + '_ {
        self.iter().flatten()
    }

    pub fn last(&self) -> Option<f32> {
        self.0.back().copied().flatten()
    }

    pub fn average(&self) -> Option<f32> {
        let count = self.answered().count();
        (count > 0).then(|| self.answered().sum::<f32>() / count as f32)
    }

    /// How much one answer differs from the next, on average.
    pub fn jitter(&self) -> Option<f32> {
        let steps = self.answered().zip(self.answered().skip(1));
        let count = self.answered().count().checked_sub(1).filter(|&n| n > 0)?;
        Some(steps.map(|(a, b)| (a - b).abs()).sum::<f32>() / count as f32)
    }

    /// Percentage without an answer.
    pub fn loss(&self) -> u32 {
        let lost = self.iter().filter(Option::is_none).count();
        (lost * 100 / self.0.len().max(1)) as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    Unknown,
    Good,
    Poor,
}

/// What the measurements mean, and what helps.
pub fn verdict(all: &[Samples; 4]) -> (Grade, String) {
    const ENOUGH: usize = 5;
    let [modem, internet, discord, roblox] = all;
    if internet.0.len() < ENOUGH {
        return (
            Grade::Unknown,
            text!("Ölçülüyor, 10 saniye kadar sürer...", "Measuring, about 10 seconds..."),
        );
    }
    // Some networks drop every ping; connections to the servers tell enough.
    let line = [internet, discord, roblox].into_iter().find(|s| s.average().is_some());
    let Some((line, average)) = line.and_then(|s| Some((s, s.average()?))) else {
        return (Grade::Poor, text!("İnternete ulaşılamıyor.", "The internet can not be reached."));
    };
    let jitter = line.jitter().unwrap_or_default();
    // Many modems never answer; that alone says nothing.
    if let Some(own) = modem.average() {
        let shaky = modem.jitter().unwrap_or_default() > 8.0 || own > 15.0 || modem.loss() >= 5;
        if shaky && modem.answered().count() >= ENOUGH {
            let advice = text!(
                "Gecikme bilgisayarınla modem arasında başlıyor. Kablo kullan, 5 GHz Wi-Fi'a geç veya modeme yaklaş.",
                "The delay starts between your computer and the modem. Use a cable, 5 GHz Wi-Fi, or move closer."
            );
            return (Grade::Poor, advice);
        }
    }
    let loss = line.loss();
    if loss >= 5 {
        let advice = text!(
            "Hattında kayıp var (%{loss}). Modemi yeniden başlat; sürerse internet sağlayıcını ara.",
            "Your line loses data ({loss}%). Restart the modem; if it goes on, call your provider."
        );
        return (Grade::Poor, advice);
    }
    if jitter > 15.0 {
        let advice = text!(
            "Hattının gecikmesi oynuyor. İndirmeleri durdur; Superbox gibi 4.5G modemi pencereye yaklaştır.",
            "The delay of your line varies. Pause downloads; put a mobile (4.5G) modem near a window."
        );
        return (Grade::Poor, advice);
    }
    if average > 80.0 {
        let advice = text!(
            "Hattının gecikmesi yüksek. İndirmeleri ve yayınları durdurup yeniden bak.",
            "The delay of your line is high. Pause downloads and streams, then look again."
        );
        return (Grade::Poor, advice);
    }
    (Grade::Good, text!("Hattın iyi görünüyor.", "Your line looks good."))
}

/// What is on the screen, and so what is worth measuring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Watch {
    Nothing,
    One(Target),
    All,
}

#[derive(Default)]
struct Shared {
    samples: Mutex<[Samples; 4]>,
    watch: Mutex<Option<Watch>>,
    woken: Condvar,
}

/// Measures in the background, and only while somebody is looking.
pub struct Monitor(Arc<Shared>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Monitor {
    /// `changed` is called from the background thread after each round.
    pub fn new(changed: impl Fn() + Send + 'static) -> Monitor {
        let shared = Arc::new(Shared::default());
        let own = shared.clone();
        std::thread::spawn(move || own.run(changed));
        Monitor(shared)
    }

    pub fn watch(&self, what: Watch) {
        let before = lock(&self.0.watch).replace(what);
        if before != Some(what) {
            self.0.woken.notify_all();
        }
    }

    pub fn samples(&self) -> [Samples; 4] {
        lock(&self.0.samples).clone()
    }
}

impl Shared {
    fn run(&self, changed: impl Fn()) {
        let dns = Resolver::default();
        loop {
            let what = {
                let idle = |w: &mut Option<Watch>| matches!(w, None | Some(Watch::Nothing));
                let guard = self.woken.wait_while(lock(&self.watch), idle);
                guard.unwrap_or_else(|e| e.into_inner()).unwrap_or(Watch::Nothing)
            };
            let started = Instant::now();
            let results = std::thread::scope(|s| {
                let jobs = Target::ALL.map(|t| {
                    let wanted = what == Watch::All || what == Watch::One(t);
                    let dns = &dns;
                    wanted.then(|| s.spawn(move || measure(dns, t)))
                });
                jobs.map(|job| job.map(|j| j.join().unwrap_or(None)))
            });
            for (samples, result) in lock(&self.samples).iter_mut().zip(results) {
                if let Some(result) = result {
                    samples.push(result.map(|t| t.as_secs_f32() * 1000.0));
                }
            }
            changed();
            let pause = Duration::from_secs(if what == Watch::All { 2 } else { 5 });
            let rest = pause.saturating_sub(started.elapsed());
            // Another page may want something else right away.
            let same = |w: &mut Option<Watch>| *w == Some(what);
            drop(self.woken.wait_timeout_while(lock(&self.watch), rest, same));
        }
    }
}

fn measure(dns: &Resolver, target: Target) -> Option<Duration> {
    match target {
        Target::Modem => echo(modem()?),
        Target::Internet => echo(INTERNET),
        Target::Discord => connect(dns, "gateway.discord.gg"),
        Target::Roblox => connect(dns, "www.roblox.com"),
    }
}

/// Opening a connection takes exactly one round trip. The block only looks at
/// what is sent after that.
fn connect(dns: &Resolver, host: &str) -> Option<Duration> {
    let address = *net::discord_addrs(dns, host, 443).ok()?.first()?;
    let start = Instant::now();
    TcpStream::connect_timeout(&address, TIMEOUT).ok()?;
    Some(start.elapsed())
}

#[cfg(windows)]
fn modem() -> Option<Ipv4Addr> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetBestRoute, MIB_IPFORWARDROW};
    // SAFETY: the row is plain data that the call fills in.
    let next = unsafe {
        let mut row: MIB_IPFORWARDROW = std::mem::zeroed();
        if GetBestRoute(u32::from_ne_bytes(INTERNET.octets()), 0, &mut row) != 0 {
            return None;
        }
        row.dwForwardNextHop
    };
    Some(Ipv4Addr::from(next.to_ne_bytes())).filter(|ip| ip.is_private())
}

/// An ordinary ping; Windows allows this one without admin rights.
#[cfg(windows)]
fn echo(to: Ipv4Addr) -> Option<Duration> {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY,
    };
    let data = [0x5au8; 32];
    // u64 elements keep the reply at the start aligned.
    let mut buffer = [0u64; 32];
    // SAFETY: the sizes given are those of the buffers, and the reply is read
    // only when the call says that there is one.
    unsafe {
        let handle = IcmpCreateFile();
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let start = Instant::now();
        let count = IcmpSendEcho(
            handle,
            u32::from_ne_bytes(to.octets()),
            data.as_ptr().cast(),
            data.len() as u16,
            std::ptr::null(),
            buffer.as_mut_ptr().cast(),
            std::mem::size_of_val(&buffer) as u32,
            TIMEOUT.as_millis() as u32,
        );
        let time = start.elapsed();
        IcmpCloseHandle(handle);
        let status = (*buffer.as_ptr().cast::<ICMP_ECHO_REPLY>()).Status;
        (count > 0 && status == 0).then_some(time)
    }
}

#[cfg(not(windows))]
fn modem() -> Option<Ipv4Addr> {
    None
}

#[cfg(not(windows))]
fn echo(_: Ipv4Addr) -> Option<Duration> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(values: &[f32]) -> Samples {
        let mut s = Samples::default();
        // Below zero stands for a lost one.
        values.iter().for_each(|&v| s.push((v >= 0.0).then_some(v)));
        s
    }

    #[test]
    fn sums_up_measurements() {
        let s = samples(&[10.0, 20.0, -1.0, 10.0]);
        assert_eq!((s.last(), s.loss()), (Some(10.0), 25));
        assert_eq!(s.jitter(), Some(10.0));
        assert!((s.average().unwrap() - 13.333).abs() < 0.01);
        let empty = Samples::default();
        assert_eq!((empty.last(), empty.average(), empty.jitter(), empty.loss()), (None, None, None, 0));
        assert_eq!(samples(&[1.0; 100]).iter().count(), KEPT);
    }

    #[cfg(windows)]
    #[test]
    fn pings_without_admin_rights() {
        assert!(echo(Ipv4Addr::LOCALHOST).unwrap() < TIMEOUT);
    }

    #[test]
    fn finds_the_part_that_is_slow() {
        let all = |modem: &[f32], internet: &[f32]| {
            verdict(&[samples(modem), samples(internet), Samples::default(), Samples::default()])
        };
        let good = [20.0; 10];
        assert_eq!(all(&[1.0; 3], &[20.0; 3]).0, Grade::Unknown);
        assert_eq!(all(&[1.0; 10], &good).0, Grade::Good);
        // A modem that never answers is not a problem.
        assert_eq!(all(&[-1.0; 10], &good).0, Grade::Good);
        assert!(all(&[2.0, 40.0, 3.0, 50.0, 2.0, 60.0], &good).1.contains("modem arasında"));
        assert!(all(&[1.0; 10], &[20.0, 60.0, 20.0, 60.0, 20.0, 60.0]).1.contains("oynuyor"));
        assert!(all(&[1.0; 10], &[20.0, -1.0, 20.0, 20.0, 20.0, 20.0]).1.contains("(%16)"));
        assert!(all(&[1.0; 10], &[150.0; 10]).1.contains("yüksek"));
        assert!(all(&[1.0; 10], &[-1.0; 10]).1.contains("ulaşılamıyor"));
        // Pings are dropped, but Discord answers.
        let lost = samples(&[-1.0; 10]);
        assert_eq!(verdict(&[lost.clone(), lost.clone(), samples(&good), lost]).0, Grade::Good);
    }
}
