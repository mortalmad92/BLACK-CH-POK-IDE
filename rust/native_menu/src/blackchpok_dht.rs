//! NET-01. Read-only diagnostic, never a peer admission or wallet signal.
use std::{
    collections::{BTreeMap, BTreeSet},
    net::{Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const BLACKCHPOK_ROUTERS: [&str; 4] = [
    "router.bittorrent.com",
    "dht.transmissionbt.com",
    "router.utorrent.com",
    "dht.aelitis.com",
];
// Fixed discovery namespace from dht_discovery.BLACKCHPOK_NETWORK_INFO_HASH.
const BLACKCHPOK_NETWORK: [u8; 20] = [
    96, 161, 171, 197, 75, 23, 117, 145, 92, 11, 13, 8, 130, 228, 4, 236, 246, 231, 111, 181,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct BlackchpokReport {
    pub sent: usize,
    pub replies: usize,
    pub candidates: usize,
}

fn blackchpok_public(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || a == 0
        || a >= 224
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && (b == 0 || (b == 88 && c == 99)))
        || (a == 198 && (b == 18 || b == 19)))
}

enum BlackchpokValue<'a> {
    Bytes(&'a [u8]),
    List(Vec<Self>),
    Dict(BTreeMap<&'a [u8], Self>),
    Number,
}
impl<'a> BlackchpokValue<'a> {
    fn blackchpok_read(input: &mut &'a [u8], depth: u8) -> Option<Self> {
        if depth > 8 {
            return None;
        }
        let lead = *input.first()?;
        if lead.is_ascii_digit() {
            let n = input.iter().take(5).position(|b| *b == b':')?;
            let size = std::str::from_utf8(&input[..n]).ok()?;
            if !size.bytes().all(|b| b.is_ascii_digit()) || (n > 1 && lead == b'0') {
                return None;
            }
            let (bytes, tail) = input[n + 1..].split_at_checked(size.parse().ok()?)?;
            *input = tail;
            return Some(Self::Bytes(bytes));
        }
        *input = &input[1..];
        let value = match lead {
            b'i' => {
                let end = input.iter().take(21).position(|b| *b == b'e')?;
                let n = std::str::from_utf8(&input[..end]).ok()?;
                if n.parse::<i64>().ok()?.to_string() != n {
                    return None;
                }
                *input = &input[end..];
                Self::Number
            }
            b'l' => {
                let mut list = Vec::new();
                while *input.first()? != b'e' {
                    if list.len() >= 128 {
                        return None;
                    }
                    list.push(Self::blackchpok_read(input, depth + 1)?);
                }
                Self::List(list)
            }
            b'd' => {
                let mut dict = BTreeMap::new();
                while *input.first()? != b'e' {
                    if dict.len() >= 128 {
                        return None;
                    }
                    let Self::Bytes(key) = Self::blackchpok_read(input, depth + 1)? else {
                        return None;
                    };
                    if dict
                        .insert(key, Self::blackchpok_read(input, depth + 1)?)
                        .is_some()
                    {
                        return None;
                    }
                }
                Self::Dict(dict)
            }
            _ => return None,
        };
        *input = &input[1..];
        Some(value)
    }
}

fn blackchpok_reply(mut data: &[u8], transaction: &[u8; 8]) -> Option<BTreeSet<[u8; 6]>> {
    use BlackchpokValue::*;
    if data.len() > 4096 {
        return None;
    }
    let Dict(packet) = BlackchpokValue::blackchpok_read(&mut data, 0)? else {
        return None;
    };
    if !data.is_empty()
        || !matches!(packet.get(&b"t"[..]),Some(Bytes(id)) if *id==transaction)
        || !matches!(packet.get(&b"y"[..]), Some(Bytes(b"r")))
    {
        return None;
    }
    let Dict(result) = packet.get(&b"r"[..])? else {
        return None;
    };
    if !matches!(result.get(&b"id"[..]),Some(Bytes(id)) if id.len()==20) {
        return None;
    }
    let mut peers = BTreeSet::new();
    if let Some(List(values)) = result.get(&b"values"[..]) {
        for item in values {
            if let Bytes([a, b, c, d, h, l]) = item {
                if (*h != 0 || *l != 0) && blackchpok_public(Ipv4Addr::new(*a, *b, *c, *d)) {
                    peers.insert([*a, *b, *c, *d, *h, *l]);
                }
            }
        }
    }
    Some(peers)
}

fn blackchpok_query(id: &[u8; 20], transaction: &[u8; 8]) -> Vec<u8> {
    let mut packet = b"d1:ad2:id20:".to_vec();
    packet.extend(id);
    packet.extend(b"9:info_hash20:");
    packet.extend(BLACKCHPOK_NETWORK);
    packet.extend(b"e1:q9:get_peers1:t8:");
    packet.extend(transaction);
    packet.extend(b"1:y1:qe");
    packet
}

pub(super) fn blackchpok_check(deadline: Instant, stop: &AtomicBool) -> Option<BlackchpokReport> {
    let cancelled = || stop.load(Ordering::Acquire) || Instant::now() >= deadline;
    let mut routers = BTreeSet::new();
    for host in BLACKCHPOK_ROUTERS {
        if cancelled() {
            return None;
        }
        if let Ok(mut addresses) = (host, 6881).to_socket_addrs() {
            if let Some(a) =
                addresses.find(|a| matches!(a,SocketAddr::V4(v) if blackchpok_public(*v.ip())))
            {
                routers.insert(a);
            }
        }
    }
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket
        .set_write_timeout(Some(Duration::from_millis(250)))
        .ok()?;
    let mut id = [0; 20];
    getrandom::fill(&mut id).ok()?;
    let mut pending = BTreeMap::new();
    // NET-01: contact only configured bootstrap routers. Never follow or
    // announce an untrusted candidate. See blackchpok_correlated_reply.
    for address in routers {
        if cancelled() {
            return None;
        }
        let mut tid = [0; 8];
        getrandom::fill(&mut tid).ok()?;
        let query = blackchpok_query(&id, &tid);
        if socket.send_to(&query, address).ok() == Some(query.len()) {
            pending.insert(address, tid);
        }
    }
    let sent = pending.len();
    if sent == 0 {
        return None;
    }
    let end = deadline.min(Instant::now() + Duration::from_millis(2500));
    let mut candidates = BTreeSet::new();
    let mut buf = [0; 4097];
    for _ in 0..128 {
        if pending.is_empty() || cancelled() || Instant::now() >= end {
            break;
        }
        socket
            .set_read_timeout(Some(Duration::from_millis(120)))
            .ok()?;
        match socket.recv_from(&mut buf) {
            Ok((size, from)) => {
                let Some(tid) = pending.get(&from) else {
                    continue;
                };
                if let Some(peers) = blackchpok_reply(&buf[..size], tid) {
                    pending.remove(&from);
                    candidates.extend(peers);
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue
            }
            Err(_) => break,
        }
    }
    (!cancelled()).then_some(BlackchpokReport {
        sent,
        replies: sent - pending.len(),
        candidates: candidates.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "manual public DHT diagnostic; no announcements"]
    fn blackchpok_live_read_only() {
        let deadline = Instant::now() + Duration::from_secs(7);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(blackchpok_check(deadline, &AtomicBool::new(false)));
        });
        let report = rx
            .recv_timeout(Duration::from_secs(7))
            .expect("deadline")
            .expect("no usable socket/router");
        println!(
            "DHT sent={} replies={} candidates={}",
            report.sent, report.replies, report.candidates
        );
        assert!(
            report.replies > 0
                && report.replies <= report.sent
                && report.sent <= BLACKCHPOK_ROUTERS.len()
        );
    }
    #[test]
    fn blackchpok_correlated_reply() {
        let id = b"12345678";
        let packet=b"d1:rd2:id20:012345678901234567896:valuesl6:\x08\x08\x08\x08\x00\x506:\x08\x08\x08\x08\x00\x506:\x7f\x00\x00\x01\x00\x50ee1:t8:123456781:y1:re";
        assert_eq!(blackchpok_reply(packet, id).unwrap().len(), 1);
        assert!(blackchpok_reply(packet, b"12345679").is_none());
        for n in 0..packet.len() {
            assert!(blackchpok_reply(&packet[..n], id).is_none());
        }
        assert!(blackchpok_reply(&[packet.as_slice(), b"e"].concat(), id).is_none());
        assert!(blackchpok_reply(&[b'l'; 4097], id).is_none());
        assert!(blackchpok_reply(&[b'l'; 4096], id).is_none());
        assert!(blackchpok_reply(b"d1:t8:123456781:t8:12345678e", id).is_none());
        let query = blackchpok_query(&[0; 20], id);
        let mut raw = query.as_slice();
        let Some(BlackchpokValue::Dict(fields)) = BlackchpokValue::blackchpok_read(&mut raw, 0)
        else {
            panic!()
        };
        assert!(
            raw.is_empty()
                && matches!(
                    fields.get(&b"q"[..]),
                    Some(BlackchpokValue::Bytes(b"get_peers"))
                )
        );
        assert!(blackchpok_check(Instant::now(), &AtomicBool::new(true)).is_none());
    }
}
