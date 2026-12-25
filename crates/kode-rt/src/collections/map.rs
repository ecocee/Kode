//! Maps with string keys, in insertion order:
//! `[rc][kind = MAP | flags][pointer to MapInner]`.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::collections::list::{kode_list_new, kode_list_push};
use crate::core::error::fatal;
use crate::core::object::{
    alloc_object, free_object, kode_release, kode_retain, Header, ITEMS_ARE_REFS, MAP,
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
    let m = unsafe { inner(p) };
    m.keys.iter().copied().zip(m.vals.iter().copied()).collect()
}

unsafe fn is_refs(p: *const Header) -> bool {
    // SAFETY: `p` points to a valid `MAP` object header.
    unsafe { (*p).kind & ITEMS_ARE_REFS != 0 }
}

#[no_mangle]
pub extern "C" fn kode_map_new(items_are_refs: i64) -> *mut Header {
    unsafe {
        let kind = MAP
            | if items_are_refs != 0 {
                ITEMS_ARE_REFS
            } else {
                0
            };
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

/// Insert or replace. The map retains the key and takes ownership of `raw`
/// if its values are heap values. A key that is already present is not
/// retained (the passed key is left for the caller to release).
///
/// # Safety
/// `p` must be a valid map and `key` a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_map_set(p: *mut Header, key: *mut Header, raw: i64) {
    // SAFETY: caller guarantees `p` is a valid map and `key` is a valid string.
    unsafe {
        let m = inner(p);
        let k = bytes(key);
        // Look up first with the borrowed bytes. Copying the key for a map that
        // already holds it would allocate on every update of an existing entry.
        if let Some(&i) = m.index.get(k) {
            let old = m.vals[i];
            m.vals[i] = raw as u64;
            if is_refs(p) {
                kode_release(old as *mut Header);
            }
            return;
        }
        let kb = k.to_vec();
        kode_retain(key);
        m.index.insert(kb, m.keys.len());
        m.keys.push(key);
        m.vals.push(raw as u64);
    }
}

/// Insert or replace, taking ownership of `key` (no retain; the caller must
/// not release it afterwards). On an existing key the passed key is released
/// here, since it is not stored. Values follow the same ownership rule as
/// `kode_map_set`.
///
/// # Safety
/// `p` must be a valid map and `key` a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_map_set_owned(p: *mut Header, key: *mut Header, raw: i64) {
    // SAFETY: caller guarantees `p` is a valid map and `key` is a valid owned string.
    unsafe {
        let m = inner(p);
        let k = bytes(key);
        if let Some(&i) = m.index.get(k) {
            let old = m.vals[i];
            m.vals[i] = raw as u64;
            if is_refs(p) {
                kode_release(old as *mut Header);
            }
            kode_release(key);
            return;
        }
        let kb = k.to_vec();
        m.index.insert(kb, m.keys.len());
        m.keys.push(key);
        m.vals.push(raw as u64);
    }
}

/// # Safety
/// `p` must be a valid map and `key` a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_map_get(p: *mut Header, key: *mut Header, line: i64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid map and `key` is a valid string.
    let (m, k) = unsafe { (inner(p), bytes(key)) };
    match m.index.get(k) {
        Some(&i) => m.vals[i] as i64,
        None => fatal(&format!(
            "key \"{}\" is not in the map at line {line}",
            String::from_utf8_lossy(k)
        )),
    }
}

/// # Safety
/// `p` must be a valid map and `key` a valid string.
#[no_mangle]
pub unsafe extern "C" fn kode_map_has(p: *mut Header, key: *mut Header) -> i64 {
    // SAFETY: caller guarantees `p` is a valid map and `key` is a valid string.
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
    unsafe { inner(p).vals[i as usize] as i64 }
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
///
/// # Safety
/// `p` must be a valid map.
#[no_mangle]
pub unsafe extern "C" fn kode_map_values(p: *mut Header) -> *mut Header {
    // SAFETY: caller guarantees `p` is a valid map; ref values are retained before pushing.
    unsafe {
        let refs = is_refs(p);
        let list = kode_list_new(refs as i64);
        for v in &inner(p).vals {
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
        let m = inner(p);
        let Some(i) = m.index.remove(bytes(key)) else {
            return;
        };
        let k = m.keys.remove(i);
        let v = m.vals.remove(i);
        kode_release(k);
        if is_refs(p) {
            kode_release(v as *mut Header);
        }
        for pos in m.index.values_mut() {
            if *pos > i {
                *pos -= 1;
            }
        }
    }
}
