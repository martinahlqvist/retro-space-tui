//! Open TCP connections to other machines: who, by which program and how far away in time.
//!
//! Nothing is sent. The response time is the one the kernel measures for its own use.

use std::{
    collections::{HashMap, HashSet},
    fs,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    process::{Command, Stdio},
    sync::mpsc::Sender,
    thread,
    time::{Duration, Instant},
};

use crate::app::Message;

const INTERVAL: Duration = Duration::from_secs(2);
const LETTERS: usize = 26;

#[derive(Clone, Default)]
pub struct Connections {
    /// In order of letter.
    pub peers: Vec<Peer>,
    /// Connections within this machine, which have no peer.
    pub local: usize,
}

#[derive(Clone)]
pub struct Peer {
    pub addr: IpAddr,
    /// Follows the peer for as long as it is connected. `None` when the alphabet has run out.
    pub letter: Option<char>,
    /// Empty for programs that belong to other users.
    pub program: String,
    pub count: usize,
    /// Shortest response time of its connections in milliseconds, if the kernel tells.
    pub rtt: Option<f64>,
    /// When it appeared, or `None` if it was there from the start.
    pub since: Option<Instant>,
}

#[derive(Debug, PartialEq)]
struct Socket {
    key: Key,
    inode: u64,
}

/// Local port, remote address and remote port.
type Key = (u16, IpAddr, u16);

pub fn watch(tx: Sender<Message>) {
    thread::spawn(move || {
        let mut tracker = Tracker::default();
        while tx.send(Message::Connections(tracker.scan())).is_ok() {
            thread::sleep(INTERVAL);
        }
    });
}

#[derive(Default)]
struct Tracker {
    started: bool,
    /// Program per socket, empty if it is not known.
    programs: HashMap<u64, String>,
    known: HashMap<IpAddr, (Option<usize>, Option<Instant>)>,
}

impl Tracker {
    fn scan(&mut self) -> Connections {
        let read = |path| fs::read_to_string(path).unwrap_or_default();
        let mut sockets = parse_sockets(&read("/proc/net/tcp"));
        sockets.extend(parse_sockets(&read("/proc/net/tcp6")));
        self.find_programs(&sockets);
        self.group(&sockets, &response_times())
    }

    /// Going through all open files is slow, so it is only done when there is a new socket.
    fn find_programs(&mut self, sockets: &[Socket]) {
        let open: HashSet<u64> = sockets.iter().map(|s| s.inode).collect();
        self.programs.retain(|inode, _| open.contains(inode));
        if open.iter().all(|inode| self.programs.contains_key(inode)) {
            return;
        }
        let mut found = programs_by_socket();
        for inode in open {
            self.programs
                .entry(inode)
                .or_insert_with(|| found.remove(&inode).unwrap_or_default());
        }
    }

    fn group(&mut self, sockets: &[Socket], times: &HashMap<Key, f64>) -> Connections {
        let mut groups: HashMap<IpAddr, Vec<&Socket>> = HashMap::new();
        let mut local = 0;
        for socket in sockets {
            if socket.key.1.is_loopback() {
                local += 1;
            } else {
                groups.entry(socket.key.1).or_default().push(socket);
            }
        }

        self.known.retain(|addr, _| groups.contains_key(addr));
        let mut new: Vec<IpAddr> = groups
            .keys()
            .copied()
            .filter(|addr| !self.known.contains_key(addr))
            .collect();
        new.sort();
        for addr in new {
            let letter = (0..LETTERS).find(|l| self.known.values().all(|(k, _)| *k != Some(*l)));
            let since = self.started.then(Instant::now);
            self.known.insert(addr, (letter, since));
        }
        self.started = true;

        let mut peers: Vec<Peer> = groups
            .into_iter()
            .map(|(addr, sockets)| {
                let (letter, since) = self.known[&addr];
                Peer {
                    addr,
                    letter: letter.map(|l| char::from(b'A' + l as u8)),
                    program: self.main_program(&sockets),
                    count: sockets.len(),
                    rtt: sockets
                        .iter()
                        .filter_map(|s| times.get(&s.key).copied())
                        .min_by(f64::total_cmp),
                    since,
                }
            })
            .collect();
        peers.sort_by_key(|p| (p.letter.is_none(), p.letter, p.addr));
        Connections { peers, local }
    }

