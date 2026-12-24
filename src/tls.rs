//! Finds the server name inside a TLS ClientHello and splits the hello so that
//! the name never appears whole in one TLS record or one TCP packet.

use std::io::{self, Read};
use std::ops::Range;

const HEADER: usize = 5;
const HANDSHAKE: u8 = 0x16;
const MAX_RECORD: usize = 16 * 1024 + 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    /// Two TLS records, each in its own TCP packet.
    Record,
    /// Two TLS records in one TCP packet.
    RecordOnePacket,
    /// Four TLS records; the name itself is cut in the middle too.
    RecordMulti,
    /// Like `Record`, but the first packet expires on the way and is resent
    /// by the OS, so the DPI box sees the pieces out of order.
    RecordDisorder,
    /// One TLS record cut into two TCP packets.
    Tcp,
    /// Like `Tcp`, out of order.
    TcpDisorder,
    /// Unmodified. Only used to show whether the block is active.
    Direct,
}

impl Strategy {
    /// Bypass methods, in order of preference.
    pub const BYPASS: [Strategy; 6] = [
        Strategy::Record,
        Strategy::RecordOnePacket,
        Strategy::RecordMulti,
        Strategy::RecordDisorder,
        Strategy::Tcp,
        Strategy::TcpDisorder,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Strategy::Record => "record",
            Strategy::RecordOnePacket => "record-one-packet",
            Strategy::RecordMulti => "record-multi",
            Strategy::RecordDisorder => "record-disorder",
            Strategy::Tcp => "tcp",
            Strategy::TcpDisorder => "tcp-disorder",
            Strategy::Direct => "direct",
        }
    }

    pub fn parse(name: &str) -> Option<Strategy> {
        Self::BYPASS.into_iter().find(|s| s.name() == name)
    }
}

/// One TCP write.
#[derive(Debug, PartialEq, Eq)]
pub struct Packet {
    pub bytes: Vec<u8>,
    /// Send with TTL 1 so that it is lost before reaching the server.
    pub expires: bool,
}

