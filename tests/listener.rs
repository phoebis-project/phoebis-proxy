mod common;

use std::io::ErrorKind;
use std::time::Duration;

use phoebis_proxy::{Proxy, Settings, StartError};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{sleep, timeout, Instant};

use common::{answer_head, connect, settings, start, start_beyond_loopback, within, Fake, BOUND};

/// Reads once under the bound and says whether the connection ended: a read of 0 bytes or a reset, since Linux
/// answers a close with unread bytes by a reset. A byte read means the proxy answered.
async fn ended(client: &mut TcpStream) -> Result<(), String> {
    let mut answer = [0; 64];
    match timeout(BOUND, client.read(&mut answer)).await {
        Err(_) => Err("the connection stayed open for five seconds".to_owned()),
        Ok(Ok(0)) => Ok(()),
        Ok(Err(error)) if error.kind() == ErrorKind::ConnectionReset => Ok(()),
        Ok(Ok(read)) => Err(format!(
            "the proxy answered {:?}",
            String::from_utf8_lossy(&answer[..read])
        )),
        Ok(Err(error)) => Err(format!("the read failed with {error}")),
    }
}

#[tokio::test]
async fn a_head_past_the_bound_ends_the_connection() {
    let far = Fake::start(b"", b"").await;
    let proxy = start(settings(&[], far.addr)).await;

    let mut endless = TcpStream::connect(proxy.addr).await.unwrap();
    endless.write_all(&[b'a'; 9216]).await.unwrap();
    assert_eq!(ended(&mut endless).await, Ok(()));

    let (_client, head) = connect(proxy.addr, &far.addr.to_string()).await;
    assert!(
        head.starts_with("HTTP/1.1 200 "),
        "the CONNECT answered {head:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_head_that_stops_halfway_ends_the_connection_after_30_seconds() {
    let upstream = Fake::start(b"", b"").await;
    let proxy = start(settings(&[], upstream.addr)).await;

    let mut client = TcpStream::connect(proxy.addr).await.unwrap();
    let written = Instant::now();
    client
        .write_all(b"CONNECT 127.0.0.1:1 HTTP/1.1\r\n")
        .await
        .unwrap();
    // The test holds no timer, so the paused clock moves on to the proxy's own limit and no further.
    let mut answer = [0; 64];
    let read = within(client.read(&mut answer))
        .await
        .expect("the proxy ends the connection of a head that stops halfway");
    let waited = written.elapsed();

    assert!(
        matches!(read, Ok(0) | Err(_)),
        "the client read {read:?} behind half a head"
    );
    assert!(
        waited >= Duration::from_secs(30) && waited < Duration::from_secs(31),
        "the connection ended after {waited:?}"
    );
}

#[tokio::test]
async fn a_blank_line_in_two_writes_ends_the_head() {
    let echo = Fake::start(b"", b"").await;
    let proxy = start(settings(&[], echo.addr)).await;

    let mut client = TcpStream::connect(proxy.addr).await.unwrap();
    client
        .write_all(format!("CONNECT {} HTTP/1.1\r\n\r", echo.addr).as_bytes())
        .await
        .unwrap();
    // The pause lets the proxy read the first piece alone. Where one read takes both pieces after all, the test passes
    // without its proof and does not fail for it.
    sleep(Duration::from_millis(100)).await;
    client.write_all(b"\n").await.unwrap();

    let head = answer_head(&mut client).await;
    assert!(
        head.starts_with("HTTP/1.1 200 "),
        "the CONNECT answered {head:?}"
    );
}

#[tokio::test]
async fn the_allow_list_holds() {
    let far = Fake::start(b"", b"").await;

    let elsewhere = start(settings(&["10.0.0.0/8"], far.addr)).await;
    let mut outside = TcpStream::connect(elsewhere.addr).await.unwrap();
    assert_eq!(
        ended(&mut outside).await,
        Ok(()),
        "a source off the list was served"
    );

    let loopback = start(settings(&["127.0.0.0/8"], far.addr)).await;
    let (_client, head) = connect(loopback.addr, &far.addr.to_string()).await;
    assert!(
        head.starts_with("HTTP/1.1 200 "),
        "the CONNECT answered {head:?}"
    );

    let open = Settings {
        listen: "0.0.0.0:0".parse().unwrap(),
        ..settings(&[], far.addr)
    };
    match Proxy::bind(open).await {
        Err(StartError::OpenBind(listen)) => assert_eq!(listen.to_string(), "0.0.0.0:0"),
        Err(error) => panic!("the open bind failed for another reason: {error}"),
        Ok(proxy) => panic!("the proxy bound {} with no allow list", proxy.local_addr()),
    }
}

#[tokio::test]
async fn a_listener_beyond_loopback_refuses_a_name_that_resolves_to_loopback() {
    let upstream = Fake::start(b"", b"").await;
    let proxy = start_beyond_loopback(upstream.addr).await;
    // A port the test held and closed, so a connect that runs ahead of the check answers 502.
    let closed = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();

    let (_client, head) = connect(proxy.addr, &format!("localhost:{closed}")).await;
    assert!(
        head.starts_with("HTTP/1.1 403 "),
        "the CONNECT answered {head:?}"
    );
}