    /// The program with most of the connections.
    fn main_program(&self, sockets: &[&Socket]) -> String {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for name in sockets.iter().filter_map(|s| self.programs.get(&s.inode)) {
            if !name.is_empty() {
                *counts.entry(name).or_default() += 1;
            }
        }
        counts
            .into_iter()
            .max_by_key(|(name, count)| (*count, std::cmp::Reverse(*name)))
            .map_or(String::new(), |(name, _)| name.to_owned())
    }
}

/// Established connections in the format of /proc/net/tcp and tcp6.
fn parse_sockets(table: &str) -> Vec<Socket> {
    table
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if *f.get(3)? != "01" {
                return None;
            }
            let port = |s: &str| u16::from_str_radix(s, 16).ok();
            let (_, local_port) = f[1].split_once(':')?;
            let (addr, remote_port) = f[2].split_once(':')?;
            Some(Socket {
                key: (port(local_port)?, parse_hex_addr(addr)?, port(remote_port)?),
                inode: f.get(9)?.parse().ok()?,
            })
        })
        .collect()
}

/// The kernel prints addresses as 32-bit words in the byte order of the machine.
fn parse_hex_addr(hex: &str) -> Option<IpAddr> {
    let words: Option<Vec<[u8; 4]>> = (0..hex.len() / 8)
        .map(|i| {
            let word = u32::from_str_radix(hex.get(i * 8..i * 8 + 8)?, 16).ok()?;
            Some(word.to_ne_bytes())
        })
        .collect();
    let bytes = words?.concat();
    if let Ok(v4) = <[u8; 4]>::try_from(bytes.as_slice()) {
        return Some(Ipv4Addr::from(v4).into());
    }
    let v6 = <[u8; 16]>::try_from(bytes.as_slice()).ok()?;
    Some(IpAddr::from(Ipv6Addr::from(v6)).to_canonical())
}

fn programs_by_socket() -> HashMap<u64, String> {
    let mut programs = HashMap::new();
    for process in fs::read_dir("/proc").into_iter().flatten().flatten() {
        // Only readable for the user's own processes, which also skips what is not a process.
        let Ok(files) = fs::read_dir(process.path().join("fd")) else {
            continue;
        };
        let mut name = None;
        for file in files.flatten() {
            let Ok(target) = fs::read_link(file.path()) else {
                continue;
            };
            let inode = target
                .to_str()
                .and_then(|t| t.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok());
            if let Some(inode) = inode {
                let name = name.get_or_insert_with(|| {
                    fs::read_to_string(process.path().join("comm"))
                        .unwrap_or_default()
                        .trim()
                        .to_owned()
                });
                programs.insert(inode, name.clone());
            }
        }
    }
    programs
}

