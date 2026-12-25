use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use rustls::{ServerConfig, ServerConnection, StreamOwned};

use super::codec::{read_request, write_response, IDLE_TIMEOUT, READ_TIMEOUT, WRITE_TIMEOUT};
use super::{
    raise_backlog, ActiveGuard, ReadError, Request, MAX_ACTIVE_CONNECTIONS, MAX_BODY,
    MAX_HEADER_BYTES, MAX_REQUESTS_PER_CONNECTION,
};

pub(crate) fn serve_connection<F>(stream: TcpStream, mut dispatch: F)
where
    F: FnMut(&Request) -> (i64, Vec<u8>, Vec<u8>),
{
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let Ok(read_half) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::with_capacity(8 * 1024, read_half);
    let mut out = stream;

    for served in 1..=MAX_REQUESTS_PER_CONNECTION {
        let _ = reader.get_ref().set_read_timeout(Some(IDLE_TIMEOUT));
        match reader.fill_buf() {
            Ok(buf) if !buf.is_empty() => {}
            _ => return,
        }
        let _ = reader.get_ref().set_read_timeout(Some(READ_TIMEOUT));

        let req = match read_request(&mut reader) {
            Ok(r) => r,
            Err(ReadError::Closed) => return,
            Err(ReadError::Reject(code, msg)) => {
                let _ = write_response(
                    &mut out,
                    i64::from(code),
                    b"text/plain; charset=utf-8",
                    msg.as_bytes(),
                    false,
                    false,
                );
                return;
            }
        };
        let keep = req.keep_alive && served < MAX_REQUESTS_PER_CONNECTION;
        let (status, body, ctype) = dispatch(&req);
        if write_response(&mut out, status, &ctype, &body, keep, req.method == "HEAD").is_err()
            || !keep
        {
            return;
        }
    }
}

/// One framed request: either a complete request and how many bytes it used, a
/// rejection to answer with, or a closed stream.
enum Framed {
    Ready(Request, usize),
    Reject(u16, &'static str),
    Closed,
}

/// Parse a complete request out of `buf`, reading more bytes until it is whole.
///
/// `read_request` needs a `BufRead`; a cursor over the buffer reports "closed"
/// when the request is merely incomplete, which is why the read loop retries.
fn next_request<S: Read>(stream: &mut S, buf: &mut Vec<u8>) -> Framed {
    loop {
        if !buf.is_empty() {
            let mut cursor = Cursor::new(&buf[..]);
            match read_request(&mut cursor) {
                Ok(req) => return Framed::Ready(req, cursor.position() as usize),
                Err(ReadError::Reject(code, msg)) => return Framed::Reject(code, msg),
                Err(ReadError::Closed) => {}
            }
            if buf.len() > MAX_HEADER_BYTES + MAX_BODY {
                return Framed::Reject(413, "the request is too large");
            }
        }
        let mut chunk = [0u8; 8 * 1024];
        match stream.read(&mut chunk) {
            Ok(0) => return Framed::Closed,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(_) => return Framed::Closed,
        }
    }
}

/// Serve HTTP on an established blocking stream. Read and write share one
/// object, so requests are framed into a private buffer first.
pub(crate) fn serve_stream<S, F>(mut stream: S, mut dispatch: F)
where
    S: Read + Write,
    F: FnMut(&Request) -> (i64, Vec<u8>, Vec<u8>),
{
    let mut buf = Vec::new();
    for served in 1..=MAX_REQUESTS_PER_CONNECTION {
        match next_request(&mut stream, &mut buf) {
            Framed::Ready(req, used) => {
                buf.drain(..used);
                let keep = req.keep_alive && served < MAX_REQUESTS_PER_CONNECTION;
                let (status, body, ctype) = dispatch(&req);
                if write_response(
                    &mut stream,
                    status,
                    &ctype,
                    &body,
                    keep,
                    req.method == "HEAD",
                )
                .is_err()
                    || !keep
                {
                    return;
                }
            }
            Framed::Reject(code, msg) => {
                let _ = write_response(
                    &mut stream,
                    i64::from(code),
                    b"text/plain; charset=utf-8",
                    msg.as_bytes(),
                    false,
                    false,
                );
                return;
            }
            Framed::Closed => return,
        }
    }
}

/// Accept TLS connections forever, one thread per connection.
///
/// The handshake runs on the connection's own thread, with a timeout, before any
/// HTTP bytes are parsed. Slow handshakes therefore cannot stall other clients.
pub(crate) fn tls_event_loop<F>(listener: TcpListener, config: Arc<ServerConfig>, dispatch: F)
where
    F: Fn(&Request) -> (i64, Vec<u8>, Vec<u8>) + Send + Sync + 'static,
{
    tls_event_loop_with_cap(listener, config, dispatch, MAX_ACTIVE_CONNECTIONS)
}

pub(crate) fn tls_event_loop_with_cap<F>(
    listener: TcpListener,
    config: Arc<ServerConfig>,
    dispatch: F,
    cap: usize,
) where
    F: Fn(&Request) -> (i64, Vec<u8>, Vec<u8>) + Send + Sync + 'static,
{
    const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
    raise_backlog(&listener);
    let active = Arc::new(AtomicUsize::new(0));
    let dispatch = Arc::new(dispatch);

    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                if active.fetch_add(1, Ordering::AcqRel) >= cap {
                    active.fetch_sub(1, Ordering::AcqRel);
                    // The TLS handshake has not run yet, so a plaintext 503
                    // would not be a valid TLS response. Close the socket and
                    // let the client see a connection error.
                    let _ = socket.shutdown(std::net::Shutdown::Both);
                    continue;
                }
                let config = Arc::clone(&config);
                let d = Arc::clone(&dispatch);
                let guard = ActiveGuard(Arc::clone(&active));
                let spawned = thread::Builder::new().spawn(move || {
                    let _guard = guard;
                    let _ = socket.set_nodelay(true);
                    let _ = socket.set_read_timeout(Some(HANDSHAKE_TIMEOUT));
                    let _ = socket.set_write_timeout(Some(HANDSHAKE_TIMEOUT));
                    let Ok(session) = ServerConnection::new(config) else {
                        return;
                    };
                    let mut tls = StreamOwned::new(session, socket);
                    while tls.conn.is_handshaking() {
                        if tls.conn.complete_io(&mut tls.sock).is_err() {
                            return;
                        }
                    }
                    let _ = tls.sock.set_read_timeout(Some(IDLE_TIMEOUT));
                    let _ = tls.sock.set_write_timeout(Some(WRITE_TIMEOUT));
                    serve_stream(tls, |req| d(req));
                });
                if spawned.is_err() {
                    thread::sleep(Duration::from_millis(50));
                }
            }
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}
