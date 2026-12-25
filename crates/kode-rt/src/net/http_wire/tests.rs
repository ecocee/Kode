use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use super::*;

#[cfg(test)]
mod parse_tests {
    use super::*;

    fn parse(raw: &[u8]) -> Result<Request, ReadError> {
        read_request(&mut BufReader::new(raw))
    }

    fn rejected(raw: &[u8]) -> u16 {
        match parse(raw) {
            Err(ReadError::Reject(code, _)) => code,
            Err(ReadError::Closed) => panic!("connection was closed instead of rejected"),
            Ok(_) => panic!("request was accepted"),
        }
    }

    #[test]
    fn basic_get_keeps_alive() {
        let req = parse(b"GET /a?b=1 HTTP/1.1\r\nHost: x\r\n\r\n")
            .ok()
            .expect("parse");
        assert_eq!(req.method, "GET");
        assert_eq!(req.target, "/a?b=1");
        assert!(req.keep_alive);
    }

    #[test]
    fn http10_closes_unless_keep_alive() {
        let a = parse(b"GET / HTTP/1.0\r\n\r\n").ok().expect("parse");
        assert!(!a.keep_alive);
        let b = parse(b"GET / HTTP/1.0\r\nConnection: keep-alive\r\n\r\n")
            .ok()
            .expect("parse");
        assert!(b.keep_alive);
    }

    #[test]
    fn body_is_read_exactly() {
        let req = parse(b"POST / HTTP/1.1\r\nContent-Length: 3\r\n\r\nabcGET")
            .ok()
            .expect("parse");
        assert_eq!(req.body, b"abc");
    }

    #[test]
    fn bad_content_length_is_rejected() {
        assert_eq!(
            rejected(b"POST / HTTP/1.1\r\nContent-Length: abc\r\n\r\n"),
            400
        );
        assert_eq!(
            rejected(b"POST / HTTP/1.1\r\nContent-Length: -1\r\n\r\n"),
            400
        );
        assert_eq!(
            rejected(b"POST / HTTP/1.1\r\nContent-Length: 99999999999999999999999\r\n\r\n"),
            413
        );
        assert_eq!(
            rejected(b"POST / HTTP/1.1\r\nContent-Length: 8388609\r\n\r\n"),
            413
        );
        assert_eq!(
            rejected(b"POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n"),
            400
        );
    }

    #[test]
    fn smuggling_shapes_are_rejected() {
        assert_eq!(
            rejected(b"POST / HTTP/1.1\r\nContent-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n"),
            501
        );
        assert_eq!(rejected(b"GET / HTTP/1.1\r\nBad Name: x\r\n\r\n"), 400);
        assert_eq!(rejected(b"GET / HTTP/1.1\r\nX: a\x00b\r\n\r\n"), 400);
    }

    #[test]
    fn malformed_request_lines_are_rejected() {
        assert_eq!(rejected(b"GET /\r\n\r\n"), 400);
        assert_eq!(rejected(b"GET / HTTP/2.0\r\n\r\n"), 505);
        assert_eq!(rejected(b"BREW / HTTP/1.1\r\n\r\n"), 501);
        assert_eq!(rejected(b"GET nothing HTTP/1.1\r\n\r\n"), 400);
    }

    #[test]
    fn oversized_lines_and_headers_are_rejected() {
        let mut long = b"GET /".to_vec();
        long.extend(std::iter::repeat_n(b'a', MAX_REQUEST_LINE + 10));
        long.extend_from_slice(b" HTTP/1.1\r\n\r\n");
        assert_eq!(rejected(&long), 414);

        let mut big = b"GET / HTTP/1.1\r\n".to_vec();
        for i in 0..=MAX_HEADERS {
            big.extend_from_slice(format!("X-{i}: v\r\n").as_bytes());
        }
        big.extend_from_slice(b"\r\n");
        assert_eq!(rejected(&big), 431);
    }

    #[test]
    fn truncated_body_closes() {
        assert!(matches!(
            parse(b"POST / HTTP/1.1\r\nContent-Length: 10\r\n\r\nabc"),
            Err(ReadError::Closed)
        ));
    }

    #[test]
    fn two_requests_on_one_connection() {
        let mut r = BufReader::new(&b"GET /1 HTTP/1.1\r\n\r\nGET /2 HTTP/1.1\r\n\r\n"[..]);
        assert_eq!(read_request(&mut r).ok().expect("first").target, "/1");
        assert_eq!(read_request(&mut r).ok().expect("second").target, "/2");
    }

    #[test]
    fn response_head_cannot_be_injected() {
        let mut out = Vec::new();
        write_response(
            &mut out,
            99999,
            b"text/plain\r\nX-Evil: 1",
            b"hi",
            true,
            false,
        )
        .expect("write");
        let text = String::from_utf8(out).expect("utf8");
        assert!(text.starts_with("HTTP/1.1 500 "));
        assert!(!text.contains("X-Evil"));
        let mut empty = Vec::new();
        write_response(&mut empty, 204, b"", b"ignored", true, false).expect("write");
        assert!(!String::from_utf8(empty)
            .expect("utf8")
            .contains("Content-Length"));
    }
}

#[cfg(test)]
mod socket_tests {
    //! Real sockets, tiny timeouts. Assertions use generous upper bounds and never
    //! depend on two threads winning a race.
    use super::*;
    use std::time::Instant;

