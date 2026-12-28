//! Finds Jellyfin servers on the home network: ask everybody, collect who
//! answers. This is Jellyfin's own way (UDP port 7359).

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use serde::Deserialize;

const WAIT: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Found {
    pub address: String,
    pub id: String,
    pub name: String,
}

impl Found {
    /// The address without `http://`, as people know it.
    pub fn short(&self) -> &str {
        self.address
            .split_once("://")
            .map_or(&self.address, |x| x.1)
    }
}

pub fn everybody() -> SocketAddr {
    SocketAddr::from(([255, 255, 255, 255], 7359))
}

/// Blocks for about 1.5 seconds. Nothing found and no network look the same.
///
/// Asks on every network this computer has. Left to itself the system picks
/// one, and with Docker or WSL installed that is often the wrong one.
pub fn search(ask: SocketAddr) -> Vec<Found> {
    let mut from: Vec<Ipv4Addr> = vec![Ipv4Addr::UNSPECIFIED];
    if ask.ip() == IpAddr::V4(Ipv4Addr::BROADCAST) {
        let own = if_addrs::get_if_addrs().unwrap_or_default();
        from.extend(own.iter().filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if !ip.is_loopback() => Some(ip),
            _ => None,
        }));
    }
    let asking: Vec<_> = from
        .into_iter()
        .map(|ip| std::thread::spawn(move || search_from(ip, ask).unwrap_or_default()))
        .collect();
    let mut found: Vec<Found> = vec![];
    for f in asking
        .into_iter()
        .flat_map(|t| t.join().unwrap_or_default())
    {
        if !found.iter().any(|x| x.id == f.id) {
            found.push(f);
        }
    }
    found.sort_by_key(|f| f.name.to_lowercase());
    found
}

fn search_from(ip: Ipv4Addr, ask: SocketAddr) -> std::io::Result<Vec<Found>> {
    let socket = UdpSocket::bind((ip, 0))?;
    socket.set_broadcast(true)?;
    socket.send_to(b"Who is JellyfinServer?", ask)?;
    let mut found = vec![];
    let end = Instant::now() + WAIT;
    let mut buffer = [0; 4096];
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        socket.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
        match socket.recv_from(&mut buffer) {
            Ok((n, _)) => found.extend(serde_json::from_slice::<Found>(&buffer[..n]).ok()),
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
            Err(_) => break,
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hears_a_server_once() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let to = server.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut b = [0; 100];
            let (n, from) = server.recv_from(&mut b).unwrap();
            assert_eq!(&b[..n], b"Who is JellyfinServer?");
            let answer = br#"{"Address":"http://192.168.1.20:8096","Id":"s1","Name":"attic","EndpointAddress":null}"#;
            server.send_to(b"rubbish", from).unwrap();
            server.send_to(answer, from).unwrap();
            server.send_to(answer, from).unwrap();
        });
        let found = search(to);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].short(), "192.168.1.20:8096");
    }
}
