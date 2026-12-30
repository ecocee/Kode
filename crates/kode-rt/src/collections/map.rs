//! Maps with string keys, in insertion order:
//! `[rc][kind = MAP | flags][pointer to MapInner]`.
//!
//! A normal map stores one `u64` per value. A map of optional scalars (ADR
//! 0074) sets `WIDE` and stores two `u64` slots per value: the value first,
//! then the `present` flag. Keys are strings and always reference counted.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::collections::list::{
    kode_list_new, kode_list_new_wide, kode_list_push, kode_list_push_wide,
};
use crate::core::error::fatal;
use crate::core::object::{
    alloc_object, free_object, kode_release, kode_retain, Header, ITEMS_ARE_REFS, MAP, WIDE,
};
use crate::text::string::bytes;

/// Small, fast hash for string keys. FNV-1a avoids the generic SipHash cost on
/// the short keys that maps usually hold. Maps keep insertion order separately.
#[derive(Default)]
struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn write(&mut self, bytes: &[u8]) {
        let mut h = 0xcbf29ce484222325u64;
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        self.0 = h;
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

type KeyMap = HashMap<Vec<u8>, usize, BuildHasherDefault<KeyHasher>>;

struct MapInner {
    keys: Vec<*mut Header>,
    /// One slot per value, or value+flag pairs when the map is wide.
    vals: Vec<u64>,
    index: KeyMap,
}

unsafe fn inner<'a>(p: *const Header) -> &'a mut MapInner {
    // SAFETY: `p` points to a valid `MAP` object whose `MapInner` pointer is at offset 16.
    unsafe { &mut **((p as *const *mut MapInner).add(2)) }
}

/// Key/value pairs in insertion order. The pointers are borrowed: they are valid
/// while the map is alive and no item is removed.
pub(crate) unsafe fn entries(p: *const Header) -> Vec<(*mut Header, u64)> {
    // SAFETY: caller guarantees `p` is a valid map.
    unsafe {
        let m = inner(p);
        let stride = stride(p);
        m.keys
            .iter()
            .enumerate()
            .map(|(i, k)| (*k, m.vals[i * stride]))
            .collect()
    }
}

/// Keys, values and present flags in insertion order. For a normal map the
/// flag is always 1; for a wide map it is the stored 0/1 flag.
pub(crate) unsafe fn entries_wide(p: *const Header) -> Vec<(*mut Header, u64, u64)> {
    // SAFETY: caller guarantees `p` is a valid map.
    unsafe {
        let m = inner(p);
        let wide = is_wide(p);
        m.keys
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let pos = if wide { i * 2 } else { i };
                let flag = if wide { m.vals[pos + 1] } else { 1 };
                (*k, m.vals[pos], flag)
            })
            .collect()
    }
}

unsafe fn is_refs(p: *const Header) -> bool {
    // SAFETY: `p` points to a valid `MAP` object header.
    unsafe { (*p).kind & ITEMS_ARE_REFS != 0 }
}

unsafe fn is_wide(p: *const Header) -> bool {
    // SAFETY: `p` points to a valid `MAP` object header.
    unsafe { (*p).kind & WIDE != 0 }
}

/// Slots per value: 2 for a wide map, 1 otherwise.
unsafe fn stride(p: *const Header) -> usize {
    if unsafe { is_wide(p) } {
        2
    } else {
        1
    }
}

unsafe fn alloc_map(kind: i64) -> *mut Header {
    // SAFETY: the caller supplies a valid kind; the header is initialized here.
    unsafe {
        let p = alloc_object(24, kind);
        let b = Box::new(MapInner {
            keys: Vec::new(),
            vals: Vec::new(),
            index: KeyMap::default(),
        });
        *((p as *mut *mut MapInner).add(2)) = Box::into_raw(b);
        p
    }
}

#[no_mangle]
pub extern "C" fn kode_map_new(items_are_refs: i64) -> *mut Header {
    unsafe {
        alloc_map(
            MAP | if items_are_refs != 0 {
                ITEMS_ARE_REFS
            } else {
                0
            },
        )
    }
}

/// A map whose values are optional scalars: two slots (value, flag) per entry.
#[no_mangle]
pub extern "C" fn kode_map_new_wide() -> *mut Header {
    unsafe { alloc_map(MAP | WIDE) }
}

pub unsafe fn drop_map(p: *mut Header) {
    // SAFETY: `p` is being dropped uniquely; release keys, ref values, `MapInner`, and header.
    unsafe {
        let refs = is_refs(p);
        let b = Box::from_raw(*((p as *mut *mut MapInner).add(2)));
        for k in &b.keys {
            kode_release(*k);
        }
        if refs {
            for v in &b.vals {
                kode_release(*v as *mut Header);
            }
        }
        drop(b);
        free_object(p, 24);
    }
}

