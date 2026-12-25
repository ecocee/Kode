//! HTTP/1.x wire handling shared by `http.rs` and `router.rs`.
//!
//! Limits, strict request parsing and response writing live here so both servers
//! behave the same. Unsupported features (chunked request bodies, `Expect`) are
//! rejected explicitly instead of being half-handled.
//!
//! Plaintext uses the epoll event loop on Linux (one fd per connection). TLS uses
//! a thread per connection instead: a rustls session is a state machine, so it
//! cannot share the fd-level readiness loop without a per-connection rewrite; see
//! ADR 0034.

#[cfg(test)]
use std::collections::VecDeque;
use std::io::Write;
use std::net::TcpListener;
#[cfg(test)]
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
#[cfg(test)]
use std::sync::{Condvar, Mutex};
use std::thread;
use std::time::Duration;

use crate::core::error::fatal;

pub(crate) const MAX_REQUEST_LINE: usize = 8 * 1024;
pub(crate) const MAX_HEADER_BYTES: usize = 32 * 1024;
pub(crate) const MAX_HEADERS: usize = 100;
pub(crate) const MAX_BODY: usize = 8 * 1024 * 1024;
const MAX_ACTIVE_CONNECTIONS: usize = 1024;

/// Overload response sent when the active-connection cap is reached.
const OVERLOAD_RESPONSE: &[u8] =
    b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

const MAX_REQUESTS_PER_CONNECTION: usize = 10_000;
const METHODS: [&str; 7] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

pub(crate) struct Request {
    pub method: String,
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub keep_alive: bool,
}

pub(crate) enum ReadError {
    /// Clean close, reset or timeout: just drop the connection.
    Closed,
    /// Answer with this status and a short message, then close.
    Reject(u16, &'static str),
}

pub(crate) fn checked_port(port: i64) -> u16 {
    u16::try_from(port)
        .unwrap_or_else(|_| fatal(&format!("port {port} is out of range (0 to 65535)")))
}

#[cfg(test)]
pub(crate) fn worker_count() -> usize {
    worker_count_with(
        std::env::var("KODE_HTTP_WORKERS").ok(),
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
    )
}

#[cfg(test)]
fn worker_count_with(raw: Option<String>, available_parallelism: usize) -> usize {
    raw.and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or_else(|| available_parallelism.max(4))
}

/// Accept forever. A failed accept (for example "too many open files") backs off
/// instead of spinning at 100% CPU.
#[cfg(test)]
pub(crate) fn accept_loop<F>(listener: TcpListener, handle: F)
where
    F: Fn(TcpStream) + Send + Sync + 'static,
{
    let handle = Arc::new(handle);
    let workers = worker_count().max(1);
    let queue = Arc::new(Mutex::new(VecDeque::new()));
    let cv = Arc::new(Condvar::new());

    for _ in 0..workers {
        let h = Arc::clone(&handle);
        let q = Arc::clone(&queue);
        let c = Arc::clone(&cv);
        std::thread::spawn(move || loop {
            let stream = {
                let mut guard = q.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(s) = guard.pop_front() {
                        // Wake an acceptor that is waiting for room in the queue.
                        c.notify_all();
                        break Some(s);
                    }
                    guard = c.wait(guard).unwrap_or_else(|e| e.into_inner());
                }
            };
            let Some(stream) = stream else {
                continue;
            };
            h(stream);
        });
    }

    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                let mut guard = queue.lock().unwrap_or_else(|e| e.into_inner());
                while guard.len() >= workers.saturating_mul(2).max(4) {
                    guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                }
                guard.push_back(stream);
                cv.notify_all();
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// `TcpListener::bind` leaves a small accept backlog (128). A burst of 1000
/// connections overflows it, the kernel drops SYNs, and clients wait 1s to retry.
/// Calling `listen` again on the same socket raises the limit (the kernel caps it
/// at `net.core.somaxconn`).
#[cfg(unix)]
fn raise_backlog(listener: &TcpListener) {
    use std::os::unix::io::AsRawFd;
    unsafe extern "C" {
        fn listen(fd: i32, backlog: i32) -> i32;
    }
    unsafe {
        listen(listener.as_raw_fd(), 4096);
    }
}

#[cfg(not(unix))]
fn raise_backlog(_listener: &TcpListener) {}

struct ActiveGuard(Arc<AtomicUsize>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Portable fallback: one thread per connection, capped at `MAX_ACTIVE_CONNECTIONS`.
fn threaded_loop<F>(listener: TcpListener, dispatch: Arc<F>, cap: usize)
where
    F: Fn(&Request) -> (i64, Vec<u8>, Vec<u8>) + Send + Sync + 'static,
{
    let active = Arc::new(AtomicUsize::new(0));

    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                if active.fetch_add(1, Ordering::AcqRel) >= cap {
                    active.fetch_sub(1, Ordering::AcqRel);
                    let _ = stream.write_all(OVERLOAD_RESPONSE);
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                    continue;
                }
                let d = Arc::clone(&dispatch);
                let guard = ActiveGuard(Arc::clone(&active));
                let spawned = thread::Builder::new().spawn(move || {
                    let _guard = guard;
                    serve_connection(stream, |req| d(req));
                });
                if spawned.is_err() {
                    // The closure and its guard were dropped, so the count is fixed.
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Serve forever. `dispatch` is shared and may run on several threads at once.
///
/// Linux: epoll event loop, one thread per CPU (override with `KODE_HTTP_WORKERS`;
/// `1` runs every handler on a single thread). Other systems: one thread per
/// connection.
pub(crate) fn event_loop<F>(listener: TcpListener, dispatch: F)
where
    F: Fn(&Request) -> (i64, Vec<u8>, Vec<u8>) + Send + Sync + 'static,
{
    event_loop_with_cap(listener, dispatch, MAX_ACTIVE_CONNECTIONS)
}

pub(crate) fn event_loop_with_cap<F>(listener: TcpListener, dispatch: F, cap: usize)
where
    F: Fn(&Request) -> (i64, Vec<u8>, Vec<u8>) + Send + Sync + 'static,
{
    raise_backlog(&listener);
    let dispatch = Arc::new(dispatch);

    #[cfg(target_os = "linux")]
    {
        if let Some(ep) = epoll::Epoll::new() {
            return epoll::run(listener, dispatch, ep, cap);
        }
    }

    threaded_loop(listener, dispatch, cap)
}

mod codec;
#[cfg(target_os = "linux")]
mod epoll;
mod stream;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_epoll;

#[cfg(test)]
pub(crate) use codec::read_request;
#[cfg(any(test, target_os = "linux"))]
pub(crate) use codec::write_response;
#[cfg(test)]
pub(crate) use stream::serve_stream;
#[cfg(all(test, target_os = "linux"))]
pub(crate) use stream::tls_event_loop_with_cap;
pub(crate) use stream::{serve_connection, tls_event_loop};
