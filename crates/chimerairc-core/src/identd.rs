//! A small ident server (RFC 1413). Many IRC servers connect back to port 113 on our machine to ask which user
//! owns a connection; answering lets the server show our chosen user name instead of `~user`.
//!
//! Only connections we opened ourselves are answered, and only to the server that connection goes to: the
//! program keeps a [`Registry`] of (server address, our port, server port) -> user name, which [`net`](crate::net)
//! fills in while a connection is open. Everything else gets `NO-USER`.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio::time::timeout;

/// The port ident servers are asked on.
pub const PORT: u16 = 113;

/// A query is a short line; anything longer is not one.
const MAX_QUERY: usize = 256;
/// A client that does not finish a query within this time is dropped.
const QUERY_TIME: Duration = Duration::from_secs(10);
/// Queries answered at the same time.
const MAX_CLIENTS: usize = 16;
/// Longest user name sent.
const USER_CHARS: usize = 32;

type Key = (IpAddr, u16, u16);

/// The connections that may be answered for.
#[derive(Clone, Debug, Default)]
pub struct Registry(Arc<Mutex<HashMap<Key, String>>>);

/// Keeps a connection in the [`Registry`] until it is dropped.
#[derive(Debug)]
pub struct Registration {
    registry: Registry,
    key: Key,
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut m) = self.registry.0.lock() {
            m.remove(&self.key);
        }
    }
}

impl Registry {
    /// Answer queries about the connection from our `local_port` to `server`:`server_port` with `user`.
    pub fn add(&self, server: IpAddr, local_port: u16, server_port: u16, user: &str) -> Registration {
        let key = (server.to_canonical(), local_port, server_port);
        self.0.lock().unwrap().insert(key, clean_user(user));
        Registration { registry: self.clone(), key }
    }

    fn lookup(&self, server: IpAddr, local_port: u16, server_port: u16) -> Option<String> {
        self.0.lock().ok()?.get(&(server.to_canonical(), local_port, server_port)).cloned()
    }
}

/// A user name that is safe to put in a reply: printable ASCII without the field separator.
fn clean_user(user: &str) -> String {
    let u: String = user.chars().filter(|c| c.is_ascii_graphic() && *c != ':').take(USER_CHARS).collect();
    if u.is_empty() {
        "user".into()
    } else {
        u
    }
}

/// `(port on our side, port on the server's side)` from a query line such as `51234 , 6667`.
fn parse_query(line: &str) -> Option<(u16, u16)> {
    let (a, b) = line.trim().split_once(',')?;
    let port = |s: &str| s.trim().parse::<u16>().ok().filter(|p| *p != 0);
    Some((port(a)?, port(b)?))
}

/// The reply line (without the line end) to a query from `peer`.
pub fn reply(registry: &Registry, peer: IpAddr, query: &str) -> String {
    let Some((local, remote)) = parse_query(query) else { return "0, 0 : ERROR : INVALID-PORT".into() };
    match registry.lookup(peer, local, remote) {
        Some(user) => format!("{local}, {remote} : USERID : UNIX : {user}"),
        None => format!("{local}, {remote} : ERROR : NO-USER"),
    }
}

/// A running ident server; it stops when this is dropped.
pub struct Identd {
    tasks: Vec<JoinHandle<()>>,
    port: u16,
}

