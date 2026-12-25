//! Readiness-based server loop. Sockets are non-blocking; each worker thread owns
//! an epoll instance and a slab of connections, reads whatever arrived, answers
//! every complete request in one `write`, and never blocks on a slow client.

use std::collections::VecDeque;
use std::io::{self, Cursor, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::io::AsRawFd;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::codec::{read_head, write_response, Head};
use super::*;

const EPOLLIN: u32 = 0x001;
const EPOLLOUT: u32 = 0x004;
const EPOLLERR: u32 = 0x008;
const EPOLLHUP: u32 = 0x010;
const EPOLLEXCLUSIVE: u32 = 1 << 28;
const EPOLL_CTL_ADD: i32 = 1;
const EPOLL_CTL_MOD: i32 = 3;
const EPOLL_CLOEXEC: i32 = 0o2_000_000;

const LISTENER: u64 = u64::MAX;
const READ_BUF: usize = 16 * 1024;
const MAX_EVENTS: usize = 256;
const ACCEPTS_PER_WAKE: usize = 32;
/// A keep-alive connection with nothing in flight.
const IDLE: Duration = Duration::from_secs(60);
/// A request that started but stopped making progress.
const PARTIAL: Duration = Duration::from_secs(5);
const SWEEP_EVERY: Duration = Duration::from_secs(1);

// The kernel packs this struct on x86_64 only.
#[cfg_attr(target_arch = "x86_64", repr(C, packed))]
#[cfg_attr(not(target_arch = "x86_64"), repr(C))]
#[derive(Clone, Copy)]
struct EpollEvent {
    events: u32,
    data: u64,
}

unsafe extern "C" {
    fn epoll_create1(flags: i32) -> i32;
    fn epoll_ctl(epfd: i32, op: i32, fd: i32, event: *mut EpollEvent) -> i32;
    fn epoll_wait(epfd: i32, events: *mut EpollEvent, maxevents: i32, timeout: i32) -> i32;
    fn close(fd: i32) -> i32;
}

pub(super) struct Epoll(i32);

impl Epoll {
    pub(super) fn new() -> Option<Epoll> {
        let fd = unsafe { epoll_create1(EPOLL_CLOEXEC) };
        (fd >= 0).then_some(Epoll(fd))
    }

    fn ctl(&self, op: i32, fd: i32, events: u32, token: u64) -> bool {
        let mut ev = EpollEvent {
            events,
            data: token,
        };
        unsafe { epoll_ctl(self.0, op, fd, &mut ev) == 0 }
    }

    fn wait(&self, out: &mut [EpollEvent], timeout_ms: i32) -> usize {
        let n = unsafe { epoll_wait(self.0, out.as_mut_ptr(), out.len() as i32, timeout_ms) };
        if n < 0 {
            0
        } else {
            n as usize
        }
    }
}

impl Drop for Epoll {
    fn drop(&mut self) {
        unsafe {
            close(self.0);
        }
    }
}

struct Conn {
    stream: TcpStream,
    /// Bytes of an unfinished request. Empty on the fast path.
    buf: Vec<u8>,
    /// Headers already parsed while the body is still arriving, with their length.
    head: Option<(Head, usize)>,
    /// Response bytes the socket could not take yet.
    out: Vec<u8>,
    out_pos: usize,
    /// Close once `out` is flushed.
    closing: bool,
    served: usize,
    last: Instant,
}

impl Conn {
    fn pending_write(&self) -> bool {
        self.out_pos < self.out.len()
    }
}

fn worker_threads() -> usize {
    std::env::var("KODE_HTTP_WORKERS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
        })
        .min(256)
}

pub(super) fn run<F>(listener: TcpListener, dispatch: Arc<F>, first: Epoll, cap: usize)
where
    F: Fn(&Request) -> (i64, Vec<u8>, Vec<u8>) + Send + Sync + 'static,
{
    if listener.set_nonblocking(true).is_err() {
        fatal("cannot make the listening socket non-blocking");
    }
    let listener = Arc::new(listener);
    let active = Arc::new(AtomicUsize::new(0));

    for _ in 1..worker_threads() {
        let Some(ep) = Epoll::new() else { break };
        let l = Arc::clone(&listener);
        let d = Arc::clone(&dispatch);
        let a = Arc::clone(&active);
        let spawned = thread::Builder::new().spawn(move || Worker::new(l, d, a, ep, cap).run());
        if spawned.is_err() {
            break;
        }
    }
    Worker::new(listener, dispatch, active, first, cap).run();
}