    fn start_server(workers: usize) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        for _ in 0..workers {
            let l = listener.try_clone().expect("clone");
            std::thread::spawn(move || {
                accept_loop(l, |s| {
                    serve_connection(s, |req| {
                        (
                            200,
                            format!("hi {} {}", req.target, req.body.len()).into_bytes(),
                            b"text/plain".to_vec(),
                        )
                    })
                })
            });
        }
        port
    }

    fn connect(port: u16) -> TcpStream {
        let s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        s.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        s
    }

    /// (status, body); `None` when the server closed the connection first.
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
    fn keep_alive_serves_many_requests_on_one_connection() {
        let port = start_server(2);
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        for i in 0..3 {
            write!(c, "GET /{i} HTTP/1.1\r\nHost: x\r\n\r\n").expect("write");
            let (status, body) = read_response(&mut r).expect("response");
            assert_eq!(status, 200);
            assert_eq!(body, format!("hi /{i} 0").into_bytes());
        }
    }

    #[test]
    fn connection_close_and_http10_close_the_socket() {
        let port = start_server(2);
        for raw in [
            "GET /a HTTP/1.1\r\nConnection: close\r\n\r\n",
            "GET /a HTTP/1.0\r\n\r\n",
        ] {
            let mut c = connect(port);
            let mut r = BufReader::new(c.try_clone().expect("clone"));
            c.write_all(raw.as_bytes()).expect("write");
            assert_eq!(read_response(&mut r).expect("response").0, 200);
            assert!(is_closed(&mut r), "server must close after: {raw:?}");
        }
    }

    #[test]
    fn head_has_headers_but_no_body() {
        let port = start_server(1);
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        c.write_all(b"HEAD /x HTTP/1.1\r\n\r\nGET /y HTTP/1.1\r\n\r\n")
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
        // The next bytes must be the second response, not a body for HEAD.
        let (status, body) = read_response(&mut r).expect("second response");
        assert_eq!(status, 200);
        assert_eq!(body, b"hi /y 0");
    }

    #[test]
    fn oversized_body_gets_413_and_close() {
        let port = start_server(1);
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        c.write_all(b"POST / HTTP/1.1\r\nContent-Length: 99999999\r\n\r\n")
            .expect("write");
        assert_eq!(read_response(&mut r).expect("response").0, 413);
        assert!(is_closed(&mut r));
    }

    #[test]
    fn malformed_request_gets_400() {
        let port = start_server(1);
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        c.write_all(b"this is not http\r\n\r\n").expect("write");
        assert_eq!(read_response(&mut r).expect("response").0, 400);
    }

    #[test]
    fn client_disconnect_mid_body_does_not_wedge_the_worker() {
        let port = start_server(1);
        {
            let mut c = connect(port);
            c.write_all(b"POST / HTTP/1.1\r\nContent-Length: 10\r\n\r\nabc")
                .expect("write");
        } // dropped: the server sees EOF in the middle of the body
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        c.write_all(b"GET /ok HTTP/1.1\r\n\r\n").expect("write");
        assert_eq!(read_response(&mut r).expect("served").0, 200);
    }

    #[test]
    fn idle_connections_release_their_workers() {
        // Two workers, both occupied by idle clients. A third client must still be
        // served once the idle timeout frees a worker, not wait forever.
        let port = start_server(2);
        let _idle1 = connect(port);
        let _idle2 = connect(port);
        let started = Instant::now();
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        c.write_all(b"GET /late HTTP/1.1\r\n\r\n").expect("write");
        let (status, _) = read_response(&mut r).expect("served after idle timeout");
        assert_eq!(status, 200);
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn slow_headers_are_cut_off() {
        let port = start_server(1);
        let mut c = connect(port);
        let mut r = BufReader::new(c.try_clone().expect("clone"));
        let started = Instant::now();
        c.write_all(b"GET / HTTP/1.1\r\nX-Slow: ").expect("write"); // never finished
        assert!(
            is_closed(&mut r),
            "the server must give up on a stalled request"
        );
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn many_concurrent_clients_are_all_served() {
        let port = start_server(4);
        let handles: Vec<_> = (0..16)
            .map(|i| {
                std::thread::spawn(move || {
                    let mut c = connect(port);
                    let mut r = BufReader::new(c.try_clone().expect("clone"));
                    for j in 0..5 {
                        write!(c, "GET /{i}-{j} HTTP/1.1\r\n\r\n").expect("write");
                        let (status, body) = read_response(&mut r).expect("response");
                        assert_eq!(status, 200);
                        assert_eq!(body, format!("hi /{i}-{j} 0").into_bytes());
                    }
                    // Close politely so the worker is freed at once.
                    write!(c, "GET /bye HTTP/1.1\r\nConnection: close\r\n\r\n").expect("write");
                    read_response(&mut r).expect("last");
                })
            })
            .collect();
        for h in handles {
            h.join().expect("client thread");
        }
    }
}

#[cfg(test)]
mod worker_count_tests {
    use super::*;

    #[test]
    fn worker_count_uses_a_safe_default_for_io_bound_servers() {
        assert_eq!(worker_count_with(None, 1), 4);
        assert_eq!(worker_count_with(None, 2), 4);
        assert_eq!(worker_count_with(Some("3".to_string()), 1), 3);
        assert_eq!(worker_count_with(Some("0".to_string()), 8), 8);
    }
}
