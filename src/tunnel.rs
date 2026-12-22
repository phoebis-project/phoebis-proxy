//! Where a target's bytes go, the connection there and the copy between the two sockets.

use std::fmt;
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::task::{ready, Context, Poll};
use std::time::Duration;

use socket2::SockRef;
use tokio::io::{copy, AsyncWrite, AsyncWriteExt};
use tokio::net::{lookup_host, TcpStream};
use tokio::time::{sleep, timeout, Sleep};

use crate::config::{without_root, Upstream};

/// How long the connection to a destination may take, the lookup of its name included.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a write toward a socket of a tunnel may wait while the socket takes no byte, each byte it takes starting
/// the wait again. While a peer reads nothing, the copy toward it waits in its write and stops reading the other side,
/// so a close or a failed keepalive there goes unseen, and this limit is what ends the tunnel. A read waits for a peer
/// with nothing to send, such as an event stream that idles for hours, so a read has no limit.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// The two hosts whose port 443 goes to the router's feature listener. The router's certificate authority is
/// bound to the same two names, so a third name here would get no certificate there.
const FEATURE_HOSTS: [&str; 2] = ["api.anthropic.com", "mcp-proxy.anthropic.com"];

/// Where a target's bytes go, and whether that is the upstream.
pub(crate) struct Destination<'a> {
    pub(crate) host: &'a str,
    pub(crate) port: u16,
    pub(crate) is_upstream: bool,
}

/// Where a target's bytes go: the upstream's host and port for a feature host on port 443, compared without case and
/// without a trailing dot, and the target itself for each other target. A tunnel of a feature host to itself would let
/// the client finish its TLS with the real host and send it the router key.
pub(crate) fn destination<'a>(host: &'a str, port: u16, upstream: &'a Upstream) -> Destination<'a> {
    let name = without_root(host);
    if port == 443
        && FEATURE_HOSTS
            .iter()
            .any(|feature| feature.eq_ignore_ascii_case(name))
    {
        Destination {
            host: &upstream.host,
            port: upstream.port,
            is_upstream: true,
        }
    } else {
        Destination {
            host,
            port,
            is_upstream: false,
        }
    }
}

/// Why a destination got no connection.
pub(crate) enum ConnectError {
    /// The lookup or the connection failed.
    Failed(io::Error),
    /// Each address of the host is one that `is_local` names.
    Refused,
}

impl From<io::Error> for ConnectError {
    fn from(error: io::Error) -> ConnectError {
        ConnectError::Failed(error)
    }
}

/// Whether an address reaches the proxy's own machine or its link: a loopback, link-local or unspecified address, an
/// IPv4-mapped one read as its IPv4 address.
fn is_local(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(address) => {
            address.is_loopback() || address.is_link_local() || address.is_unspecified()
        }
        IpAddr::V6(address) => {
            address.is_loopback() || address.is_unicast_link_local() || address.is_unspecified()
        }
    }
}

/// The addresses that `is_local` does not name, in their order, or the refusal where it names each of them.
fn without_local(mut addresses: Vec<SocketAddr>) -> Result<Vec<SocketAddr>, ConnectError> {
    addresses.retain(|address| !is_local(address.ip()));
    if addresses.is_empty() {
        return Err(ConnectError::Refused);
    }
    Ok(addresses)
}

/// Connects to a destination within `CONNECT_TIMEOUT`. With `refuse_local` it connects to no address that `is_local`
/// names.
pub(crate) async fn connect(
    host: &str,
    port: u16,
    refuse_local: bool,
) -> Result<TcpStream, ConnectError> {
    let attempt = async {
        // The one lookup of the host: the connect takes the addresses that passed, since a second lookup could answer
        // another address than the one checked.
        let mut addresses: Vec<SocketAddr> = lookup_host((host, port)).await?.collect();
        // A lookup that answers no address is a failed connect and no refusal, so the empty list goes on to the
        // connect, which fails with its own error.
        if refuse_local && !addresses.is_empty() {
            addresses = without_local(addresses)?;
        }
        Ok(TcpStream::connect(addresses.as_slice()).await?)
    };
    timeout(CONNECT_TIMEOUT, attempt).await.unwrap_or_else(|_| {
        Err(ConnectError::Failed(io::Error::new(
            io::ErrorKind::TimedOut,
            "the connection attempt timed out",
        )))
    })
}

/// How a tunnel ended: the copy that ended first, and its error where it ended by one.
pub(crate) struct End {
    copy: CopyFrom,
    error: Option<io::Error>,
}

/// A copy, by the side it reads. Its error can come from its read or from its write toward the other side, and
/// `tokio::io::copy` does not say which, so an end names the copy and blames neither side.
enum CopyFrom {
    Client,
    FarSide,
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let side = match self.copy {
            CopyFrom::Client => "the client",
            CopyFrom::FarSide => "the far side",
        };
        write!(f, "ended by the copy from {side}")?;
        if let Some(error) = &self.error {
            write!(f, " ({error})")?;
        }
        Ok(())
    }
}

