//! Scoped growable bump-pointer arena (ADR 0069 Phase 2).
//!
//! Allocates plain scalar-only class instances (`refmask == 0`, `weakmask == 0`)
//! sequentially from growable slab chunks (64 KiB initial, doubling up to 4 MiB)
//! instead of individual `malloc`/`free` calls. Objects carry `rc = -1` so
//! `kode_retain` and `kode_release` treat them as immortal no-ops; dropping the
//! arena at scope exit frees every slab chunk in O(chunks).

use std::alloc::{alloc, dealloc, handle_alloc_error, Layout};
use std::sync::atomic::{AtomicI64, Ordering};

use crate::core::object::{bump_live, Header, OBJ, WEAK};

const INITIAL_CHUNK_BYTES: usize = 64 * 1024;
const MAX_CHUNK_BYTES: usize = 4 * 1024 * 1024;
const CLASS_BASE_BYTES: usize = 40;

pub struct Arena {
    chunks: Vec<(*mut u8, Layout)>,
    cur: *mut u8,
    end: *mut u8,
    next_cap: usize,
}

impl Arena {
    fn new() -> Self {
        Self {
            chunks: Vec::new(),
            cur: std::ptr::null_mut(),
            end: std::ptr::null_mut(),
            next_cap: INITIAL_CHUNK_BYTES,
        }
    }

    /// Allocate `size` bytes (rounded up to 8-byte alignment) from the current
    /// chunk, growing with a new slab chunk if needed.
    ///
    /// # Safety
    /// `self.cur` and `self.end` must either both be null or point into the
    /// same allocated slab chunk with `self.cur <= self.end`.
    unsafe fn alloc_bytes(&mut self, size: usize) -> *mut u8 {
        let size = (size + 7) & !7;
        let avail = if self.cur.is_null() {
            0
        } else {
            // SAFETY: `self.cur` and `self.end` belong to the same slab chunk.
            unsafe { self.end.offset_from(self.cur) as usize }
        };
        if avail < size {
            let chunk_cap = self.next_cap.max(size);
            let layout = Layout::from_size_align(chunk_cap, 8).expect("valid arena layout");
            // SAFETY: `chunk_cap >= size > 0` and 8-byte aligned.
            let ptr = unsafe { alloc(layout) };
            if ptr.is_null() {
                handle_alloc_error(layout);
            }
            self.chunks.push((ptr, layout));
            self.cur = ptr;
            // SAFETY: `ptr` was just allocated with `chunk_cap` bytes.
            self.end = unsafe { ptr.add(chunk_cap) };
            self.next_cap = (self.next_cap * 2).min(MAX_CHUNK_BYTES);
        }
        let out = self.cur;
        // SAFETY: `avail >= size` holds after the grow branch above.
        self.cur = unsafe { self.cur.add(size) };
        out
    }
}

impl Drop for Arena {
    fn drop(&mut self) {
        for (ptr, layout) in self.chunks.drain(..) {
            unsafe {
                dealloc(ptr, layout);
            }
        }
    }
}

/// Create a new scoped bump arena.
#[no_mangle]
pub extern "C" fn kode_arena_new() -> *mut Arena {
    bump_live(1);
    Box::into_raw(Box::new(Arena::new()))
}

/// Allocate a class instance with the standard v2 header (`rc = -1` so
/// retain/release are no-ops) inside `arena`.
///
/// # Safety
/// `arena` must be a valid handle returned by `kode_arena_new`, and the
/// caller must ensure the allocated object does not outlive `arena`.
#[no_mangle]
pub unsafe extern "C" fn kode_arena_alloc_class(
    arena: *mut Arena,
    nfields: i64,
    refmask: i64,
    class_id: i64,
    weakmask: i64,
) -> *mut Header {
    // SAFETY: Caller guarantees `arena` is a live handle from `kode_arena_new`.
    let arena = unsafe { &mut *arena };
    let nf = nfields.max(0) as usize;
    let size = CLASS_BASE_BYTES + 8 * nf;
    // SAFETY: `size >= CLASS_BASE_BYTES` and `arena` is valid.
    let raw = unsafe { arena.alloc_bytes(size) };
    // SAFETY: `raw` is a fresh, 8-byte-aligned `size`-byte slice inside the slab.
    unsafe {
        std::ptr::write_bytes(raw, 0, size);
        let p = raw as *mut Header;
        let kind = OBJ | ((class_id & 0xff) << 8) | (nfields << 16) | WEAK;
        AtomicI64::from_ptr(&mut (*p).rc).store(-1, Ordering::Relaxed);
        (*p).kind = kind;
        *((p as *mut i64).add(2)) = refmask;
        *((p as *mut i64).add(3)) = weakmask;
        AtomicI64::from_ptr((p as *mut i64).add(4)).store(0, Ordering::Relaxed);
        p
    }
}

/// Free all slab chunks owned by `arena` and drop the handle.
///
/// # Safety
/// `arena` must be a valid handle returned by `kode_arena_new`, or null.
/// No object allocated from `arena` may be accessed after this call.
#[no_mangle]
pub unsafe extern "C" fn kode_arena_drop(arena: *mut Arena) {
    if arena.is_null() {
        return;
    }
    // SAFETY: `arena` is non-null and owned exclusively by the caller.
    unsafe {
        drop(Box::from_raw(arena));
    }
    bump_live(-1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::object::{kode_release, kode_retain};

    #[test]
    fn arena_alloc_grows_and_frees_cleanly() {
        unsafe {
            let a = kode_arena_new();
            assert!(!a.is_null());
            for i in 0..5000_i64 {
                let p = kode_arena_alloc_class(a, 2, 0, 7, 0);
                assert!(!p.is_null());
                assert_eq!((*p).rc, -1);
                *((p as *mut i64).add(5)) = i;
                *((p as *mut i64).add(6)) = i * 2;
                kode_retain(p);
                kode_release(p);
                assert_eq!(*((p as *mut i64).add(5)), i);
            }
            kode_arena_drop(a);
        }
    }
}
