//! Finds computers that share folders, the three ways they make themselves
//! known on a home network: by their Windows name (NetBIOS; Windows, Samba,
//! most NAS boxes), as a service (`_smb._tcp` over mDNS; NAS boxes, Macs,
//! Linux) and as a Windows computer (WS-Discovery). Only questions to
//! everyone on the local network and their answers: nothing is scanned, and
//! nothing leaves the network.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

const NETBIOS: u16 = 137;
const MDNS: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);
const WSD: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 3702);
/// How long to listen.
const LISTEN: Duration = Duration::from_millis(2500);

const NB: u16 = 0x20;
const NBSTAT: u16 = 0x21;
const PTR: u16 = 12;
const SRV: u16 = 33;
const A: u16 = 1;

/// A computer that shares folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Computer {
    /// What to open: its name, or its IP address when it has told none.
    pub name: String,
    pub ip: Ipv4Addr,
}

/// What is known about an IP address so far.
#[derive(Debug, Default, Clone)]
struct Seen {
    netbios: Option<String>,
    host: Option<String>,
    /// It said that it shares folders.
    files: bool,
}

/// Asks around and lists who answers, by name.
pub fn computers() -> Vec<Computer> {
    let mut seen: BTreeMap<Ipv4Addr, Seen> = BTreeMap::new();
    let Some((sock, own)) = socket() else {
        return Vec::new();
    };
    let start = Instant::now();
    let mut asked = 0;
    let mut buf = [0u8; 4096];
    while start.elapsed() < LISTEN {
        // Three times: these messages get lost.
        if asked < 3 && start.elapsed() >= Duration::from_millis(500) * asked {
            asked += 1;
            for to in broadcasts(own) {
                let _ = sock.send_to(&netbios_question(b"*", 0, NB), (to, NETBIOS));
            }
            let _ = sock.send_to(&dns_question("_smb._tcp.local", PTR), MDNS);
            let _ = sock.send_to(wsd_probe(asked).as_bytes(), WSD);
        }
        let Ok((n, SocketAddr::V4(from))) = sock.recv_from(&mut buf) else {
            continue;
        };
        let (ip, data) = (*from.ip(), &buf[..n]);
        if ip == own || ip.is_loopback() {
            continue;
        }
        let fresh = !seen.contains_key(&ip);
        match from.port() {
            NETBIOS => {
                if let Some(names) = netbios_names(data) {
                    let s = seen.entry(ip).or_default();
                    if let Some(name) = names {
                        s.netbios = Some(name);
                        s.files = true;
                    }
                    continue;
                }
                seen.entry(ip).or_default();
            }
            5353 => {
                let Some(records) = dns_records(data) else {
                    continue;
                };
                let s = seen.entry(ip).or_default();
                s.files = true;
                if let Some(h) = records.iter().find_map(|r| match r {
                    Record::Srv(h) => Some(h.clone()),
                    _ => None,
                }) {
                    s.host = Some(h);
                }
            }
            _ => {
                // Printers and cameras answer this one too.
                let text = String::from_utf8_lossy(data);
                if !text.contains("ProbeMatch") || !text.contains(":Computer") {
                    continue;
                }
                seen.entry(ip).or_default().files = true;
            }
        }
        if fresh {
            // Its Windows name, and whether it shares files.
            let _ = sock.send_to(&netbios_question(b"*", 0, NBSTAT), (ip, NETBIOS));
        }
    }
    list(seen)
}

fn list(seen: BTreeMap<Ipv4Addr, Seen>) -> Vec<Computer> {
    let mut out: Vec<Computer> = seen
        .into_iter()
        .filter(|(_, s)| s.files)
        .map(|(ip, s)| Computer {
            name: s.netbios.or(s.host).unwrap_or_else(|| ip.to_string()),
            ip,
        })
        .collect();
    out.sort_by_key(|c| c.name.to_lowercase());
    // One computer on two addresses (cable and Wi-Fi).
    out.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    out
}

