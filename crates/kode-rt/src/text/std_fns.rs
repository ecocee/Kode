//! Standard library functions called from compiled code (see `kode-sema/src/std_fns.rs`).
//! Functions that can fail raise a Kode `Error` and return a default value.

use std::time::Duration;

use crate::collections::list::{kode_list_new, kode_list_push, list_from_vec};
use crate::core::error::{fatal, throw_msg};
use crate::core::object::{Header, STR};
use crate::system::clock_time;
use crate::text::string::{bytes, from_bytes, from_repeated};

unsafe fn text<'a>(p: *const Header) -> &'a str {
    // SAFETY: caller guarantees `p` is a valid UTF-8 Kode string.
    unsafe { std::str::from_utf8_unchecked(bytes(p)) }
}

fn string_list(items: impl Iterator<Item = String>) -> *mut Header {
    unsafe {
        let list = kode_list_new(1);
        for s in items {
            kode_list_push(list, from_bytes(s.as_bytes()) as i64);
        }
        list
    }
}

// ---- files, environment, time ----

/// # Safety
/// `path` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_read_file(path: *const Header) -> *mut Header {
    // SAFETY: caller guarantees `path` is a valid UTF-8 string.
    let path_str = unsafe { text(path) };
    match std::fs::read(path_str) {
        Ok(b) => match String::from_utf8(b) {
            Ok(s) => from_bytes(s.as_bytes()),
            Err(_) => {
                throw_msg(&format!("{path_str} is not valid UTF-8 text"));
                std::ptr::null_mut()
            }
        },
        Err(e) => {
            throw_msg(&format!("cannot read {path_str}: {e}"));
            std::ptr::null_mut()
        }
    }
}

/// # Safety
/// Both arguments must be valid strings.
#[no_mangle]
pub unsafe extern "C" fn kode_write_file(path: *const Header, content: *const Header) {
    // SAFETY: caller guarantees `path` and `content` are valid strings.
    let (path_str, raw) = unsafe { (text(path), bytes(content)) };
    if let Err(e) = std::fs::write(path_str, raw) {
        throw_msg(&format!("cannot write {path_str}: {e}"));
    }
}

/// # Safety
/// `path` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_read_dir(path: *const Header) -> *mut Header {
    // SAFETY: caller guarantees `path` is a valid UTF-8 string.
    let dir = unsafe { text(path) };
    match std::fs::read_dir(dir) {
        Ok(entries) => {
            let mut paths: Vec<String> = Vec::new();
            for entry in entries {
                match entry {
                    Ok(e) => paths.push(e.path().to_string_lossy().into_owned()),
                    Err(err) => {
                        throw_msg(&format!("cannot read directory {dir}: {err}"));
                        return std::ptr::null_mut();
                    }
                }
            }
            paths.sort();
            string_list(paths.into_iter())
        }
        Err(e) => {
            throw_msg(&format!("cannot read directory {dir}: {e}"));
            std::ptr::null_mut()
        }
    }
}

/// The kind of a path, without following a symbolic link: a link is neither.
unsafe fn kind_is(path: *const Header, want_dir: bool) -> i64 {
    // SAFETY: caller guarantees `path` is a valid UTF-8 string.
    let path_str = unsafe { text(path) };
    match std::fs::symlink_metadata(path_str) {
        Ok(meta) => {
            if want_dir {
                meta.is_dir() as i64
            } else {
                meta.is_file() as i64
            }
        }
        Err(_) => 0,
    }
}

/// # Safety
/// `path` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_is_file(path: *const Header) -> i64 {
    // SAFETY: caller guarantees `path` is a valid string.
    unsafe { kind_is(path, false) }
}

/// # Safety
/// `path` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_is_dir(path: *const Header) -> i64 {
    // SAFETY: caller guarantees `path` is a valid string.
    unsafe { kind_is(path, true) }
}

#[no_mangle]
pub extern "C" fn kode_args() -> *mut Header {
    // `std::env::args` panics on an argument that is not UTF-8, which aborts the
    // program. As in `read_dir`, an invalid byte becomes U+FFFD instead.
    string_list(
        std::env::args_os()
            .skip(1)
            .map(|arg| arg.to_string_lossy().into_owned()),
    )
}

