//! Command line tool: diagnostics and the live activity window.

use std::net::TcpListener;
use std::process::ExitCode;
use zeriondpi::dns::Resolver;
use zeriondpi::engine::{Engine, DEFAULT_PORT};
use zeriondpi::tls::Strategy;
use zeriondpi::{log, probe};

const HELP: &str = "\
ZerionDPI komut satırı aracı

Kullanım: ZerionDPI-cli <komut> [seçenekler]

Komutlar:
  check            Bu bağlantıda hangi yöntemin çalıştığını gösterir
  log              ZerionDPI'ın yaptığı işlemleri canlı gösterir
  serve            Yalnızca yerel proxy'yi çalıştırır

serve seçenekleri:
  --port N         Yerel port (varsayılan 18650)
  --method AD      Yöntemi elle seç: record, record-one-packet, record-multi,
                   record-disorder, tcp, tcp-disorder
  --verbose        Her bağlantıyı yaz";

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Version,
    Check,
    Log,
    Serve { port: u16, method: Option<Strategy>, verbose: bool },
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let command = match args.next().as_deref() {
        None | Some("--help" | "-h") => return Ok(Command::Help),
        Some("--version") => return Ok(Command::Version),
        Some("check") => Command::Check,
        Some("log") => Command::Log,
        Some("serve") => {
            let (mut port, mut method, mut verbose) = (DEFAULT_PORT, None, false);
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--verbose" => verbose = true,
                    "--port" => {
                        let v = args.next().and_then(|v| v.parse().ok()).filter(|&p| p != 0);
                        port = v.ok_or("--port için 1-65535 arası bir sayı gerekli")?;
                    }
                    "--method" => {
                        let v = args.next().and_then(|v| Strategy::parse(&v));
                        method = Some(v.ok_or("--method için geçerli bir yöntem adı gerekli")?);
                    }
                    other => return Err(format!("Bilinmeyen seçenek: {other}")),
                }
            }
            return Ok(Command::Serve { port, method, verbose });
        }
        Some(other) => return Err(format!("Bilinmeyen komut: {other}")),
    };
    match args.next() {
        None => Ok(command),
        Some(extra) => Err(format!("Bilinmeyen seçenek: {extra}")),
    }
}

fn main() -> ExitCode {
    let result = match parse_args(std::env::args().skip(1)) {
        Err(e) => {
            eprintln!("{e}\n\n{HELP}");
            return ExitCode::from(2);
        }
        Ok(Command::Help) => {
            println!("{HELP}");
            Ok(())
        }
        Ok(Command::Version) => {
            println!("ZerionDPI {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Ok(Command::Check) => check(),
        Ok(Command::Log) => show_log(),
        Ok(Command::Serve { port, method, verbose }) => serve(port, method, verbose),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Hata: {e}");
            ExitCode::FAILURE
        }
    }
}

fn check() -> Result<(), String> {
    let mut methods = vec![Strategy::Direct];
    methods.extend(Strategy::BYPASS);
    let reports = probe::run(&Resolver::default(), &methods);
    for r in &reports {
        println!("{}", r.strategy.name());
        for (host, result) in probe::HOSTS.iter().zip(&r.results) {
            match result {
                Ok(t) => println!("  {host:<22} açık   {} ms", t.as_millis()),
                Err(e) => println!("  {host:<22} KAPALI ({e})"),
            }
        }
    }
    println!();
    if reports[0].passed() == probe::HOSTS.len() {
        println!("Bu bağlantıda isim engeli görünmüyor.");
    }
    let best = probe::best(&reports[1..]).ok_or("Hiçbir yöntem çalışmadı.")?;
    println!("Seçilecek yöntem: {} ({}/{})", best.strategy.name(), best.passed(), probe::HOSTS.len());
    Ok(())
}

fn show_log() -> Result<(), String> {
    let path = log::default_path().ok_or("LOCALAPPDATA bulunamadı")?;
    println!("ZerionDPI işlemleri (canlı). Bu pencereyi kapatman ZerionDPI'ı durdurmaz.\n");
    log::follow(&path).map_err(|e| e.to_string())
}

fn serve(port: u16, method: Option<Strategy>, verbose: bool) -> Result<(), String> {
    // Loopback only: other devices on the network can not reach it.
    let listener =
        TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("{port} portu açılamadı ({e})"))?;
    let _engine = Engine::start(listener, method, verbose)?;
    println!("Yerel proxy hazır: 127.0.0.1:{port}  (durdurmak için Ctrl+C)");
    loop {
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<Command, String> {
        parse_args(s.split_whitespace().map(String::from))
    }

    #[test]
    fn parses_arguments() {
        assert_eq!(
            parse("serve --port 9000 --method tcp --verbose"),
            Ok(Command::Serve { port: 9000, method: Some(Strategy::Tcp), verbose: true })
        );
        assert_eq!(parse(""), Ok(Command::Help));
        assert_eq!(parse("check"), Ok(Command::Check));
        for bad in
            ["serve --port", "serve --port 0", "serve --port 70000", "serve --method direct", "x", "log x"]
        {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