struct Worker<F> {
    ep: Epoll,
    listener: Arc<TcpListener>,
    dispatch: Arc<F>,
    active: Arc<AtomicUsize>,
    cap: usize,
    slab: Vec<Option<Conn>>,
    free: Vec<usize>,
    rbuf: Vec<u8>,
    scratch: Vec<u8>,
    now: Instant,
}

impl<F> Worker<F>
where
    F: Fn(&Request) -> (i64, Vec<u8>, Vec<u8>),
{
    fn new(
        listener: Arc<TcpListener>,
        dispatch: Arc<F>,
        active: Arc<AtomicUsize>,
        ep: Epoll,
        cap: usize,
    ) -> Self {
        let fd = listener.as_raw_fd();
        // EPOLLEXCLUSIVE wakes one worker per connection instead of all of them.
        if !ep.ctl(EPOLL_CTL_ADD, fd, EPOLLIN | EPOLLEXCLUSIVE, LISTENER)
            && !ep.ctl(EPOLL_CTL_ADD, fd, EPOLLIN, LISTENER)
        {
            fatal("cannot watch the listening socket");
        }
        Worker {
            ep,
            listener,
            dispatch,
            active,
            cap,
            slab: Vec::new(),
            free: Vec::new(),
            rbuf: vec![0u8; READ_BUF],
            scratch: Vec::with_capacity(4 * 1024),
            now: Instant::now(),
        }
    }

    fn run(mut self) {
        let mut events = [EpollEvent { events: 0, data: 0 }; MAX_EVENTS];
        let mut last_sweep = Instant::now();
        loop {
            let n = self.ep.wait(&mut events, 1000);
            self.now = Instant::now();
            for ev in events.iter().take(n) {
                let flags = ev.events;
                let token = ev.data;
                if token == LISTENER {
                    self.accept_ready();
                } else {
                    self.conn_event(token as usize, flags);
                }
            }
            if self.now.duration_since(last_sweep) >= SWEEP_EVERY {
                last_sweep = self.now;
                self.sweep();
            }
        }
    }

    fn release(&mut self, idx: usize) {
        self.free.push(idx);
        self.active.fetch_sub(1, Ordering::AcqRel);
    }

    fn accept_ready(&mut self) {
        for _ in 0..ACCEPTS_PER_WAKE {
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    if self.active.fetch_add(1, Ordering::AcqRel) >= self.cap {
                        self.active.fetch_sub(1, Ordering::AcqRel);
                        let _ = stream.write_all(OVERLOAD_RESPONSE);
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                        continue; // dropping the stream closes it
                    }
                    let _ = stream.set_nodelay(true);
                    if stream.set_nonblocking(true).is_err() {
                        self.active.fetch_sub(1, Ordering::AcqRel);
                        continue;
                    }
                    let fd = stream.as_raw_fd();
                    let idx = match self.free.pop() {
                        Some(i) => i,
                        None => {
                            self.slab.push(None);
                            self.slab.len() - 1
                        }
                    };
                    if !self.ep.ctl(EPOLL_CTL_ADD, fd, EPOLLIN, idx as u64) {
                        self.release(idx);
                        continue;
                    }
                    self.slab[idx] = Some(Conn {
                        stream,
                        buf: Vec::new(),
                        head: None,
                        out: Vec::new(),
                        out_pos: 0,
                        closing: false,
                        served: 0,
                        last: self.now,
                    });
                }
                Err(e) => match e.kind() {
                    ErrorKind::WouldBlock => return,
                    ErrorKind::Interrupted | ErrorKind::ConnectionAborted => continue,
                    // For example "too many open files": back off, do not spin.
                    _ => {
                        thread::sleep(Duration::from_millis(50));
                        return;
                    }
                },
            }
        }
    }

    fn conn_event(&mut self, idx: usize, events: u32) {
        let Some(mut c) = self.slab.get_mut(idx).and_then(|slot| slot.take()) else {
            return;
        };
        let alive = if c.pending_write() {
            self.on_writable(idx, &mut c, events)
        } else {
            self.on_readable(idx, &mut c)
        };
        if alive {
            self.slab[idx] = Some(c);
        } else {
            self.release(idx); // `c` drops here and closes the socket
        }
    }

    fn on_readable(&mut self, idx: usize, c: &mut Conn) -> bool {
        let n = match c.stream.read(&mut self.rbuf) {
            Ok(0) => return false,
            Ok(n) => n,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                return true
            }
            Err(_) => return false,
        };
        c.last = self.now;
        self.scratch.clear();

        if c.buf.is_empty() {
            // Fast path: parse straight from the read buffer, copy only leftovers.
            let used = handle_input(&*self.dispatch, &mut self.scratch, c, &self.rbuf[..n]);
            if !c.closing && used < n {
                c.buf.extend_from_slice(&self.rbuf[used..n]);
            }
        } else {
            c.buf.extend_from_slice(&self.rbuf[..n]);
            let mut data = std::mem::take(&mut c.buf);
            let used = handle_input(&*self.dispatch, &mut self.scratch, c, &data);
            if !c.closing && used < data.len() {
                data.drain(..used);
                c.buf = data;
            }
        }
        self.flush(idx, c)
    }

    /// Send `self.scratch`. Returns false when the connection should close.
    fn flush(&mut self, idx: usize, c: &mut Conn) -> bool {
        let mut off = 0;
        while off < self.scratch.len() {
            match c.stream.write(&self.scratch[off..]) {
                Ok(0) => return false,
                Ok(k) => off += k,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return false,
            }
        }
        if off < self.scratch.len() {
            // The client is slow: keep the rest, stop reading, wait for room.
            c.out.clear();
            c.out.extend_from_slice(&self.scratch[off..]);
            c.out_pos = 0;
            return self
                .ep
                .ctl(EPOLL_CTL_MOD, c.stream.as_raw_fd(), EPOLLOUT, idx as u64);
        }
        !c.closing
    }

    fn on_writable(&mut self, idx: usize, c: &mut Conn, events: u32) -> bool {
        while c.out_pos < c.out.len() {
            match c.stream.write(&c.out[c.out_pos..]) {
                Ok(0) => return false,
                Ok(k) => {
                    c.out_pos += k;
                    c.last = self.now;
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    return (events & (EPOLLERR | EPOLLHUP)) == 0;
                }
                Err(_) => return false,
            }
        }
        c.out = Vec::new();
        c.out_pos = 0;
        if c.closing {
            return false;
        }
        self.ep
            .ctl(EPOLL_CTL_MOD, c.stream.as_raw_fd(), EPOLLIN, idx as u64)
    }

    /// Drop connections that went quiet.
    fn sweep(&mut self) {
        for idx in 0..self.slab.len() {
            let stale = match &self.slab[idx] {
                Some(c) => {
                    let quiet = self.now.duration_since(c.last);
                    if c.pending_write() {
                        quiet > WRITE_TIMEOUT
                    } else if c.buf.is_empty() && c.head.is_none() {
                        quiet > IDLE
                    } else {
                        quiet > PARTIAL
                    }
                }
                None => false,
            };
            if stale {
                self.slab[idx] = None;
                self.release(idx);
            }
        }
    }
}

