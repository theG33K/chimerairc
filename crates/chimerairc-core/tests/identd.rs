//! The ident server answers a server that connects back about a real connection of ours, and stops once it ends.

use chimerairc_core::identd::{Identd, Registry};
use chimerairc_core::{net, Config};
use std::net::Ipv4Addr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn ident(port: u16, query: &str) -> String {
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
    s.write_all(format!("{query}\r\n").as_bytes()).await.unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    out.trim_end().to_owned()
}

#[tokio::test]
async fn a_connecting_server_is_told_our_user_name_until_we_disconnect() {
    let registry = Registry::default();
    let identd = Identd::start(registry.clone(), 0).await.unwrap();

    let irc = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let irc_port = irc.local_addr().unwrap().port();
    let mut cfg = Config::new("127.0.0.1", "chimera");
    cfg.port = irc_port;
    cfg.tls = false;
    cfg.user = "howard".into();
    cfg.identd = Some(registry);
    let (client, _events) = net::spawn(cfg);

    let (mut conn, peer) = irc.accept().await.unwrap();
    let query = format!("{}, {}", peer.port(), irc_port);
    let expect = format!("{}, {} : USERID : UNIX : howard", peer.port(), irc_port);
    assert_eq!(ident(identd.port(), &query).await, expect);
    // a query about some other connection of this machine is not answered
    let other = format!("{}, {} : ERROR : NO-USER", peer.port().wrapping_add(1).max(1), irc_port);
    assert_eq!(ident(identd.port(), &format!("{}, {}", peer.port().wrapping_add(1).max(1), irc_port)).await, other);

    client.quit(None);
    let mut buf = [0u8; 4096];
    loop {
        // read until the client says goodbye and the socket closes
        match conn.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let _ = conn.shutdown().await;
            }
        }
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(ident(identd.port(), &query).await, format!("{}, {} : ERROR : NO-USER", peer.port(), irc_port));
}