/// Sends `early`, the bytes the client wrote behind its head, to the far side, then copies bytes both ways until one
/// side ends or a write toward one side takes no byte for `WRITE_TIMEOUT`.
pub(crate) async fn carry(mut client: TcpStream, mut far: TcpStream, early: &[u8]) -> End {
    for stream in [&client, &far] {
        // A tunnel has no idle limit, so keepalive is what ends one whose peer died without a close. A socket that
        // refuses either option still carries its bytes, so a refusal is no reason to end the tunnel.
        let _ = SockRef::from(stream).set_keepalive(true);
        // Each piece goes on as it arrives, where Nagle's wait for an acknowledgment would hold a short event back.
        let _ = stream.set_nodelay(true);
    }
    let (mut client_read, client_write) = client.split();
    let (mut far_read, far_write) = far.split();
    let mut client_write = Limited::new(client_write);
    let mut far_write = Limited::new(far_write);
    if let Err(error) = far_write.write_all(early).await {
        return End {
            copy: CopyFrom::Client,
            error: Some(error),
        };
    }
    // The first copy to end, by a close or by an error, ends the tunnel: both sockets drop on the return, so the other
    // side reads its end, and nothing its peer sends after that is carried.
    let (copy, ended) = tokio::select! {
        ended = copy(&mut client_read, &mut far_write) => (CopyFrom::Client, ended),
        ended = copy(&mut far_read, &mut client_write) => (CopyFrom::FarSide, ended),
    };
    End {
        copy,
        error: ended.err(),
    }
}

/// A write half whose write fails once it has waited `WRITE_TIMEOUT` with no byte taken.
struct Limited<W> {
    inner: W,
    /// The end of the write's current wait, set where the write first waits and dropped once the socket takes a byte.
    stall: Option<Pin<Box<Sleep>>>,
}

impl<W> Limited<W> {
    fn new(inner: W) -> Limited<W> {
        Limited { inner, stall: None }
    }
}

impl<W: AsyncWrite + Unpin> AsyncWrite for Limited<W> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        if let Poll::Ready(written) = Pin::new(&mut this.inner).poll_write(cx, bytes) {
            this.stall = None;
            return Poll::Ready(written);
        }
        let stall = this
            .stall
            .get_or_insert_with(|| Box::pin(sleep(WRITE_TIMEOUT)));
        ready!(stall.as_mut().poll(cx));
        // The words tell this limit apart from the system's own `TimedOut`, which a socket that died under keepalive
        // fails with.
        Poll::Ready(Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("the socket took no byte for {WRITE_TIMEOUT:?}"),
        )))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use tokio::io::repeat;
    use tokio::net::TcpListener;
    use tokio::sync::oneshot;

    use super::*;

    /// Two ends of one loopback connection. The accept takes the connection of this pair alone, so a stray one, as a
    /// port scanner opens, is passed over.
    async fn socket_pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let near = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        loop {
            let (other, peer) = listener.accept().await.unwrap();
            if peer == near.local_addr().unwrap() {
                return (near, other);
            }
        }
    }

    #[test]
    fn a_feature_host_with_a_root_dot_goes_to_the_upstream() {
        let upstream = Upstream {
            host: "router.example".to_string(),
            port: 8443,
        };
        let to = destination("API.Anthropic.com.", 443, &upstream);
        assert_eq!((to.host, to.port), ("router.example", 8443));
    }

    #[test]
    fn a_feature_host_on_another_port_goes_to_itself() {
        let upstream = Upstream {
            host: "router.example".to_string(),
            port: 8443,
        };
        let to = destination("api.anthropic.com", 8443, &upstream);
        assert_eq!((to.host, to.port), ("api.anthropic.com", 8443));
    }

    #[test]
    fn loopback_link_local_and_unspecified_addresses_are_local() {
        assert!(is_local("127.0.0.1".parse().unwrap()));
        assert!(is_local("::1".parse().unwrap()));
        assert!(is_local("169.254.169.254".parse().unwrap()));
        assert!(is_local("fe80::1".parse().unwrap()));
        assert!(is_local("0.0.0.0".parse().unwrap()));
        assert!(is_local("::".parse().unwrap()));
        assert!(is_local("::ffff:127.0.0.1".parse().unwrap()));
        assert!(!is_local("10.0.0.1".parse().unwrap()));
    }

    #[test]
    fn a_name_keeps_the_addresses_that_are_not_local() {
        let addresses = vec![
            "127.0.0.1:443".parse().unwrap(),
            "10.0.0.1:443".parse().unwrap(),
            "[::1]:443".parse().unwrap(),
            "10.0.0.2:443".parse().unwrap(),
        ];
        assert_eq!(
            without_local(addresses).ok(),
            Some(vec![
                "10.0.0.1:443".parse().unwrap(),
                "10.0.0.2:443".parse().unwrap(),
            ])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_write_past_the_limit_ends_the_tunnel_with_the_limits_own_error() {
        let (mut client, client_side) = socket_pair().await;
        // The far side's end stays open and unread, so the tunnel's write toward it stands once the buffers are full.
        let (far_side, _unread) = socket_pair().await;
        tokio::spawn(async move { copy(&mut repeat(0), &mut client).await });
        // The bound is a thread's, since a timer of the test would be one more point for the paused clock to move on
        // to.
        let (expired, expiry) = oneshot::channel::<()>();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(5));
            let _ = expired.send(());
        });

        let end = tokio::select! {
            end = carry(client_side, far_side, b"") => end,
            _ = expiry => panic!("the tunnel still stood after five seconds of real time"),
        };

        assert!(matches!(end.copy, CopyFrom::Client));
        let error = end.error.as_ref().expect("the end holds the copy's error");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        // Neither a bare kind nor an error of the system holds an inner error.
        let own = error.get_ref().expect("the error has words of its own");
        let text = end.to_string();
        assert!(
            text.contains(&own.to_string()),
            "the end {text:?} leaves its error out"
        );
    }
}