/// Insert or replace one entry. `owned_key` selects whether the map retains the
/// key or takes the caller's reference.
unsafe fn put(p: *mut Header, key: *mut Header, raw: i64, flag: u64, owned_key: bool) {
    // SAFETY: caller guarantees `p` is a valid map and `key` a valid string.
    unsafe {
        let wide = is_wide(p);
        let refs = is_refs(p);
        let m = inner(p);
        let k = bytes(key);
        let flag = u64::from(flag != 0);
        // Look up first with the borrowed bytes. Copying the key for a map that
        // already holds it would allocate on every update of an existing entry.
        if let Some(&i) = m.index.get(k) {
            let pos = i * if wide { 2 } else { 1 };
            let old = m.vals[pos];
            m.vals[pos] = raw as u64;
            if wide {
                m.vals[pos + 1] = flag;
            }
            if refs {
                kode_release(old as *mut Header);
            }
            if owned_key {
                kode_release(key);
            }
            return;
        }
        let kb = k.to_vec();
        if !owned_key {
            kode_retain(key);
        }
        m.index.insert(kb, m.keys.len());
        m.keys.push(key);
        m.vals.push(raw as u64);
        if wide {
            m.vals.push(flag);
        }
    }
}

/// Insert or replace. The map retains the key and takes ownership of `raw`
/// if its values are heap values. A key that is already present is not
/// retained (the passed key is left for the caller to release).
///
/// # Safety
/// `p` must be a valid map and `key` a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_map_set(p: *mut Header, key: *mut Header, raw: i64) {
    // SAFETY: caller guarantees `p` and `key` are valid.
    unsafe { put(p, key, raw, 0, false) }
}

/// Insert or replace, taking ownership of `key` (no retain; the caller must
/// not release it afterwards). On an existing key the passed key is released
/// here, since it is not stored. Values follow the same ownership rule as
/// `kode_map_set`.
///
/// # Safety
/// `p` must be a valid map and `key` a valid owned string.
#[no_mangle]
pub unsafe extern "C" fn kode_map_set_owned(p: *mut Header, key: *mut Header, raw: i64) {
    // SAFETY: caller guarantees `p` and `key` are valid.
    unsafe { put(p, key, raw, 0, true) }
}

/// Insert or replace an entry in a wide map. The flag is 0 (none) or 1
/// (present). Keys and values follow the same ownership rules as `kode_map_set`.
///
/// # Safety
/// `p` must be a valid wide map and `key` a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_map_set_wide(p: *mut Header, key: *mut Header, raw: i64, flag: i64) {
    // SAFETY: caller guarantees `p` and `key` are valid.
    unsafe { put(p, key, raw, flag as u64, false) }
}

/// [`kode_map_set_wide`] taking ownership of `key`.
///
/// # Safety
/// `p` must be a valid wide map and `key` a valid owned string.
#[no_mangle]
pub unsafe extern "C" fn kode_map_set_wide_owned(
    p: *mut Header,
    key: *mut Header,
    raw: i64,
    flag: i64,
) {
    // SAFETY: caller guarantees `p` and `key` are valid.
    unsafe { put(p, key, raw, flag as u64, true) }
}

unsafe fn get_pos(p: *mut Header, key: *mut Header, line: i64) -> usize {
    // SAFETY: caller guarantees `p` is a valid map and `key` a valid string.
    unsafe {
        let (m, k) = (inner(p), bytes(key));
        match m.index.get(k) {
            Some(&i) => i,
            None => fatal(&format!(
                "key \"{}\" is not in the map at line {line}",
                String::from_utf8_lossy(k)
            )),
        }
    }
}

/// # Safety
/// `p` must be a valid map and `key` a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_map_get(p: *mut Header, key: *mut Header, line: i64) -> i64 {
    // SAFETY: caller guarantees `p` and `key` are valid.
    unsafe {
        let i = get_pos(p, key, line);
        let pos = i * stride(p);
        inner(p).vals[pos] as i64
    }
}

/// The value slot of a wide map entry. A missing key raises the same error as
/// `kode_map_get`; a narrow map is read as if every value were present.
///
/// # Safety
/// `p` must be a valid map and `key` a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_map_get_wide_value(
    p: *mut Header,
    key: *mut Header,
    line: i64,
) -> i64 {
    // SAFETY: caller guarantees `p` and `key` are valid.
    unsafe {
        let i = get_pos(p, key, line);
        inner(p).vals[i * stride(p)] as i64
    }
}

