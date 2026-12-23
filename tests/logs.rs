//! The log and the exit status of the built binary. The log is read from its standard error, since the library has no
//! other reader of it.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{self, Command, Stdio};
use std::sync::mpsc;
use std::thread;

use common::BOUND;

/// The built binary as a child process on `127.0.0.1:0`. The drop ends the process, so a failed assertion leaves
/// none behind.
struct Child {
    process: process::Child,
    lines: mpsc::Receiver<String>,
}

impl Child {
    /// Starts the binary with `router.example:8443` as its upstream, a name no test connects to.
    fn start(level: &str) -> Child {
        Child::with_upstream(level, "router.example:8443")
    }

    fn with_upstream(level: &str, upstream: &str) -> Child {
        let mut process = Command::new(env!("CARGO_BIN_EXE_phoebis-proxy"))
            .args([
                "--listen",
                "127.0.0.1:0",
                "--upstream",
                upstream,
                "--log-level",
                level,
            ])
            // An allow list in the environment of the run would close the test's own connection.
            .env_remove("PHOEBIS_PROXY_ALLOW")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the binary starts");
        let stderr = process.stderr.take().unwrap();
        let (send, lines) = mpsc::channel();
        // The reads run on a thread of their own, so a child that writes no start line fails the test within the
        // bound instead of hanging it.
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    return;
                }
            }
        });
        Child { process, lines }
    }

    /// The listen address: the one token of the start line that reads as a socket address. The line puts a comma
    /// behind the address, so the split is at spaces and commas.
    fn listen_address(&self) -> SocketAddr {
        let line = self
            .lines
            .recv_timeout(BOUND)
            .expect("the binary writes its start line within five seconds");
        line.split([' ', ','])
            .find_map(|token| token.parse().ok())
            .unwrap_or_else(|| panic!("the start line {line:?} holds no socket address"))
    }

    /// Ends the process and answers the lines it wrote behind the start line.
    fn end(&mut self) -> String {
        self.process.kill().expect("the binary ends");
        self.process.wait().unwrap();
        self.lines.iter().collect::<Vec<_>>().join("\n")
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Writes `request` to the proxy and reads the answer up to the close behind it.
fn answer(proxy: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(proxy).unwrap();
    stream.set_read_timeout(Some(BOUND)).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = Vec::new();
    stream
        .read_to_end(&mut answer)
        .expect("the proxy answers and closes the connection within five seconds");
    String::from_utf8(answer).unwrap()
}

#[test]
fn the_debug_log_holds_no_part_of_a_refused_request() {
    let mut child = Child::start("debug");
    let proxy = child.listen_address();

    let answer = answer(
        proxy,
        "GET http://refused.example/albums?search=holiday-photos HTTP/1.1\r\nHost: refused.example\r\n\r\n",
    );
    assert!(
        answer.starts_with("HTTP/1.1 405 "),
        "the request answered {answer:?}"
    );
    let log = child.end();

    assert!(
        !log.contains("refused.example"),
        "the log holds the host: {log:?}"
    );
    assert!(!log.contains("/albums"), "the log holds the path: {log:?}");
    assert!(
        !log.contains("holiday-photos"),
        "the log holds the query: {log:?}"
    );
}

#[test]
fn the_info_log_holds_no_destination_of_a_failed_connect() {
    // A port the test held and closed. The IPv4 bind works on a machine without IPv6 too, where the connect to the
    // IPv6 loopback address fails as well.
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut child = Child::start("info");
    let proxy = child.listen_address();

    let target = format!("[::1]:{closed}");
    let answer = answer(
        proxy,
        &format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n"),
    );
    assert!(
        answer.starts_with("HTTP/1.1 502 "),
        "the CONNECT answered {answer:?}"
    );
    let log = child.end();

    assert!(!log.contains("::1"), "the log holds the target: {log:?}");
}

#[test]
fn the_info_log_reports_the_upstream_for_a_feature_host_alone() {
    // A port the test held and closed.
    let upstream = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let log_of = |target: &str| {
        let mut child = Child::with_upstream("info", &upstream);
        let answer = answer(
            child.listen_address(),
            &format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n"),
        );
        assert!(
            answer.starts_with("HTTP/1.1 502 "),
            "the CONNECT to {target} answered {answer:?}"
        );
        child.end()
    };

    let feature_host = log_of("api.anthropic.com:443");
    assert!(
        feature_host.contains("cannot reach the upstream"),
        "the log of the feature host holds no such line: {feature_host:?}"
    );
    let direct = log_of(&upstream);
    assert!(
        !direct.contains("cannot reach the upstream"),
        "a target at the upstream's own address wrote the line: {direct:?}"
    );
}

#[test]
fn the_debug_log_names_the_side_whose_close_ended_a_tunnel() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let far = listener.local_addr().unwrap();
    thread::spawn(move || {
        for mut stream in listener.incoming().map_while(Result::ok) {
            // The close follows a read of each byte the test sends, so it carries no reset. A connection that sends
            // nothing, as a port scanner or a monitoring daemon opens, waits in its read and holds up no other.
            thread::spawn(move || {
                let _ = stream.read_exact(&mut [0; 2]);
            });
        }
    });
    let child = Child::start("debug");
    let proxy = child.listen_address();

    let mut client = TcpStream::connect(proxy).unwrap();
    client.set_read_timeout(Some(BOUND)).unwrap();
    client
        .write_all(format!("CONNECT {far} HTTP/1.1\r\nHost: {far}\r\n\r\n").as_bytes())
        .unwrap();
    let mut status = [0; 13];
    client
        .read_exact(&mut status)
        .expect("the proxy answers the CONNECT within five seconds");
    assert_eq!(&status, b"HTTP/1.1 200 ");
    client.write_all(b"go").unwrap();

    // The proxy closes the client's socket ahead of the line, so a wait for that close and a kill behind it could lose
    // the line.
    let line = child
        .lines
        .recv_timeout(BOUND)
        .expect("the proxy writes the tunnel's line within five seconds");
    assert!(
        line.contains("the far side"),
        "the line names another end: {line:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_termination_signal_ends_the_binary_with_status_0() {
    let mut child = Child::start("info");
    // The binary writes its start line once its signal handlers stand.
    child.listen_address();

    // The standard library sends no signal other than SIGKILL.
    let sent = Command::new("sh")
        .args(["-c", "kill -s TERM \"$0\""])
        .arg(child.process.id().to_string())
        .status()
        .expect("the shell starts");
    assert!(sent.success(), "the signal was not sent: {sent}");

    // The process holds the one write end of its standard error, so the lines end when it does.
    assert_eq!(
        child.lines.recv_timeout(BOUND),
        Err(mpsc::RecvTimeoutError::Disconnected),
        "the binary still ran or wrote a line after the signal"
    );
    let status = child.process.wait().unwrap();
    assert_eq!(status.code(), Some(0), "the binary ended with {status}");
}