/// # Safety
/// `name` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_env(name: *const Header) -> *mut Header {
    // SAFETY: caller guarantees `name` is a valid UTF-8 string.
    let key = unsafe { text(name) };
    match std::env::var(key) {
        Ok(v) => from_bytes(v.as_bytes()),
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn kode_sleep(ms: i64) {
    if clock_time::deterministic() {
        clock_time::virtual_sleep(ms);
        return;
    }
    std::thread::sleep(Duration::from_millis(ms.max(0) as u64));
}

/// Nanoseconds since the first clock call in the program (monotonic).
#[no_mangle]
pub extern "C" fn kode_now_ns() -> i64 {
    clock_time::now_ns()
}

/// Milliseconds since the same starting point as `kode_now_ns`.
#[no_mangle]
pub extern "C" fn kode_now_ms() -> i64 {
    clock_time::now_ms()
}

/// One ASCII character as a static string object: `[rc=-1][kind=STR][len=1][byte]`.
#[repr(C)]
#[derive(Clone, Copy)]
struct StaticOneByte {
    rc: i64,
    kind: i64,
    len: i64,
    bytes: [u8; 8],
}

const fn ascii_table() -> [StaticOneByte; 128] {
    let mut table = [StaticOneByte {
        rc: -1,
        kind: STR,
        len: 1,
        bytes: [0; 8],
    }; 128];
    let mut i = 0;
    while i < 128 {
        table[i].bytes[0] = i as u8;
        i += 1;
    }
    table
}

static ASCII_ONE_BYTE: [StaticOneByte; 128] = ascii_table();

#[no_mangle]
pub extern "C" fn kode_chr(n: i64) -> *mut Header {
    // ASCII characters are immutable, so one static string per code point
    // avoids millions of one-byte allocations in loops that build text.
    if (0..128).contains(&n) {
        return &ASCII_ONE_BYTE[n as usize] as *const StaticOneByte as *mut Header;
    }
    // A code point that is not a Unicode scalar value is a mistake worth
    // reporting: returning a replacement character would print text the
    // program never asked for and hide the bad value.
    match u32::try_from(n).ok().and_then(char::from_u32) {
        Some(c) => {
            let mut buf = [0u8; 4];
            from_bytes(c.encode_utf8(&mut buf).as_bytes())
        }
        None => {
            throw_msg(&format!("chr({n}) is not a Unicode scalar value"));
            std::ptr::null_mut()
        }
    }
}

// ---- strings ----

/// # Safety
/// `s` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_size(s: *const Header) -> i64 {
    // SAFETY: caller guarantees `s` is a valid string.
    unsafe { bytes(s).len() as i64 }
}

/// # Safety
/// `s` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_byte_at(s: *const Header, i: i64) -> i64 {
    // SAFETY: caller guarantees `s` is a valid string.
    let b = unsafe { bytes(s) };
    if i < 0 || i as usize >= b.len() {
        fatal(&format!(
            "byte index {i} is out of range (size {})",
            b.len()
        ));
    }
    b[i as usize] as i64
}

/// # Safety
/// `s` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_slice(s: *const Header, a: i64, b: i64) -> *mut Header {
    // SAFETY: caller guarantees `s` is a valid UTF-8 string.
    let t = unsafe { text(s) };
    if a < 0
        || b < a
        || b as usize > t.len()
        || !t.is_char_boundary(a as usize)
        || !t.is_char_boundary(b as usize)
    {
        throw_msg(&format!(
            "slice({a}, {b}) is not valid for a string of size {}",
            t.len()
        ));
        return std::ptr::null_mut();
    }
    from_bytes(&t.as_bytes()[a as usize..b as usize])
}

/// # Safety
/// Both arguments must be valid strings.
#[no_mangle]
pub unsafe extern "C" fn kode_str_contains(s: *const Header, t: *const Header) -> i64 {
    // SAFETY: caller guarantees `s` and `t` are valid UTF-8 strings.
    unsafe { text(s).contains(text(t)) as i64 }
}

/// # Safety
/// Both arguments must be valid strings.
#[no_mangle]
pub unsafe extern "C" fn kode_str_starts_with(s: *const Header, t: *const Header) -> i64 {
    // SAFETY: caller guarantees `s` and `t` are valid UTF-8 strings.
    unsafe { text(s).starts_with(text(t)) as i64 }
}