/// The present flag of a wide map entry: 0 for none, 1 for present.
///
/// # Safety
/// `p` must be a valid map and `key` a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_map_get_wide_flag(
    p: *mut Header,
    key: *mut Header,
    line: i64,
) -> i64 {
    // SAFETY: caller guarantees `p` and `key` are valid.
    unsafe {
        let i = get_pos(p, key, line);
        if is_wide(p) {
            inner(p).vals[i * 2 + 1] as i64
        } else {
            1
        }
    }
}

/// # Safety
/// `p` must be a valid map and `key` a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_map_has(p: *mut Header, key: *mut Header) -> i64 {
    // SAFETY: caller guarantees `p` is a valid map and `key` a valid string.
    unsafe { inner(p).index.contains_key(bytes(key)) as i64 }
}

/// # Safety
/// `p` must be a valid map.
#[no_mangle]
pub unsafe extern "C" fn kode_map_len(p: *mut Header) -> i64 {
    // SAFETY: caller guarantees `p` is a valid map.
    unsafe { inner(p).keys.len() as i64 }
}

/// # Safety
/// `p` must be a valid map and `i` in range.
#[no_mangle]
pub unsafe extern "C" fn kode_map_key_at(p: *mut Header, i: i64) -> *mut Header {
    // SAFETY: caller guarantees `p` is a valid map and `i` is in bounds.
    unsafe { inner(p).keys[i as usize] }
}

/// # Safety
/// `p` must be a valid map and `i` in range.
#[no_mangle]
pub unsafe extern "C" fn kode_map_val_at(p: *mut Header, i: i64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid map and `i` is in bounds.
    unsafe { inner(p).vals[(i as usize) * stride(p)] as i64 }
}

/// The value slot of the `i`-th wide map entry.
///
/// # Safety
/// `p` must be a valid map and `i` in range.
#[no_mangle]
pub unsafe extern "C" fn kode_map_val_at_wide_value(p: *mut Header, i: i64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid map and `i` is in bounds.
    unsafe { inner(p).vals[(i as usize) * stride(p)] as i64 }
}

/// The present flag of the `i`-th wide map entry.
///
/// # Safety
/// `p` must be a valid map and `i` in range.
#[no_mangle]
pub unsafe extern "C" fn kode_map_val_at_wide_flag(p: *mut Header, i: i64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid map and `i` is in bounds.
    unsafe {
        if is_wide(p) {
            inner(p).vals[(i as usize) * 2 + 1] as i64
        } else {
            1
        }
    }
}

/// A new list holding the keys.
///
/// # Safety
/// `p` must be a valid map.
#[no_mangle]
pub unsafe extern "C" fn kode_map_keys(p: *mut Header) -> *mut Header {
    let list = kode_list_new(1);
    // SAFETY: caller guarantees `p` is a valid map; each key is retained before pushing.
    unsafe {
        for k in &inner(p).keys {
            kode_retain(*k);
            kode_list_push(list, *k as i64);
        }
    }
    list
}

/// A new list holding the values, in insertion order. Heap values are retained.
/// A wide map returns a wide list of value/flag pairs.
///
/// # Safety
/// `p` must be a valid map.
#[no_mangle]
pub unsafe extern "C" fn kode_map_values(p: *mut Header) -> *mut Header {
    // SAFETY: caller guarantees `p` is a valid map; ref values are retained before pushing.
    unsafe {
        let wide = is_wide(p);
        let refs = is_refs(p);
        let m = inner(p);
        if wide {
            let list = kode_list_new_wide();
            for i in 0..m.keys.len() {
                kode_list_push_wide(list, m.vals[i * 2] as i64, m.vals[i * 2 + 1] as i64);
            }
            return list;
        }
        let list = kode_list_new(refs as i64);
        for v in &m.vals {
            if refs {
                kode_retain(*v as *mut Header);
            }
            kode_list_push(list, *v as i64);
        }
        list
    }
}

/// Remove a key (and release its value). Missing keys are ignored.
///
/// # Safety
/// `p` must be a valid map and `key` a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_map_remove(p: *mut Header, key: *mut Header) {
    // SAFETY: caller guarantees `p` is a valid map and `key` is a valid string.
    unsafe {
        let wide = is_wide(p);
        let refs = is_refs(p);
        let m = inner(p);
        let Some(i) = m.index.remove(bytes(key)) else {
            return;
        };
        let k = m.keys.remove(i);
        let v = if wide {
            let pos = i * 2;
            let val = m.vals[pos];
            m.vals.remove(pos);
            m.vals.remove(pos);
            val
        } else {
            m.vals.remove(i)
        };
        kode_release(k);
        if refs {
            kode_release(v as *mut Header);
        }
        for pos in m.index.values_mut() {
            if *pos > i {
                *pos -= 1;
            }
        }
    }
}