/// Asks the network who `name` is, for names DNS doesn't know.
pub fn address_of(name: &str) -> Option<IpAddr> {
    let (sock, own) = socket()?;
    let short = name.strip_suffix(".local").unwrap_or(name);
    let host = format!("{short}.local");
    let netbios = (short.is_ascii() && short.len() <= 15).then(|| short.to_ascii_uppercase());
    let start = Instant::now();
    let mut asked = 0;
    let mut buf = [0u8; 4096];
    while start.elapsed() < Duration::from_millis(1600) {
        if asked < 3 && start.elapsed() >= Duration::from_millis(400) * asked {
            asked += 1;
            if let Some(n) = &netbios {
                for to in broadcasts(own) {
                    // 0x20: the name of its file sharing.
                    let _ = sock.send_to(&netbios_question(n.as_bytes(), 0x20, NB), (to, NETBIOS));
                }
            }
            let _ = sock.send_to(&dns_question(&host, A), MDNS);
        }
        let Ok((n, SocketAddr::V4(from))) = sock.recv_from(&mut buf) else {
            continue;
        };
        let ip = match from.port() {
            NETBIOS => netbios_address(&buf[..n]),
            5353 => dns_records(&buf[..n]).and_then(|r| {
                r.iter().find_map(|r| match r {
                    Record::A(h, ip) if h.eq_ignore_ascii_case(&host) => Some(*ip),
                    _ => None,
                })
            }),
            _ => None,
        };
        if let Some(ip) = ip {
            return Some(ip.into());
        }
    }
    None
}

/// A socket on this machine's address on the local network, and that address.
fn socket() -> Option<(UdpSocket, Ipv4Addr)> {
    // Connecting a UDP socket sends nothing; it only picks the way out.
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    probe.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let SocketAddr::V4(own) = probe.local_addr().ok()? else {
        return None;
    };
    let sock = UdpSocket::bind((*own.ip(), 0)).ok()?;
    sock.set_broadcast(true).ok()?;
    sock.set_multicast_ttl_v4(1).ok()?;
    sock.set_read_timeout(Some(Duration::from_millis(100)))
        .ok()?;
    Some((sock, *own.ip()))
}

/// Everyone, in both spellings home routers pass on.
fn broadcasts(own: Ipv4Addr) -> [Ipv4Addr; 2] {
    let [a, b, c, _] = own.octets();
    [Ipv4Addr::BROADCAST, Ipv4Addr::new(a, b, c, 255)]
}

/// A NetBIOS question (RFC 1002): `name` with its service byte `suffix`.
fn netbios_question(name: &[u8], suffix: u8, kind: u16) -> Vec<u8> {
    let mut full = [if name == b"*" { 0 } else { b' ' }; 16];
    let n = name.len().min(15);
    full[..n].copy_from_slice(&name[..n]);
    full[15] = suffix;
    // A name question goes to everyone (recursion desired + broadcast).
    let flags: u16 = if kind == NB { 0x0110 } else { 0 };
    let mut p = vec![0x53, 0x53];
    p.extend(flags.to_be_bytes());
    p.extend([0, 1, 0, 0, 0, 0, 0, 0, 32]);
    for b in full {
        p.extend([b'A' + (b >> 4), b'A' + (b & 15)]);
    }
    p.push(0);
    p.extend(kind.to_be_bytes());
    p.extend([0, 1]);
    p
}

fn be16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*d.get(at)?, *d.get(at + 1)?]))
}

/// The one answer in a NetBIOS reply: its type and data.
fn netbios_answer(d: &[u8]) -> Option<(u16, &[u8])> {
    let reply = be16(d, 2)? & 0x8000 != 0;
    if !reply || be16(d, 6)? == 0 {
        return None;
    }
    let (_, at) = dns_name(d, 12)?;
    let len = usize::from(be16(d, at + 8)?);
    Some((be16(d, at)?, d.get(at + 10..at + 10 + len)?))
}

/// The names in a status reply: `Some(Some(name))` for a computer that shares
/// files, `Some(None)` for one that doesn't, `None` for another message.
fn netbios_names(d: &[u8]) -> Option<Option<String>> {
    let (NBSTAT, data) = netbios_answer(d)? else {
        return None;
    };
    let count = usize::from(*data.first()?);
    Some(data[1..].chunks_exact(18).take(count).find_map(|e| {
        let group = e[16] & 0x80 != 0;
        let name = String::from_utf8_lossy(&e[..15]).trim().to_string();
        (e[15] == 0x20 && !group && !name.is_empty()).then_some(name)
    }))
}

