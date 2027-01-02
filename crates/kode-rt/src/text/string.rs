//! Strings: `[rc][kind = STR][length][bytes...]`.

use crate::core::error::fatal;
use crate::core::object::{alloc_object, free_object, Header, STR};
use std::alloc::{alloc, dealloc, Layout};

const HEADER: usize = 24;

#[repr(C)]
#[allow(dead_code)]
struct InlinedString {
    rc: i64,
    kind: i64,
    len: i64,
    data: [u8; 0],
}

const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<Header>() == 16);
    assert!(offset_of!(InlinedString, len) as u64 == kode_target::STR_LEN_OFFSET);
    assert!(offset_of!(InlinedString, data) as u64 == kode_target::STR_DATA_OFFSET);
    assert!(HEADER as u64 == kode_target::STR_DATA_OFFSET);
};

unsafe fn len_of(p: *const Header) -> usize {
    // SAFETY: `p` points to a valid `STR` object with length at offset 16.
    unsafe { *((p as *const i64).add(2)) as usize }
}

unsafe fn data(p: *const Header) -> *mut u8 {
    // SAFETY: `p` points to a valid `STR` object whose payload starts at `HEADER`.
    unsafe { (p as *mut u8).add(HEADER) }
}

/// # Safety
/// `p` must point to a valid string.
pub unsafe fn bytes<'a>(p: *const Header) -> &'a [u8] {
    // SAFETY: `p` is a valid string with `len_of(p)` initialized bytes at `data(p)`.
    unsafe { std::slice::from_raw_parts(data(p), len_of(p)) }
}

pub unsafe fn drop_str(p: *mut Header) {
    // SAFETY: `p` is being dropped uniquely; `HEADER + len_of(p)` is its allocation size.
    unsafe { free_object(p, HEADER + len_of(p)) };
}

pub fn from_bytes(b: &[u8]) -> *mut Header {
    unsafe {
        let p = alloc_object(HEADER + b.len(), STR);
        *((p as *mut i64).add(2)) = b.len() as i64;
        std::ptr::copy_nonoverlapping(b.as_ptr(), data(p), b.len());
        p
    }
}

fn repeat_too_large(n: usize, len: usize) -> ! {
    fatal(&format!(
        "the repeated string is too large ({n} copies of {len} bytes)"
    ))
}

/// Build a string that contains `b` repeated `n` times.
///
/// The result size is checked before allocating, so an oversized result is a
/// runtime error and not a Rust panic. The bytes are written into the string
/// directly, so no intermediate `String` doubles the peak memory.
pub fn from_repeated(b: &[u8], n: usize) -> *mut Header {
    let Some(len) = b.len().checked_mul(n) else {
        repeat_too_large(n, b.len());
    };
    let Some(size) = len.checked_add(HEADER) else {
        repeat_too_large(n, b.len());
    };
    unsafe {
        let p = alloc_object(size, STR);
        *((p as *mut i64).add(2)) = len as i64;
        let out = data(p);
        if len > 0 {
            std::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len());
            let mut written = b.len();
            // Copy the part already written. The destination starts at or after
            // the source, so the ranges never overlap.
            while written < len {
                let chunk = written.min(len - written);
                std::ptr::copy_nonoverlapping(out, out.add(written), chunk);
                written += chunk;
            }
        }
        p
    }
}

/// Build a Kode string from bytes that did not come from a Rust `str` (a request
/// body, a response body, process output). Invalid UTF-8 becomes U+FFFD, so every
/// Kode string stays valid UTF-8 and the `from_utf8_unchecked` calls elsewhere in
/// the runtime stay sound.
pub fn from_external(b: &[u8]) -> *mut Header {
    match std::str::from_utf8(b) {
        Ok(_) => from_bytes(b),
        Err(_) => from_bytes(String::from_utf8_lossy(b).as_bytes()),
    }
}

/// # Safety
/// Both pointers must be valid strings.
#[no_mangle]
pub unsafe extern "C" fn kode_str_concat(a: *const Header, b: *const Header) -> *mut Header {
    // SAFETY: caller guarantees `a` and `b` are valid strings; new allocation has `x.len() + y.len()` bytes.
    unsafe {
        let (x, y) = (bytes(a), bytes(b));
        let p = alloc_object(HEADER + x.len() + y.len(), STR);
        *((p as *mut i64).add(2)) = (x.len() + y.len()) as i64;
        std::ptr::copy_nonoverlapping(x.as_ptr(), data(p), x.len());
        std::ptr::copy_nonoverlapping(y.as_ptr(), data(p).add(x.len()), y.len());
        p
    }
}

/// # Safety
/// Both pointers must be valid strings.
#[no_mangle]
pub unsafe extern "C" fn kode_str_eq(a: *const Header, b: *const Header) -> i64 {
    // SAFETY: caller guarantees `a` and `b` are valid strings.
    unsafe { (bytes(a) == bytes(b)) as i64 }
}