/// Empty if `ss` is missing or the kernel does not have the module `tcp_diag`.
fn response_times() -> HashMap<Key, f64> {
    Command::new("ss")
        .args(["-HtinO", "state", "established"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| parse_ss(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

fn parse_ss(output: &str) -> HashMap<Key, f64> {
    output
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let (_, local_port) = f.get(2)?.rsplit_once(':')?;
            let (addr, port) = f.get(3)?.rsplit_once(':')?;
            let addr = addr.trim_matches(['[', ']']).split('%').next()?;
            let addr: IpAddr = addr.trim_end_matches(']').parse().ok()?;
            // "rtt:12.5/3.1" is the average and its variation.
            let rtt = f.iter().find_map(|w| w.strip_prefix("rtt:"))?;
            let rtt = rtt.split('/').next()?.parse().ok()?;
            let key = (
                local_port.parse().ok()?,
                addr.to_canonical(),
                port.parse().ok()?,
            );
            Some((key, rtt))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn socket(addr: &str, inode: u64) -> Socket {
        Socket {
            key: (1000, addr.parse().unwrap(), 443),
            inode,
        }
    }

    fn letters(c: &Connections) -> Vec<(String, Option<char>)> {
        let peers = c.peers.iter();
        peers.map(|p| (p.addr.to_string(), p.letter)).collect()
    }

    #[test]
    #[cfg(target_endian = "little")]
    fn only_established_sockets_are_read() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
            0: 0209000A:D431 01020304:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 77 1\n\
            1: 00000000:08C2 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 78 1";
        let mut expected = socket("4.3.2.1", 77);
        expected.key.0 = 0xD431;
        assert_eq!(parse_sockets(table), [expected]);
        let mapped = parse_hex_addr("0000000000000000FFFF000001020304").unwrap();
        assert_eq!(mapped.to_string(), "4.3.2.1");
        let v6 = parse_hex_addr("B80D0120000000000000000001000000").unwrap();
        assert_eq!(v6.to_string(), "2001:db8::1");
    }

    #[test]
    fn response_times_are_read_from_ss() {
        let output = "0 0 10.0.9.2%enp9s0:54321 1.2.3.4:443 ts sack cubic wscale:8,7 rto:213 rtt:12.5/3.1 ato:40 minrtt:9\n\
            0 0 [2001:db8::2]:5000 [2001:db8::1]:22 cubic rtt:0.4/0.1\n\
            0 0 [::ffff:10.0.9.2]:6000 [::ffff:1.2.3.4]:80 cubic";
        let times = parse_ss(output);
        assert_eq!(times.len(), 2);
        assert_eq!(times[&(54321, "1.2.3.4".parse().unwrap(), 443)], 12.5);
        assert_eq!(times[&(5000, "2001:db8::1".parse().unwrap(), 22)], 0.4);
        assert!(parse_ss("Cannot dump TCP sockets").is_empty());
    }

    #[test]
    fn connections_are_grouped_by_peer() {
        let mut tracker = Tracker {
            programs: HashMap::from([(1, "firefox".into()), (2, "firefox".into())]),
            ..Tracker::default()
        };
        let sockets = [
            socket("1.1.1.1", 1),
            socket("1.1.1.1", 2),
            socket("1.1.1.1", 3),
            socket("127.0.0.1", 4),
            socket("::1", 5),
        ];
        let times = HashMap::from([(sockets[0].key, 7.0)]);
        let c = tracker.group(&sockets, &times);
        assert_eq!((c.peers.len(), c.local), (1, 2));
        let peer = &c.peers[0];
        assert_eq!((peer.count, peer.rtt), (3, Some(7.0)));
        assert_eq!(peer.program, "firefox");
        assert!(peer.since.is_none());
    }

    #[test]
    fn letters_stay_with_their_peer() {
        let mut tracker = Tracker::default();
        let none = HashMap::new();
        tracker.group(&[socket("1.1.1.1", 1), socket("2.2.2.2", 2)], &none);
        let c = tracker.group(&[socket("2.2.2.2", 2)], &none);
        assert_eq!(letters(&c), [("2.2.2.2".into(), Some('B'))]);
        let c = tracker.group(&[socket("2.2.2.2", 2), socket("3.3.3.3", 3)], &none);
        let expected = [("3.3.3.3".into(), Some('A')), ("2.2.2.2".into(), Some('B'))];
        assert_eq!(letters(&c), expected);
        assert!(c.peers[0].since.is_some());
        let many: Vec<Socket> = (0..30).map(|i| socket(&format!("9.9.9.{i}"), i)).collect();
        let c = tracker.group(&many, &none);
        assert_eq!(c.peers.iter().filter(|p| p.letter.is_none()).count(), 4);
        assert!(c.peers[29].letter.is_none());
    }
}