/// The address in a name reply.
fn netbios_address(d: &[u8]) -> Option<Ipv4Addr> {
    let (NB, data) = netbios_answer(d)? else {
        return None;
    };
    let ip: [u8; 4] = data.get(2..6)?.try_into().ok()?;
    Some(ip.into())
}

/// A DNS question that asks for the answer to be sent straight back.
fn dns_question(name: &str, kind: u16) -> Vec<u8> {
    let mut p = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for l in name.split('.').filter(|l| !l.is_empty() && l.len() < 64) {
        p.push(l.len() as u8);
        p.extend(l.as_bytes());
    }
    p.push(0);
    p.extend(kind.to_be_bytes());
    p.extend([0x80, 1]);
    p
}

/// A name at `at` and where the message goes on after it.
fn dns_name(d: &[u8], mut at: usize) -> Option<(String, usize)> {
    let mut name = String::new();
    let mut end = None;
    // Each jump goes back, so a message can't lead in circles.
    let mut limit = at + 1;
    loop {
        let n = usize::from(*d.get(at)?);
        if n & 0xc0 == 0xc0 {
            let to = usize::from(be16(d, at)? & 0x3fff);
            end.get_or_insert(at + 2);
            if to >= limit {
                return None;
            }
            (at, limit) = (to, to);
        } else if n == 0 {
            return Some((name, end.unwrap_or(at + 1)));
        } else if n < 64 {
            if !name.is_empty() {
                name.push('.');
            }
            name.push_str(&String::from_utf8_lossy(d.get(at + 1..at + 1 + n)?));
            at += 1 + n;
        } else {
            return None;
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Record {
    /// A service's computer, "nas.local".
    Srv(String),
    A(String, Ipv4Addr),
}

/// The records of an mDNS reply that matter here. `None`: not a reply.
fn dns_records(d: &[u8]) -> Option<Vec<Record>> {
    if be16(d, 2)? & 0x8000 == 0 {
        return None;
    }
    let mut at = 12;
    for _ in 0..be16(d, 4)? {
        at = dns_name(d, at)?.1 + 4;
    }
    let count = u32::from(be16(d, 6)?) + u32::from(be16(d, 8)?) + u32::from(be16(d, 10)?);
    let mut out = Vec::new();
    for _ in 0..count.min(200) {
        let Some((name, p)) = dns_name(d, at) else {
            break;
        };
        let (Some(kind), Some(len)) = (be16(d, p), be16(d, p + 8)) else {
            break;
        };
        let data = p + 10;
        at = data + usize::from(len);
        match kind {
            SRV => {
                let host = dns_name(d, data + 6).map(|n| n.0);
                out.extend(host.filter(|h| !h.is_empty()).map(Record::Srv));
            }
            A if len == 4 => {
                let ip: Option<[u8; 4]> = d.get(data..data + 4).and_then(|b| b.try_into().ok());
                out.extend(ip.map(|ip| Record::A(name, ip.into())));
            }
            _ => {}
        }
    }
    Some(out)
}

/// The question Windows Explorer asks. Each needs an id of its own.
fn wsd_probe(n: u32) -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <soap:Envelope xmlns:soap=\"http://www.w3.org/2003/05/soap-envelope\" \
         xmlns:wsa=\"http://schemas.xmlsoap.org/ws/2004/08/addressing\" \
         xmlns:wsd=\"http://schemas.xmlsoap.org/ws/2005/04/discovery\" \
         xmlns:wsdp=\"http://schemas.xmlsoap.org/ws/2006/02/devprof\">\
         <soap:Header><wsa:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</wsa:To>\
         <wsa:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</wsa:Action>\
         <wsa:MessageID>urn:uuid:{:08x}-{:04x}-4{:03x}-8000-{:012x}</wsa:MessageID></soap:Header>\
         <soap:Body><wsd:Probe><wsd:Types>wsdp:Device</wsd:Types></wsd:Probe></soap:Body>\
         </soap:Envelope>",
        t as u32,
        (t >> 32) as u16,
        n & 0xfff,
        t & 0xffff_ffff_ffff
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A NetBIOS reply with one answer.
    fn reply(kind: u16, data: &[u8]) -> Vec<u8> {
        let q = netbios_question(b"*", 0, kind);
        let mut p = q[..2].to_vec();
        p.extend([0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
        p.extend(&q[12..46]);
        p.extend(kind.to_be_bytes());
        p.extend([0, 1, 0, 0, 0, 0]);
        p.extend((data.len() as u16).to_be_bytes());
        p.extend(data);
        p
    }

    fn entry(name: &str, suffix: u8, flags: u8) -> Vec<u8> {
        let mut e = format!("{name:<15}").into_bytes();
        e.extend([suffix, flags, 0]);
        e
    }

    #[test]
    fn netbios_question_matches_the_known_bytes() {
        let q = netbios_question(b"*", 0, NBSTAT);
        assert_eq!(q.len(), 50);
        assert_eq!(&q[12..46], b"\x20CKAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\0");
        let q = netbios_question(b"NAS", 0x20, NB);
        assert_eq!(&q[13..45], b"EOEBFDCACACACACACACACACACACACACA");
    }

    #[test]
    fn netbios_replies() {
        let mut d = vec![3];
        d.extend(entry("12400_SERVER", 0, 4));
        d.extend(entry("WORKGROUP", 0, 0x84));
        d.extend(entry("12400_SERVER", 0x20, 4));
        d.extend([0; 46]);
        let r = reply(NBSTAT, &d);
        assert_eq!(netbios_names(&r), Some(Some("12400_SERVER".into())));
        // On the network, but shares nothing.
        let mut d = vec![1];
        d.extend(entry("PRINTER", 0, 4));
        assert_eq!(netbios_names(&reply(NBSTAT, &d)), Some(None));
        let r = reply(NB, &[0, 0, 192, 168, 1, 20]);
        assert_eq!(netbios_names(&r), None);
        assert_eq!(netbios_address(&r), Some(Ipv4Addr::new(192, 168, 1, 20)));
        // Our own question comes back from the broadcast.
        assert_eq!(netbios_address(&netbios_question(b"NAS", 0x20, NB)), None);
        // Cut short anywhere: no answer, no panic.
        for n in 0..r.len() {
            assert_eq!(netbios_address(&r[..n]), None);
        }
    }

    #[test]
    fn mdns_reply() {
        // PTR _smb._tcp.local -> nas._smb._tcp.local; SRV -> nas.local; A.
        let mut p = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 2];
        p.extend(b"\x04_smb\x04_tcp\x05local\0"); // at 12, "local" at 22
        p.extend([0, 12, 0, 1, 0, 0, 0, 9, 0, 6]);
        p.extend(b"\x03nas\xc0\x0c"); // at 39
        p.extend([
            0xc0, 39, 0, 33, 0, 1, 0, 0, 0, 9, 0, 12, 0, 0, 0, 0, 1, 0xbd,
        ]);
        p.extend(b"\x03nas\xc0\x16"); // at 63
        p.extend([0xc0, 63, 0, 1, 0, 1, 0, 0, 0, 9, 0, 4, 10, 0, 0, 7]);
        assert_eq!(
            dns_records(&p),
            Some(vec![
                Record::Srv("nas.local".into()),
                Record::A("nas.local".into(), Ipv4Addr::new(10, 0, 0, 7)),
            ])
        );
        for n in 0..p.len() {
            let _ = dns_records(&p[..n]);
        }
        assert_eq!(dns_records(&dns_question("nas.local", A)), None);
        // A name that points at itself ends.
        assert_eq!(dns_name(&[0xc0, 0], 0), None);
    }

    #[test]
    fn computers_by_name() {
        let ip = |n| Ipv4Addr::new(10, 0, 0, n);
        let seen = |netbios: Option<&str>, host: Option<&str>, files| Seen {
            netbios: netbios.map(str::to_string),
            host: host.map(str::to_string),
            files,
        };
        let all = BTreeMap::from([
            (ip(1), seen(None, None, false)),
            (ip(2), seen(None, None, true)),
            (ip(3), seen(Some("NAS"), Some("nas.local"), true)),
            (ip(4), seen(None, Some("mac.local"), true)),
            (ip(5), seen(Some("nas"), None, true)),
        ]);
        let names: Vec<String> = list(all).into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["10.0.0.2", "mac.local", "NAS"]);
    }
}