/// Length in characters (not bytes).
///
/// # Safety
/// `a` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_len(a: *const Header) -> i64 {
    // SAFETY: caller guarantees `a` is a valid UTF-8 Kode string.
    unsafe { std::str::from_utf8_unchecked(bytes(a)).chars().count() as i64 }
}

/// A temporary NUL-terminated copy of a Kode string for an `extern fn` call.
/// The caller must free it with `kode_cstr_free` (ADR 0076).
///
/// # Safety
/// `a` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_cstr(a: *const Header) -> i64 {
    // SAFETY: caller guarantees `a` is valid; we allocate `len + 1` writable bytes
    // (plus a leading size word so `kode_cstr_free` can reconstruct the layout).
    unsafe {
        let b = bytes(a);
        let total = b.len() + 1 + std::mem::size_of::<usize>();
        let layout = Layout::from_size_align(total, std::mem::align_of::<usize>())
            .unwrap_or_else(|_| Layout::new::<usize>());
        let base = alloc(layout);
        if base.is_null() {
            fatal("out of memory while copying a string for C");
        }
        *(base as *mut usize) = total;
        let p = base.add(std::mem::size_of::<usize>());
        std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
        *p.add(b.len()) = 0;
        p as i64
    }
}

/// Free a C string made by `kode_str_cstr`.
///
/// # Safety
/// `p` must be 0 or a pointer returned by `kode_str_cstr` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn kode_cstr_free(p: i64) {
    // SAFETY: caller guarantees `p` is a live allocation from `kode_str_cstr` or null.
    unsafe {
        if p != 0 {
            let data = p as *mut u8;
            let base = data.sub(std::mem::size_of::<usize>());
            let total = *(base as *const usize);
            let layout = Layout::from_size_align(total, std::mem::align_of::<usize>())
                .unwrap_or_else(|_| Layout::new::<usize>());
            dealloc(base, layout);
        }
    }
}

#[no_mangle]
pub extern "C" fn kode_int_to_str(v: i64) -> *mut Header {
    from_bytes(v.to_string().as_bytes())
}

#[no_mangle]
pub extern "C" fn kode_float_to_str(v: f64) -> *mut Header {
    from_bytes(format_float(v).as_bytes())
}

#[no_mangle]
pub extern "C" fn kode_bool_to_str(v: i64) -> *mut Header {
    from_bytes(if v != 0 { b"true" } else { b"false" })
}

/// 3.0 prints as `3.0`, like Python.
pub fn format_float(v: f64) -> String {
    format!("{v:?}")
}

// ---- library functions ----

/// Split on `\n`, dropping a trailing `\r` from each line.
///
/// # Safety
/// `s` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_lines(s: *const Header) -> *mut Header {
    // SAFETY: caller guarantees `s` is a valid UTF-8 string; `list` holds newly allocated strings.
    unsafe {
        let text = std::str::from_utf8_unchecked(bytes(s));
        let list = crate::collections::list::kode_list_new(1);
        for line in text.lines() {
            crate::collections::list::kode_list_push(list, from_bytes(line.as_bytes()) as i64);
        }
        list
    }
}

/// One character (not byte) of the string, or a catchable error.
///
/// A static empty string (`rc = -1`). Error paths return it instead of
/// allocating, so nothing can be leaked when the caller jumps to a handler.
#[repr(C)]
struct StaticStr {
    rc: i64,
    kind: i64,
    len: i64,
}

static EMPTY: StaticStr = StaticStr {
    rc: -1,
    kind: STR,
    len: 0,
};

fn empty() -> *mut Header {
    &EMPTY as *const StaticStr as *mut Header
}

/// One character (not byte) of the string, or a catchable error.
///
/// # Safety
/// `s` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_char_at(s: *const Header, idx: i64) -> *mut Header {
    // SAFETY: caller guarantees `s` is a valid UTF-8 Kode string.
    let text = unsafe { std::str::from_utf8_unchecked(bytes(s)) };
    let n = text.chars().count() as i64;
    if idx < 0 || idx >= n {
        crate::core::error::throw_msg(&format!("string index {idx} is out of range (length {n})"));
        return empty();
    }
    let mut buf = [0u8; 4];
    let ch = text.chars().nth(idx as usize).unwrap_or('\u{fffd}');
    from_bytes(ch.encode_utf8(&mut buf).as_bytes())
}

/// # Safety
/// `s` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_is_empty(s: *const Header) -> i64 {
    // SAFETY: caller guarantees `s` is a valid string.
    unsafe { bytes(s).is_empty() as i64 }
}

/// Non-overlapping occurrences of `sub`.
///
/// # Safety
/// Both pointers must be valid strings.
#[no_mangle]
pub unsafe extern "C" fn kode_str_count(s: *const Header, sub: *const Header) -> i64 {
    // SAFETY: caller guarantees `s` and `sub` are valid strings.
    let (hay, needle) = unsafe { (bytes(s), bytes(sub)) };
    if needle.is_empty() {
        return 0;
    }
    let mut count = 0i64;
    let mut i = 0usize;
    while i + needle.len() <= hay.len() {
        if &hay[i..i + needle.len()] == needle {
            count += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    count
}
