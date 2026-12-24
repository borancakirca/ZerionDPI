#[cfg(any(windows, test))]
mod discord;
mod dns;
mod hosts;
mod net;
mod probe;
mod proxy;
mod tls;

use dns::Resolver;
use proxy::Proxy;
use std::net::TcpListener;
use std::process::ExitCode;
use std::sync::Arc;
use tls::Strategy;

const DEFAULT_PORT: u16 = 18650;

const HELP: &str = "\
ZerionDPI - sadece Discord için DPI aşımı

Kullanım: ZerionDPI [komut] [seçenekler]

Komutlar:
  (yok)            Discord'u ZerionDPI ile başlatır
  check            Bu bağlantıda hangi yöntemin çalıştığını gösterir
  serve            Yalnızca yerel proxy'yi çalıştırır, Discord'u başlatmaz

Seçenekler:
  --port N         Yerel port (varsayılan 18650)
  --method AD      Yöntemi elle seç: record, record-one-packet, record-multi,
                   record-disorder, tcp, tcp-disorder
  --verbose        Her bağlantıyı yaz
  --help, --version";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Command {
    Launch,
    Check,
    Serve,
}

#[derive(Debug, PartialEq)]
struct Options {
    command: Command,
    port: u16,
    method: Option<Strategy>,
    verbose: bool,
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut o = Options { command: Command::Launch, port: DEFAULT_PORT, method: None, verbose: false };
    let mut args = args;
    while let Some(a) = args.next() {
        match a.as_str() {
            "check" => o.command = Command::Check,
            "serve" => o.command = Command::Serve,
            "--verbose" => o.verbose = true,
            "--port" => {
                let v = args.next().and_then(|v| v.parse().ok()).filter(|&p| p != 0);
                o.port = v.ok_or("--port için 1-65535 arası bir sayı gerekli")?;
            }
            "--method" => {
                let v = args.next().and_then(|v| Strategy::parse(&v));
                o.method = Some(v.ok_or("--method için geçerli bir yöntem adı gerekli")?);
            }
            other => return Err(format!("Bilinmeyen seçenek: {other}")),
        }
    }
    Ok(o)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--version") {
        println!("ZerionDPI {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let options = match parse_args(args.into_iter()) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    let result = match options.command {
        Command::Check => check(),
        Command::Serve => serve(&options),
        Command::Launch => launch(&options),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("\nHata: {e}");
            if options.command == Command::Launch {
                // Started by double click: keep the window open to be read.
                eprintln!("Kapatmak için Enter'a bas.");
                let _ = std::io::stdin().read_line(&mut String::new());
            }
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
    let direct_ok = reports[0].passed() == probe::HOSTS.len();
    println!();
    if direct_ok {
        println!("Bu bağlantıda isim engeli görünmüyor.");
    }
    match probe::best(&reports[1..]) {
        Some(r) => {
            println!("Seçilecek yöntem: {} ({}/{})", r.strategy.name(), r.passed(), probe::HOSTS.len());
            Ok(())
        }
        None => Err("Hiçbir yöntem çalışmadı.".into()),
    }
}

/// Picks a method and starts listening.
fn start_proxy(o: &Options) -> Result<Arc<Proxy>, String> {
    // Loopback only: other devices on the network can not reach it.
    let listener = TcpListener::bind(("127.0.0.1", o.port)).map_err(|e| {
        format!("{} portu açılamadı ({e}). ZerionDPI zaten çalışıyor olabilir; değilse --port ile başka port seç.", o.port)
    })?;
    let dns = Resolver::default();
    let method = match o.method {
        Some(m) => m,
        None => {
            println!("Bağlantı test ediliyor...");
            let reports = probe::run(&dns, &Strategy::BYPASS);
            let best = probe::best(&reports).ok_or(
                "Discord'a hiçbir yöntemle ulaşılamadı. İnternet bağlantını kontrol et, ayrıntı için: ZerionDPI check",
            )?;
            println!(
                "Yöntem: {} ({}/{} sunucu açık)",
                best.strategy.name(),
                best.passed(),
                probe::HOSTS.len()
            );
            best.strategy
        }
    };
    let lookup = move |host: &str, port| net::discord_addrs(&dns, host, port);
    let proxy = Proxy::new(Box::new(lookup), method, o.verbose);
    let server = proxy.clone();
    std::thread::spawn(move || server.serve(listener));
    Ok(proxy)
}

fn serve(o: &Options) -> Result<(), String> {
    let _proxy = start_proxy(o)?;
    println!("Yerel proxy hazır: 127.0.0.1:{}  (durdurmak için Ctrl+C)", o.port);
    loop {
        std::thread::park();
    }
}

#[cfg(windows)]
fn launch(o: &Options) -> Result<(), String> {
    use std::thread::sleep;
    use std::time::Duration;

    const POLL: Duration = Duration::from_secs(5);
    // Discord disappears for a moment while it updates itself.
    const GONE_POLLS: u32 = 4;
    const HINT_POLLS: u32 = 12;

    let local = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA bulunamadı")?;
    let app =
        discord::find(local.as_ref()).ok_or("Discord bulunamadı. Önce Discord masaüstü uygulamasını kur.")?;
    let proxy = start_proxy(o)?;
    if app.is_running() {
        println!("Açık olan Discord yeniden başlatılıyor...");
        app.stop().map_err(|e| e.to_string())?;
    }
    app.start(o.port).map_err(|e| format!("Discord başlatılamadı: {e}"))?;
    println!("Discord başlatıldı. Discord açıkken bu pencereyi kapatma, küçültebilirsin.");

    let (mut gone, mut polls) = (0, 0);
    while gone < GONE_POLLS {
        sleep(POLL);
        polls += 1;
        gone = if app.is_running() { 0 } else { gone + 1 };
        if polls == HINT_POLLS && gone == 0 && !proxy.app_seen() {
            println!("Discord henüz ZerionDPI üzerinden bağlanmadı. Açılmadıysa bu pencereyi kapatıp ZerionDPI'ı yeniden çalıştır.");
        }
    }
    println!("Discord kapandı, ZerionDPI da kapanıyor.");
    Ok(())
}

#[cfg(not(windows))]
fn launch(_: &Options) -> Result<(), String> {
    Err("Discord'u başlatma yalnızca Windows'ta var. Burada 'check' ve 'serve' kullanılabilir.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<Options, String> {
        parse_args(s.split_whitespace().map(String::from))
    }

    #[test]
    fn parses_arguments() {
        let o = parse("serve --port 9000 --method tcp --verbose").unwrap();
        assert_eq!(
            o,
            Options { command: Command::Serve, port: 9000, method: Some(Strategy::Tcp), verbose: true }
        );
        assert_eq!(parse("").unwrap().command, Command::Launch);
        for bad in ["--port", "--port 0", "--port 70000", "--method direct", "--nope"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