/// Reads the client's first TLS record. If the client is not speaking TLS,
/// returns whatever arrived first.
pub fn read_first_record(stream: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    loop {
        if is_complete(&buf) {
            return Ok(buf);
        }
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(buf);
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// True once `buf` holds a whole record, or can not be a TLS handshake.
pub fn is_complete(buf: &[u8]) -> bool {
    match buf.first() {
        None => false,
        Some(&b) if b != HANDSHAKE => true,
        _ if buf.len() < HEADER => false,
        _ => {
            let len = record_len(buf);
            len > MAX_RECORD || buf.len() >= HEADER + len
        }
    }
}

fn record_len(buf: &[u8]) -> usize {
    u16::from_be_bytes([buf[3], buf[4]]) as usize
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl Cursor<'_> {
    fn uint(&mut self, bytes: usize) -> Option<usize> {
        let part = self.buf.get(self.pos..self.pos + bytes)?;
        self.pos += bytes;
        Some(part.iter().fold(0, |acc, &b| acc << 8 | b as usize))
    }

    fn skip(&mut self, n: usize) -> Option<()> {
        self.pos = self.pos.checked_add(n).filter(|&p| p <= self.buf.len())?;
        Some(())
    }
}

/// Byte range of the server name within `hello` (record header included).
pub fn find_sni(hello: &[u8]) -> Option<Range<usize>> {
    if hello.len() < HEADER || hello[0] != HANDSHAKE {
        return None;
    }
    let end = HEADER + record_len(hello);
    let mut c = Cursor { buf: hello.get(..end)?, pos: HEADER };
    if c.uint(1)? != 1 {
        return None; // not a ClientHello
    }
    c.skip(3 + 2 + 32)?; // length, version, random
    for len_bytes in [1, 2, 1] {
        // session id, cipher suites, compression methods
        let n = c.uint(len_bytes)?;
        c.skip(n)?;
    }
    c.skip(2)?; // extensions length
    loop {
        let kind = c.uint(2)?;
        let len = c.uint(2)?;
        if kind == 0 {
            c.skip(2)?; // list length
            if c.uint(1)? != 0 {
                return None;
            }
            let n = c.uint(2)?;
            let start = c.pos;
            c.skip(n)?;
            return (n > 1).then_some(start..start + n);
        }
        c.skip(len)?;
    }
}

/// Turns a ClientHello into the TCP writes that `strategy` calls for.
/// Data without a server name is returned unchanged.
pub fn split(hello: &[u8], strategy: Strategy) -> Vec<Packet> {
    let whole = || vec![Packet { bytes: hello.to_vec(), expires: false }];
    let Some(sni) = find_sni(hello) else { return whole() };
    let first = sni.start + 1;
    let middle = sni.start + sni.len().div_ceil(2);

    let mut parts: Vec<Vec<u8>> = match strategy {
        Strategy::Direct => return whole(),
        Strategy::Tcp | Strategy::TcpDisorder => {
            vec![hello[..first].to_vec(), hello[first..].to_vec()]
        }
        Strategy::RecordMulti => {
            let mut cuts = vec![first, middle, sni.end];
            cuts.dedup();
            records(hello, &cuts)
        }
        _ => records(hello, &[first]),
    };
    if strategy == Strategy::RecordOnePacket {
        parts = vec![parts.concat()];
    }
    let disorder = matches!(strategy, Strategy::RecordDisorder | Strategy::TcpDisorder);
    parts.into_iter().enumerate().map(|(i, bytes)| Packet { bytes, expires: disorder && i == 0 }).collect()
}

/// Re-frames the first record as several, cutting at the given offsets.
/// Anything after the first record stays attached to the last part.
fn records(hello: &[u8], cuts: &[usize]) -> Vec<Vec<u8>> {
    let end = HEADER + record_len(hello);
    let mut out = Vec::new();
    let mut from = HEADER;
    for &to in cuts.iter().chain([&end]) {
        if to <= from {
            continue;
        }
        let mut rec = hello[..3].to_vec();
        rec.extend_from_slice(&((to - from) as u16).to_be_bytes());
        rec.extend_from_slice(&hello[from..to]);
        out.push(rec);
        from = to;
    }
    if let Some(last) = out.last_mut() {
        last.extend_from_slice(&hello[end..]);
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A minimal but well-formed ClientHello.
    pub fn client_hello(name: &str) -> Vec<u8> {
        let n = name.len() as u16;
        let mut ext = vec![0x00, 0x2b, 0, 3, 2, 3, 4]; // some other extension first
        ext.extend([0, 0]);
        ext.extend((n + 5).to_be_bytes());
        ext.extend((n + 3).to_be_bytes());
        ext.push(0);
        ext.extend(n.to_be_bytes());
        ext.extend(name.as_bytes());
        ext.extend([0x00, 0x17, 0, 0]); // and one after it

        let mut body = vec![3, 3];
        body.extend([7u8; 32]);
        body.push(32);
        body.extend([9u8; 32]);
        body.extend([0, 2, 0x13, 0x01, 1, 0]);
        body.extend((ext.len() as u16).to_be_bytes());
        body.extend(ext);

        let mut msg = vec![1, 0];
        msg.extend((body.len() as u16).to_be_bytes());
        msg.extend(body);
        let mut rec = vec![HANDSHAKE, 3, 1];
        rec.extend((msg.len() as u16).to_be_bytes());
        rec.extend(msg);
        rec
    }

    /// Joins the payloads of consecutive records, as a server does.
    pub fn payload(mut bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        while !bytes.is_empty() {
            let len = record_len(bytes);
            out.extend_from_slice(&bytes[HEADER..HEADER + len]);
            bytes = &bytes[HEADER + len..];
        }
        out
    }

    fn contains(hay: &[u8], needle: &str) -> bool {
        hay.windows(needle.len()).any(|w| w == needle.as_bytes())
    }

    #[test]
    fn finds_the_server_name() {
        let h = client_hello("gateway.discord.gg");
        assert_eq!(&h[find_sni(&h).unwrap()], b"gateway.discord.gg");
    }

    #[test]
    fn malformed_input_never_panics() {
        let h = client_hello("discord.com");
        for n in 0..h.len() {
            assert_eq!(find_sni(&h[..n]), None);
            split(&h[..n], Strategy::RecordMulti);
        }
        for i in 0..h.len() {
            for v in [0, 1, 0x7f, 0xff] {
                let mut bad = h.clone();
                bad[i] = v;
                for s in Strategy::BYPASS {
                    split(&bad, s);
                }
            }
        }
    }

    #[test]
    fn every_method_preserves_the_handshake() {
        let h = client_hello("discord.com");
        for s in Strategy::BYPASS {
            let sent: Vec<u8> = split(&h, s).into_iter().flat_map(|p| p.bytes).collect();
            assert_eq!(payload(&sent), payload(&h), "{}", s.name());
        }
    }

    #[test]
    fn the_name_is_never_whole() {
        let h = client_hello("discord.com");
        for s in Strategy::BYPASS {
            for p in split(&h, s) {
                assert!(!contains(&p.bytes, "discord.com"), "{}", s.name());
            }
        }
        assert!(contains(&split(&h, Strategy::Direct)[0].bytes, "discord.com"));
    }

    #[test]
    fn bytes_after_the_first_record_are_kept() {
        let mut h = client_hello("discord.com");
        h.extend(b"tail");
        for s in Strategy::BYPASS {
            let sent: Vec<u8> = split(&h, s).into_iter().flat_map(|p| p.bytes).collect();
            assert!(sent.ends_with(b"tail"));
        }
    }

    #[test]
    fn reads_a_hello_that_arrives_in_pieces() {
        struct Drip(Vec<u8>);
        impl Read for Drip {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = self.0.len().min(7);
                buf[..n].copy_from_slice(&self.0[..n]);
                self.0.drain(..n);
                Ok(n)
            }
        }
        let h = client_hello("discord.com");
        assert_eq!(read_first_record(&mut Drip(h.clone())).unwrap(), h);
    }
}