impl Identd {
    /// Listen on `port` (IPv4, and IPv6 as far as the machine allows). Call inside a tokio runtime.
    pub async fn start(registry: Registry, port: u16) -> io::Result<Identd> {
        let v4 = TcpListener::bind(SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), port)).await?;
        let port = v4.local_addr()?.port();
        let mut listeners = vec![v4];
        if let Ok(v6) = bind_v6(port).await {
            listeners.push(v6);
        }
        let limit = Arc::new(Semaphore::new(MAX_CLIENTS));
        let tasks = listeners
            .into_iter()
            .map(|l| {
                let (registry, limit) = (registry.clone(), limit.clone());
                tokio::spawn(async move {
                    loop {
                        let Ok((stream, peer)) = l.accept().await else {
                            tokio::time::sleep(Duration::from_millis(200)).await;
                            continue;
                        };
                        let Ok(permit) = limit.clone().try_acquire_owned() else { continue }; // too busy: just close
                        let registry = registry.clone();
                        tokio::spawn(async move {
                            let _ = timeout(QUERY_TIME, serve(stream, peer.ip(), &registry)).await;
                            drop(permit);
                        });
                    }
                })
            })
            .collect();
        Ok(Identd { tasks, port })
    }

    /// The port it listens on.
    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Identd {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

/// An IPv6-only listener, so that it does not clash with the IPv4 one on systems where `::` covers both.
async fn bind_v6(port: u16) -> io::Result<TcpListener> {
    let socket = tokio::net::TcpSocket::new_v6()?;
    socket.bind(SocketAddr::new(Ipv6Addr::UNSPECIFIED.into(), port))?;
    socket.listen(16)
}

async fn serve(mut stream: TcpStream, peer: IpAddr, registry: &Registry) -> io::Result<()> {
    let mut buf = Vec::with_capacity(64);
    let mut chunk = [0u8; 64];
    while !buf.contains(&b'\n') && buf.len() < MAX_QUERY {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    if buf.is_empty() {
        return Ok(());
    }
    let line = String::from_utf8_lossy(&buf);
    let line = line.split(['\r', '\n']).next().unwrap_or("");
    let answer = reply(registry, peer, line);
    stream.write_all(format!("{answer}\r\n").as_bytes()).await?;
    stream.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn queries_are_parsed_strictly() {
        assert_eq!(parse_query("51234 , 6667"), Some((51234, 6667)));
        assert_eq!(parse_query("  1,2  "), Some((1, 2)));
        for bad in ["", "1", "a,b", "0,5", "5,0", "70000,1", "1,2,3", "1,2,3x", "-1,2"] {
            assert_eq!(parse_query(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn only_our_open_connections_are_answered_and_only_to_their_server() {
        let reg = Registry::default();
        let reg_guard = reg.add(ip("192.0.2.5"), 51234, 6667, "howard");
        assert_eq!(reply(&reg, ip("192.0.2.5"), "51234 , 6667"), "51234, 6667 : USERID : UNIX : howard");
        // another machine, another port pair, or rubbish: no answer about us
        assert_eq!(reply(&reg, ip("192.0.2.99"), "51234, 6667"), "51234, 6667 : ERROR : NO-USER");
        assert_eq!(reply(&reg, ip("192.0.2.5"), "51235, 6667"), "51235, 6667 : ERROR : NO-USER");
        assert_eq!(reply(&reg, ip("192.0.2.5"), "nonsense"), "0, 0 : ERROR : INVALID-PORT");
        // an IPv4 address that arrives as an IPv6-mapped one is the same machine
        assert_eq!(reply(&reg, ip("::ffff:192.0.2.5"), "51234,6667"), "51234, 6667 : USERID : UNIX : howard");
        drop(reg_guard);
        assert_eq!(reply(&reg, ip("192.0.2.5"), "51234, 6667"), "51234, 6667 : ERROR : NO-USER", "forgotten once the connection ends");
    }

    #[test]
    fn user_names_cannot_break_the_reply() {
        assert_eq!(clean_user("how:ard\r\n x"), "howardx");
        assert_eq!(clean_user(""), "user");
        assert_eq!(clean_user("ünï"), "n");
        assert_eq!(clean_user("üï"), "user");
        assert_eq!(clean_user(&"a".repeat(100)).len(), USER_CHARS);
    }

    async fn ask(port: u16, query: &[u8]) -> String {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        s.write_all(query).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }

    #[tokio::test]
    async fn the_server_answers_over_a_real_connection() {
        let reg = Registry::default();
        let _g = reg.add(ip("127.0.0.1"), 40000, 6667, "chimera");
        let server = Identd::start(reg, 0).await.unwrap();
        let port = server.port();
        assert_eq!(ask(port, b"40000 , 6667\r\n").await, "40000, 6667 : USERID : UNIX : chimera\r\n");
        assert_eq!(ask(port, b"40001 , 6667\n").await, "40001, 6667 : ERROR : NO-USER\r\n");
        assert_eq!(ask(port, b"\x00\x01garbage\r\n").await, "0, 0 : ERROR : INVALID-PORT\r\n");
        // a flood of bytes with no line end is cut off and answered as invalid, not buffered without limit
        assert_eq!(ask(port, &vec![b'x'; 5000]).await, "0, 0 : ERROR : INVALID-PORT\r\n");
        drop(server);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.is_err(), "stopped when dropped");
    }
}