/// Answer every complete request in `data`, appending the responses to `scratch`.
/// Returns how many bytes were consumed; the rest is an unfinished request.
fn handle_input<F>(dispatch: &F, scratch: &mut Vec<u8>, c: &mut Conn, data: &[u8]) -> usize
where
    F: Fn(&Request) -> (i64, Vec<u8>, Vec<u8>),
{
    let mut pos = 0;
    while pos < data.len() && !c.closing {
        let rest = &data[pos..];
        let (head, head_len) = match c.head.take() {
            Some(h) => h,
            None => {
                let mut cur = rest;
                match read_head(&mut cur) {
                    Ok(h) => (h, rest.len() - cur.len()),
                    // Reading from memory only fails by running out: wait for more.
                    Err(ReadError::Closed) => break,
                    Err(ReadError::Reject(code, msg)) => {
                        let _ = write_response(
                            scratch,
                            i64::from(code),
                            b"text/plain; charset=utf-8",
                            msg.as_bytes(),
                            false,
                            false,
                        );
                        c.closing = true;
                        return data.len();
                    }
                }
            }
        };
        let total = head_len + head.content_length;
        if rest.len() < total {
            c.head = Some((head, head_len));
            break;
        }
        let body = rest[head_len..total].to_vec();
        pos += total;
        c.served += 1;
        let keep = head.keep_alive && c.served < MAX_REQUESTS_PER_CONNECTION;
        let req = head.into_request(body);
        let (status, body, ctype) = match catch_unwind(AssertUnwindSafe(|| dispatch(&req))) {
            Ok(r) => r,
            Err(_) => {
                c.closing = true;
                (
                    500,
                    b"internal error".to_vec(),
                    b"text/plain; charset=utf-8".to_vec(),
                )
            }
        };
        let keep = keep && !c.closing;
        if !keep {
            c.closing = true;
        }
        let _ = write_response(scratch, status, &ctype, &body, keep, req.method == "HEAD");
    }
    pos
}
