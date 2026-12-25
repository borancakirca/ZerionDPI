//! Outgoing connections to Discord.

use crate::dns::Resolver;
use crate::tls::{self, Strategy};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_ADDRESSES: usize = 3;

pub fn discord_addrs(dns: &Resolver, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    Ok(dns.resolve(host)?.into_iter().map(|ip| SocketAddr::from((ip, port))).collect())
}

pub fn connect(addrs: &[SocketAddr]) -> io::Result<TcpStream> {
    let mut last = io::Error::other("no address");
    for addr in addrs.iter().take(MAX_ADDRESSES) {
        match TcpStream::connect_timeout(addr, CONNECT_TIMEOUT) {
            Ok(s) => {
                s.set_nodelay(true)?;
                return Ok(s);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

pub fn send_hello(stream: &mut TcpStream, hello: &[u8], strategy: Strategy) -> io::Result<()> {
    for packet in tls::split(hello, strategy) {
        if packet.expires {
            let ttl = stream.ttl()?;
            stream.set_ttl(1)?;
            let sent = stream.write_all(&packet.bytes);
            stream.set_ttl(ttl)?;
            sent?;
        } else {
            stream.write_all(&packet.bytes)?;
        }
    }
    Ok(())
}

/// A stream that applies `strategy` to the first record written to it.
/// Lets our own TLS client take the same path as Discord's.
#[derive(Debug)]
pub struct SplitStream {
    tcp: TcpStream,
    strategy: Strategy,
    pending: Option<Vec<u8>>,
}

impl SplitStream {
    fn new(tcp: TcpStream, strategy: Strategy) -> Self {
        SplitStream { tcp, strategy, pending: Some(Vec::new()) }
    }

    pub fn set_timeout(&self, timeout: Duration) -> io::Result<()> {
        self.tcp.set_read_timeout(Some(timeout))
    }
}

impl Read for SplitStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.tcp.read(buf)
    }
}

impl Write for SplitStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let Some(mut hello) = self.pending.take() else {
            return self.tcp.write(buf);
        };
        hello.extend_from_slice(buf);
        if tls::is_complete(&hello) {
            send_hello(&mut self.tcp, &hello, self.strategy)?;
        } else {
            self.pending = Some(hello);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

/// Opens a certificate-checked TLS connection to `host`.
pub fn connect_tls(
    host: &str,
    addrs: &[SocketAddr],
    strategy: Strategy,
    timeout: Duration,
) -> io::Result<native_tls::TlsStream<SplitStream>> {
    let tcp = connect(addrs)?;
    tcp.set_read_timeout(Some(timeout))?;
    tcp.set_write_timeout(Some(timeout))?;
    let tls = native_tls::TlsConnector::new().map_err(io::Error::other)?;
    tls.connect(host, SplitStream::new(tcp, strategy)).map_err(|e| io::Error::other(e.to_string()))
}
