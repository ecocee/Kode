//! `Channel<T>`: a queue shared between tasks.
//!
//! Layout matches the other objects: `[rc][kind = CHAN][..]`, with a pointer to
//! the queue at offset 16. The queue is guarded by a mutex and a condition
//! variable, so `recv` blocks instead of spinning.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};

use crate::core::error::throw_msg;
use crate::core::object::{alloc_object, free_object, kode_release, Header, CHAN};

const SIZE: usize = 24;

#[derive(Default)]
struct Inner {
    items: VecDeque<(u64, bool)>,
    closed: bool,
}

struct Chan {
    inner: Mutex<Inner>,
    ready: Condvar,
}

/// # Safety
/// `p` must be a valid, live `CHAN` object.
unsafe fn chan(p: *mut Header) -> &'static Chan {
    // SAFETY: Caller guarantees `p` is a live `CHAN` whose slot 2 holds `Box::into_raw(Chan)`.
    unsafe { &**((p as *mut *mut Chan).add(2)) }
}

#[no_mangle]
pub extern "C" fn kode_chan_new() -> *mut Header {
    unsafe {
        let p = alloc_object(SIZE, CHAN);
        let boxed = Box::new(Chan {
            inner: Mutex::new(Inner {
                items: VecDeque::new(),
                closed: false,
            }),
            ready: Condvar::new(),
        });
        *((p as *mut *mut Chan).add(2)) = Box::into_raw(boxed);
        p
    }
}

/// Queue a payload. The caller **transfers** one reference when `is_ref` is 1
/// (the lowering retains a borrowed argument before the call), so the channel
/// must not retain again: doing so left one extra reference on every heap
/// payload, which leaked each value sent through a channel.
/// Sending on a closed channel raises a catchable error; the caller then keeps
/// its reference, because the transfer did not happen.
///
/// # Safety
/// `p` must be a channel.
#[no_mangle]
pub unsafe extern "C" fn kode_chan_send(p: *mut Header, raw: i64, is_ref: i64) {
    // SAFETY: Caller guarantees `p` is a live `CHAN`.
    let c = unsafe { chan(p) };
    let mut guard = c.inner.lock().unwrap_or_else(|e| e.into_inner());
    if guard.closed {
        drop(guard);
        throw_msg("send on a closed channel");
        return;
    }
    guard.items.push_back((raw as u64, is_ref != 0));
    drop(guard);
    c.ready.notify_one();
}

/// Wait for a payload. The queued reference is **transferred** to the caller
/// when it is a heap value, so the caller releases it like any other temporary.
/// Receiving from a closed, empty channel raises a catchable error.
///
/// # Safety
/// `p` must be a channel.
#[no_mangle]
pub unsafe extern "C" fn kode_chan_recv(p: *mut Header) -> i64 {
    // SAFETY: Caller guarantees `p` is a live `CHAN`.
    let c = unsafe { chan(p) };
    let mut guard = c.inner.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some((raw, _)) = guard.items.pop_front() {
            return raw as i64;
        }
        if guard.closed {
            drop(guard);
            throw_msg("receive from a closed channel");
            return 0;
        }
        guard = c.ready.wait(guard).unwrap_or_else(|e| e.into_inner());
    }
}

/// Close the channel. Values already queued can still be received.
///
/// # Safety
/// `p` must be a channel.
#[no_mangle]
pub unsafe extern "C" fn kode_chan_close(p: *mut Header) {
    // SAFETY: Caller guarantees `p` is a live `CHAN`.
    let c = unsafe { chan(p) };
    let mut guard = c.inner.lock().unwrap_or_else(|e| e.into_inner());
    guard.closed = true;
    drop(guard);
    c.ready.notify_all();
}

/// # Safety
/// `p` must be a `CHAN` object whose strong reference count has reached zero.
pub unsafe fn drop_chan(p: *mut Header) {
    // SAFETY: `p` is uniquely owned at refcount 0 and holds `Box::into_raw(Chan)` at slot 2.
    let boxed = unsafe { Box::from_raw(*((p as *mut *mut Chan).add(2))) };
    let inner = std::mem::take(&mut *boxed.inner.lock().unwrap_or_else(|e| e.into_inner()));
    for (raw, is_ref) in inner.items {
        if is_ref {
            // SAFETY: Each queued `is_ref` entry holds one transferred strong reference.
            unsafe { kode_release(raw as *mut Header) };
        }
    }
    // SAFETY: `p` was allocated with `alloc_object(SIZE, CHAN)`.
    unsafe { free_object(p, SIZE) };
}