/// # Safety
/// Both arguments must be valid strings.
#[no_mangle]
pub unsafe extern "C" fn kode_str_ends_with(s: *const Header, t: *const Header) -> i64 {
    // SAFETY: caller guarantees `s` and `t` are valid UTF-8 strings.
    unsafe { text(s).ends_with(text(t)) as i64 }
}

/// # Safety
/// Both arguments must be valid strings.
#[no_mangle]
pub unsafe extern "C" fn kode_str_find(s: *const Header, t: *const Header) -> i64 {
    // SAFETY: caller guarantees `s` and `t` are valid UTF-8 strings.
    unsafe { text(s).find(text(t)).map(|i| i as i64).unwrap_or(-1) }
}

/// # Safety
/// `s` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_upper(s: *const Header) -> *mut Header {
    // SAFETY: caller guarantees `s` is a valid UTF-8 string.
    let s = unsafe { text(s) };
    from_bytes(s.to_uppercase().as_bytes())
}

/// # Safety
/// `s` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_lower(s: *const Header) -> *mut Header {
    // SAFETY: caller guarantees `s` is a valid UTF-8 string.
    let s = unsafe { text(s) };
    from_bytes(s.to_lowercase().as_bytes())
}

/// # Safety
/// `s` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_trim(s: *const Header) -> *mut Header {
    // SAFETY: caller guarantees `s` is a valid UTF-8 string.
    let s = unsafe { text(s) };
    from_bytes(s.trim().as_bytes())
}

/// # Safety
/// All arguments must be valid strings.
#[no_mangle]
pub unsafe extern "C" fn kode_str_replace(
    s: *const Header,
    a: *const Header,
    b: *const Header,
) -> *mut Header {
    // SAFETY: caller guarantees `s`, `a`, and `b` are valid UTF-8 strings.
    let (src, from, to) = unsafe { (text(s), text(a), text(b)) };
    if from.is_empty() {
        return from_bytes(src.as_bytes());
    }
    from_bytes(src.replace(from, to).as_bytes())
}

/// # Safety
/// `s` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_repeat(s: *const Header, n: i64) -> *mut Header {
    // SAFETY: caller guarantees `s` is a valid string.
    let raw = unsafe { bytes(s) };
    from_repeated(raw, n.max(0) as usize)
}

/// # Safety
/// Both arguments must be valid strings.
#[no_mangle]
pub unsafe extern "C" fn kode_str_split(s: *const Header, sep: *const Header) -> *mut Header {
    // SAFETY: caller guarantees `s` and `sep` are valid UTF-8 strings.
    let (t, d) = unsafe { (text(s), text(sep)) };
    if d.is_empty() {
        let mut items = Vec::with_capacity(t.chars().count());
        for c in t.chars() {
            let mut buf = [0u8; 4];
            let piece = c.encode_utf8(&mut buf).as_bytes();
            items.push(from_bytes(piece) as u64);
        }
        // SAFETY: `items` contains newly allocated string pointers.
        return unsafe { list_from_vec(items, true) };
    }
    // Copy each piece straight from the source text, with one exact-size item
    // buffer: no temporary Rust String per word and no list growth copies.
    let mut items = Vec::with_capacity(t.split(d).count());
    for piece in t.split(d) {
        items.push(from_bytes(piece.as_bytes()) as u64);
    }
    // SAFETY: `items` contains newly allocated string pointers.
    unsafe { list_from_vec(items, true) }
}

/// # Safety
/// `s` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_to_int(s: *const Header) -> i64 {
    // SAFETY: caller guarantees `s` is a valid UTF-8 string.
    let t = unsafe { text(s) };
    match t.trim().parse::<i64>() {
        Ok(v) => v,
        Err(_) => {
            throw_msg(&format!("not an int: \"{t}\""));
            0
        }
    }
}

/// # Safety
/// `s` must be a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_str_to_float(s: *const Header) -> f64 {
    // SAFETY: caller guarantees `s` is a valid UTF-8 string.
    let t = unsafe { text(s) };
    match t.trim().parse::<f64>() {
        Ok(v) => v,
        Err(_) => {
            throw_msg(&format!("not a float: \"{t}\""));
            0.0
        }
    }
}
