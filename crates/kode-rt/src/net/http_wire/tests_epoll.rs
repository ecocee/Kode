#[cfg(target_os = "linux")]
use std::io::{BufRead, BufReader};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use rustls::{ServerConfig, ServerConnection, StreamOwned};

use super::*;

#[cfg(all(test, target_os = "linux"))]
mod epoll_tests {
    //! The real `event_loop` over real sockets.
    use super::*;

    use std::time::Instant;

    fn start() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            event_loop(listener, |req| {
                if req.target == "/panic" {
                    panic!("handler exploded");
                }
                if req.target == "/large" {
                    return (200, vec![b'x'; 4 * 1024 * 1024], b"text/plain".to_vec());
                }
                (
                    200,
                    format!("hi {} {}", req.target, req.body.len()).into_bytes(),
                    b"text/plain".to_vec(),
                )
            })
        });
        port
    }

    fn connect(port: u16) -> TcpStream {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(s) => {
                    s.set_read_timeout(Some(Duration::from_secs(5)))
                        .expect("timeout");
                    return s;
                }
                Err(e) if Instant::now() > deadline => panic!("server did not start: {e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    fn read_response(r: &mut BufReader<TcpStream>) -> Option<(u16, Vec<u8>)> {
        let mut status_line = String::new();
        if r.read_line(&mut status_line).ok()? == 0 {
            return None;
        }
        let status: u16 = status_line.split(' ').nth(1)?.parse().ok()?;
        let mut len = 0usize;
        loop {
            let mut h = String::new();
            r.read_line(&mut h).ok()?;
            let h = h.trim_end();
            if h.is_empty() {
                break;
            }
            if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().ok()?;
            }
        }
        let mut body = vec![0u8; len];
        r.read_exact(&mut body).ok()?;
        Some((status, body))
    }

    fn is_closed(r: &mut BufReader<TcpStream>) -> bool {
        let mut b = [0u8; 1];
        matches!(r.read(&mut b), Ok(0) | Err(_))
    }

    #[test]
    fn keep_alive_and_pipelining() {
        let port = start();
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        write!(c, "GET /a HTTP/1.1\r\n\r\n").expect("write");
        assert_eq!(read_response(&mut r).expect("a").1, b"hi /a 0");
        // Three requests in one packet are answered in order.
        c.write_all(b"GET /1 HTTP/1.1\r\n\r\nGET /2 HTTP/1.1\r\n\r\nGET /3 HTTP/1.1\r\n\r\n")
            .expect("write");
        for i in 1..=3 {
            let (status, body) = read_response(&mut r).expect("pipelined");
            assert_eq!(status, 200);
            assert_eq!(body, format!("hi /{i} 0").into_bytes());
        }
    }

    #[test]
    fn request_split_across_packets() {
        let port = start();
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        c.write_all(b"GET /sp").expect("write");
        std::thread::sleep(Duration::from_millis(50));
        c.write_all(b"lit HTTP/1.1\r\nHo").expect("write");
        std::thread::sleep(Duration::from_millis(50));
        c.write_all(b"st: x\r\n\r\n").expect("write");
        assert_eq!(read_response(&mut r).expect("split").1, b"hi /split 0");
    }

    #[test]
    fn body_arriving_in_chunks() {
        let port = start();
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        c.write_all(b"POST /big HTTP/1.1\r\nContent-Length: 100000\r\n\r\n")
            .expect("write");
        for _ in 0..10 {
            c.write_all(&[b'z'; 10_000]).expect("write");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(read_response(&mut r).expect("big").1, b"hi /big 100000");
        // The connection is still usable afterwards.
        c.write_all(b"GET /after HTTP/1.1\r\n\r\n").expect("write");
        assert_eq!(read_response(&mut r).expect("after").1, b"hi /after 0");
    }

    #[test]
    fn head_has_no_body_and_close_is_honoured() {
        let port = start();
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        c.write_all(b"HEAD /x HTTP/1.1\r\n\r\nGET /y HTTP/1.1\r\nConnection: close\r\n\r\n")
            .expect("write");
        let mut line = String::new();
        r.read_line(&mut line).expect("status");
        assert!(line.starts_with("HTTP/1.1 200"));
        loop {
            line.clear();
            r.read_line(&mut line).expect("header");
            if line == "\r\n" {
                break;
            }
        }
        let (status, body) = read_response(&mut r).expect("second");
        assert_eq!(status, 200);
        assert_eq!(body, b"hi /y 0");
        assert!(is_closed(&mut r));
    }

    #[test]
    fn bad_requests_are_rejected_then_closed() {
        let port = start();
        for (raw, code) in [
            (&b"this is not http\r\n\r\n"[..], 400),
            (
                &b"POST / HTTP/1.1\r\nContent-Length: 99999999\r\n\r\n"[..],
                413,
            ),
            (
                &b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n"[..],
                501,
            ),
        ] {
            let mut c = connect(port);
            let mut r = BufReader::new(c.try_clone().expect("clone"));
            c.write_all(raw).expect("write");
            assert_eq!(read_response(&mut r).expect("response").0, code);
            assert!(is_closed(&mut r));
        }
    }

    #[test]
    fn endless_request_line_is_rejected() {
        let port = start();
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        let junk = vec![b'a'; MAX_REQUEST_LINE + 100];
        c.write_all(b"GET /").expect("write");
        c.write_all(&junk).expect("write");
        assert_eq!(read_response(&mut r).expect("response").0, 414);
    }

    #[test]
    fn idle_connections_do_not_block_others() {
        let port = start();
        let _idle: Vec<_> = (0..200).map(|_| connect(port)).collect();
        let started = Instant::now();
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        c.write_all(b"GET /late HTTP/1.1\r\n\r\n").expect("write");
        assert_eq!(read_response(&mut r).expect("served").0, 200);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn client_disconnect_mid_body_is_harmless() {
        let port = start();
        {
            let mut c = connect(port);
            c.write_all(b"POST / HTTP/1.1\r\nContent-Length: 10\r\n\r\nabc")
                .expect("write");
        }
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        c.write_all(b"GET /ok HTTP/1.1\r\n\r\n").expect("write");
        assert_eq!(read_response(&mut r).expect("served").0, 200);
    }

    #[test]
    fn handler_panic_costs_one_connection_not_the_server() {
        let port = start();
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        c.write_all(b"GET /panic HTTP/1.1\r\n\r\n").expect("write");
        assert_eq!(read_response(&mut r).expect("500").0, 500);
        assert!(is_closed(&mut r));
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        c.write_all(b"GET /ok HTTP/1.1\r\n\r\n").expect("write");
        assert_eq!(read_response(&mut r).expect("served").0, 200);
    }

    #[test]
    fn slow_reader_gets_a_large_response_intact() {
        let port = start();
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        c.write_all(b"GET /large HTTP/1.1\r\n\r\n").expect("write");
        // Do not read for a while: the server must park the rest and keep going.
        let mut other = connect(port);
        let mut other_r = BufReader::new(other.try_clone().expect("clone"));
        other
            .write_all(b"GET /fast HTTP/1.1\r\n\r\n")
            .expect("write");
        assert_eq!(read_response(&mut other_r).expect("fast").1, b"hi /fast 0");
        std::thread::sleep(Duration::from_millis(300));
        let (status, body) = read_response(&mut r).expect("large");
        assert_eq!(status, 200);
        assert_eq!(body.len(), 4 * 1024 * 1024);
        assert!(body.iter().all(|&b| b == b'x'));
        // And the same connection keeps working after the flush.
        c.write_all(b"GET /next HTTP/1.1\r\n\r\n").expect("write");
        assert_eq!(read_response(&mut r).expect("next").1, b"hi /next 0");
    }

    #[test]
    fn many_concurrent_clients_are_all_served() {
        let port = start();
        let handles: Vec<_> = (0..64)
            .map(|i| {
                std::thread::spawn(move || {
                    let mut c = connect(port);
                    let mut r = BufReader::new(c.try_clone().expect("clone"));
                    for j in 0..20 {
                        write!(c, "GET /{i}-{j} HTTP/1.1\r\n\r\n").expect("write");
                        let (status, body) = read_response(&mut r).expect("response");
                        assert_eq!(status, 200);
                        assert_eq!(body, format!("hi /{i}-{j} 0").into_bytes());
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().expect("client thread");
        }
    }
}

#[cfg(test)]
mod tls_server_tests {
    use super::*;

    const CERT: &[u8] = include_bytes!("../../../tests/fixtures/localhost.der");
    const KEY: &[u8] = include_bytes!("../../../tests/fixtures/localhost-key.der");

    fn tls_server_config() -> Arc<ServerConfig> {
        Arc::new(
            ServerConfig::builder()
                .with_no_client_auth()
                .with_single_cert(
                    vec![rustls::pki_types::CertificateDer::from(CERT.to_vec())],
                    rustls::pki_types::PrivateKeyDer::Pkcs8(
                        rustls::pki_types::PrivatePkcs8KeyDer::from(KEY.to_vec()),
                    ),
                )
                .expect("the fixture certificate"),
        )
    }

    fn read_tls_response<R: Read>(stream: &mut R) -> (u16, String) {
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).expect("response head");
            head.push(byte[0]);
        }
        let text = String::from_utf8_lossy(&head).to_string();
        let status: u16 = text
            .split_whitespace()
            .nth(1)
            .expect("status")
            .parse()
            .expect("status code");
        let len: usize = text
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: "))
            .expect("Content-Length")
            .trim()
            .parse()
            .expect("length");
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body).expect("response body");
        (status, String::from_utf8_lossy(&body).to_string())
    }

    /// The TLS path frames requests itself; keep-alive must work like plaintext.
    #[test]
    fn tls_serves_two_requests_on_one_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            let (socket, _) = listener.accept().expect("accept");
            let session = ServerConnection::new(tls_server_config()).expect("session");
            let mut tls = StreamOwned::new(session, socket);
            while tls.conn.is_handshaking() {
                if tls.conn.complete_io(&mut tls.sock).is_err() {
                    return;
                }
            }
            let _ = tls.sock.set_read_timeout(Some(Duration::from_secs(5)));
            serve_stream(tls, |req| {
                (
                    200,
                    format!("tls {}", req.target).into_bytes(),
                    b"text/plain".to_vec(),
                )
            });
        });

        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(rustls::pki_types::CertificateDer::from(CERT.to_vec()))
            .expect("the fixture root");
        let config = crate::net::tls::client_config_with_roots(roots);
        let socket = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        let _ = socket.set_read_timeout(Some(Duration::from_secs(5)));
        let mut tls = crate::net::tls::Transport::plain(socket)
            .upgrade_with("localhost", config)
            .expect("handshake");

        for target in ["/one", "/two"] {
            let request = format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n");
            tls.write_all(request.as_bytes()).expect("write");
            tls.flush().expect("flush");
            let (status, body) = read_tls_response(&mut tls);
            assert_eq!(status, 200, "request {target}");
            assert_eq!(body, format!("tls {target}"), "request {target}");
        }
    }

    #[test]
    fn over_cap_returns_503() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            event_loop_with_cap(
                listener,
                |_req| (200, b"text/plain".to_vec(), b"ok".to_vec()),
                1,
            );
        });
        // Hold one keep-alive connection open and prove the server accepted it
        // before opening the second connection (avoids a sleep race).
        use std::io::{Read, Write};
        let mut held = std::net::TcpStream::connect(addr).unwrap();
        held.set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        held.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        let mut ack = [0u8; 64];
        let n = held.read(&mut ack).unwrap();
        assert!(
            ack[..n].starts_with(b"HTTP/1.1 200"),
            "expected 200 on held connection, got: {}",
            String::from_utf8_lossy(&ack[..n])
        );

        let mut shed = std::net::TcpStream::connect(addr).unwrap();
        shed.set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut buf = Vec::new();
        let _ = shed.read_to_end(&mut buf);
        assert!(
            buf.starts_with(b"HTTP/1.1 503"),
            "expected 503, got: {}",
            String::from_utf8_lossy(&buf)
        );
    }
}
