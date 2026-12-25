//! Lists: `[rc][kind = LIST | flags][length][capacity][data pointer]`.
//! Every item takes 8 bytes (ints, float bits, bools, or pointers).

use std::mem::ManuallyDrop;

use crate::core::error::fatal;
use crate::core::object::{
    alloc_object, free_object, kode_release, kode_retain, Header, ITEMS_ARE_REFS, LIST, PACKED1,
    WIDE,
};

const SIZE: usize = 40;

/// The layout the compiler indexes directly, as a struct rather than as three
/// numbers in a comment.
///
/// `Raw` reaches these fields with pointer arithmetic (`add(2)`, `add(3)`,
/// `add(4)`), and `kode-llvm` inlines `getelementptr … i64 16/24/32` on the same
/// object. The assertions below make a change to either side a compile error
/// instead of IR that writes to the wrong offset.
#[repr(C)]
#[allow(dead_code)] // read through `offset_of!`, not through the fields
struct InlinedLayout {
    rc: i64,
    kind: i64,
    len: i64,
    cap: i64,
    data: *mut u64,
}

const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<Header>() == 16);
    assert!(size_of::<InlinedLayout>() == SIZE);
    assert!(offset_of!(InlinedLayout, rc) as u64 == 0);
    assert!(offset_of!(InlinedLayout, kind) as u64 == 8);
    assert!(offset_of!(InlinedLayout, len) as u64 == kode_target::LIST_LEN_OFFSET);
    assert!(offset_of!(InlinedLayout, cap) as u64 == kode_target::LIST_CAP_OFFSET);
    assert!(offset_of!(InlinedLayout, data) as u64 == kode_target::LIST_DATA_OFFSET);
};

struct Raw(*mut Header);

impl Raw {
    // These return raw pointers, not `&mut`, on purpose: several of them are
    // used in one expression, and two `&mut i64` into the same object would be
    // aliasing UB. Writing through the pointer keeps every use an explicit
    // unsafe operation on a `*mut Header` the caller owns.
    unsafe fn len(&self) -> *mut i64 {
        // SAFETY: `self.0` points to a valid 40-byte `LIST` object.
        unsafe { (self.0 as *mut i64).add(2) }
    }
    unsafe fn cap(&self) -> *mut i64 {
        // SAFETY: `self.0` points to a valid 40-byte `LIST` object.
        unsafe { (self.0 as *mut i64).add(3) }
    }
    unsafe fn ptr(&self) -> *mut *mut u64 {
        // SAFETY: `self.0` points to a valid 40-byte `LIST` object.
        unsafe { (self.0 as *mut *mut u64).add(4) }
    }
    unsafe fn is_refs(&self) -> bool {
        // SAFETY: `self.0` points to a valid `LIST` header.
        unsafe { (*self.0).kind & ITEMS_ARE_REFS != 0 }
    }
    /// Run `f` on the items as a `Vec`, then store it back.
    unsafe fn with_vec<R>(&self, f: impl FnOnce(&mut Vec<u64>) -> R) -> R {
        // SAFETY: `ptr`, `len`, and `cap` hold a live `Vec<u64>` owned by `self.0`.
        unsafe {
            let wide = (*self.0).kind & WIDE != 0;
            let (len, cap) = if wide {
                ((*self.len() as usize) * 2, (*self.cap() as usize) * 2)
            } else {
                (*self.len() as usize, *self.cap() as usize)
            };
            let mut v = ManuallyDrop::new(Vec::from_raw_parts(*self.ptr(), len, cap));
            let r = f(&mut v);
            *self.ptr() = v.as_mut_ptr();
            if wide {
                *self.len() = (v.len() / 2) as i64;
                *self.cap() = (v.capacity() / 2) as i64;
            } else {
                *self.len() = v.len() as i64;
                *self.cap() = v.capacity() as i64;
            }
            r
        }
    }
}

#[no_mangle]
pub extern "C" fn kode_list_new(items_are_refs: i64) -> *mut Header {
    unsafe {
        let kind = LIST
            | if items_are_refs != 0 {
                ITEMS_ARE_REFS
            } else {
                0
            };
        let p = alloc_object(SIZE, kind);
        let r = Raw(p);
        let mut v = ManuallyDrop::new(Vec::<u64>::new());
        *r.ptr() = v.as_mut_ptr();
        *r.len() = 0;
        *r.cap() = 0;
        p
    }
}

/// Build a wide list from an existing `Vec` without growing it through pushes.
///
/// # Safety
/// The caller must pass items that match `items_are_refs`: when true, every item
/// is an owned heap handle the new list takes over.
pub(crate) unsafe fn list_from_vec(items: Vec<u64>, items_are_refs: bool) -> *mut Header {
    // SAFETY: caller ensures `items` matches `items_are_refs`; newly allocated list takes ownership.
    unsafe {
        let kind = LIST | if items_are_refs { ITEMS_ARE_REFS } else { 0 };
        let p = alloc_object(SIZE, kind);
        let r = Raw(p);
        let v = ManuallyDrop::new(items);
        *r.ptr() = v.as_ptr() as *mut u64;
        *r.len() = v.len() as i64;
        *r.cap() = v.capacity() as i64;
        p
    }
}

pub unsafe fn drop_list(p: *mut Header) {
    // SAFETY: `p` is being dropped uniquely; free backing buffer, ref elements, and header.
    unsafe {
        let r = Raw(p);
        if (*p).kind & PACKED1 != 0 {
            drop(Vec::from_raw_parts(
                *r.ptr() as *mut u8,
                *r.len() as usize,
                *r.cap() as usize,
            ));
            free_object(p, SIZE);
            return;
        }
        if (*p).kind & WIDE != 0 {
            let v = Vec::from_raw_parts(*r.ptr(), (*r.len() as usize) * 2, (*r.cap() as usize) * 2);
            drop(v);
            free_object(p, SIZE);
            return;
        }
        let refs = r.is_refs();
        let v = Vec::from_raw_parts(*r.ptr(), *r.len() as usize, *r.cap() as usize);
        if refs {
            for item in &v {
                kode_release(*item as *mut Header);
            }
        }
        drop(v);
        free_object(p, SIZE);
    }
}

/// # Safety
/// `p` must be a valid list. The list takes ownership of `raw` if its items are heap values.
#[no_mangle]
pub unsafe extern "C" fn kode_list_push(p: *mut Header, raw: i64) {
    // SAFETY: caller guarantees `p` is a valid list.
    unsafe { Raw(p).with_vec(|v| v.push(raw as u64)) };
}

/// # Safety
/// `p` must be a valid list.
#[no_mangle]
pub unsafe extern "C" fn kode_list_len(p: *const Header) -> i64 {
    // SAFETY: caller guarantees `p` is a valid list.
    unsafe { *Raw(p as *mut Header).len() }
}

/// Returns the item (a borrowed value when it is a heap value).
///
/// # Safety
/// `p` must be a valid list.
#[no_mangle]
pub unsafe extern "C" fn kode_list_get(p: *mut Header, idx: i64, line: i64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid list; bounds are checked before indexing.
    unsafe {
        let r = Raw(p);
        let len = *r.len();
        if idx < 0 || idx >= len {
            fatal(&format!(
                "list index {idx} is out of range (length {len}) at line {line}"
            ));
        }
        *(*r.ptr()).add(idx as usize) as i64
    }
}

/// # Safety
/// `p` must be a valid list. The list takes ownership of `raw` if its items are heap values.
#[no_mangle]
pub unsafe extern "C" fn kode_list_set(p: *mut Header, idx: i64, raw: i64, line: i64) {
    // SAFETY: caller guarantees `p` is a valid list; bounds are checked before indexing.
    unsafe {
        let r = Raw(p);
        let len = *r.len();
        if idx < 0 || idx >= len {
            fatal(&format!(
                "list index {idx} is out of range (length {len}) at line {line}"
            ));
        }
        let slot = (*r.ptr()).add(idx as usize);
        let old = *slot;
        *slot = raw as u64;
        if r.is_refs() {
            kode_release(old as *mut Header);
        }
    }
}

/// Called by compiled code when an inlined list access is out of range.
#[no_mangle]
pub extern "C" fn kode_list_oob(idx: i64, len: i64, line: i64) -> ! {
    fatal(&format!(
        "list index {idx} is out of range (length {len}) at line {line}"
    ));
}

// ---- reading every item, for formatting and library code ----

/// A list's items, wide (8 bytes each) or packed (bool, 1 byte each).
pub(crate) enum Items<'a> {
    Wide(&'a [u64]),
    WidePair(&'a [u64]),
    Packed(&'a [u8]),
}

/// # Safety
/// `p` must be a valid list.
pub(crate) unsafe fn items_for_repr<'a>(p: *const Header) -> Items<'a> {
    // SAFETY: caller guarantees `p` is a valid list whose backing slice has `len` (or `len * 2`) items.
    unsafe {
        let r = Raw(p as *mut Header);
        let len = *r.len() as usize;
        if (*p).kind & PACKED1 != 0 {
            Items::Packed(std::slice::from_raw_parts(*r.ptr() as *const u8, len))
        } else if (*p).kind & WIDE != 0 {
            Items::WidePair(std::slice::from_raw_parts(*r.ptr() as *const u64, len * 2))
        } else {
            Items::Wide(std::slice::from_raw_parts(*r.ptr() as *const u64, len))
        }
    }
}

// ---- lists of bool: one byte per item ----

#[no_mangle]
pub extern "C" fn kode_list_new_packed() -> *mut Header {
    unsafe {
        let p = alloc_object(SIZE, LIST | PACKED1);
        let r = Raw(p);
        let mut v = ManuallyDrop::new(Vec::<u8>::new());
        *r.ptr() = v.as_mut_ptr() as *mut u64;
        *r.len() = 0;
        *r.cap() = 0;
        p
    }
}

/// # Safety
/// `p` must be a valid packed list.
#[no_mangle]
pub unsafe extern "C" fn kode_list_push8(p: *mut Header, raw: i64) {
    // SAFETY: caller guarantees `p` is a valid packed list owning a `Vec<u8>`.
    unsafe {
        let r = Raw(p);
        let mut v = ManuallyDrop::new(Vec::from_raw_parts(
            *r.ptr() as *mut u8,
            *r.len() as usize,
            *r.cap() as usize,
        ));
        v.push(raw as u8);
        *r.ptr() = v.as_mut_ptr() as *mut u64;
        *r.len() = v.len() as i64;
        *r.cap() = v.capacity() as i64;
    }
}

/// Append `count` copies of the low byte of `raw` to a packed `[bool]` list
/// in one exact allocation + `memset` (`write_bytes`).
#[no_mangle]
pub unsafe extern "C" fn kode_list_fill8(p: *mut Header, count: i64, raw: i64) {
    if count <= 0 {
        return;
    }
    // SAFETY: caller guarantees `p` is a valid packed list; `reserve_exact(n)` ensures capacity.
    unsafe {
        let r = Raw(p);
        let n = count as usize;
        let mut v = ManuallyDrop::new(Vec::from_raw_parts(
            *r.ptr() as *mut u8,
            *r.len() as usize,
            *r.cap() as usize,
        ));
        v.reserve_exact(n);
        let old_len = v.len();
        std::ptr::write_bytes(v.as_mut_ptr().add(old_len), raw as u8, n);
        v.set_len(old_len + n);
        *r.ptr() = v.as_mut_ptr() as *mut u64;
        *r.len() = v.len() as i64;
        *r.cap() = v.capacity() as i64;
    }
}

/// # Safety
/// `p` must be a valid packed list.
#[no_mangle]
pub unsafe extern "C" fn kode_list_get8(p: *mut Header, idx: i64, line: i64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid packed list; bounds are checked before indexing.
    unsafe {
        let r = Raw(p);
        let len = *r.len();
        if idx < 0 || idx >= len {
            fatal(&format!(
                "list index {idx} is out of range (length {len}) at line {line}"
            ));
        }
        *(*r.ptr() as *const u8).add(idx as usize) as i64
    }
}

/// # Safety
/// `p` must be a valid packed list.
#[no_mangle]
pub unsafe extern "C" fn kode_list_set8(p: *mut Header, idx: i64, raw: i64, line: i64) {
    // SAFETY: caller guarantees `p` is a valid packed list; bounds are checked before writing.
    unsafe {
        let r = Raw(p);
        let len = *r.len();
        if idx < 0 || idx >= len {
            fatal(&format!(
                "list index {idx} is out of range (length {len}) at line {line}"
            ));
        }
        *(*r.ptr() as *mut u8).add(idx as usize) = raw as u8;
    }
}

// ---- byte buffers ----
//
// `bytes(n)` is a packed list of `n` zero bytes: the same object, so retain,
// release and drop already work, and `size`/`get` reuse the packed accessors.
// Only the range check in `set` is its own (ADR 0043).

/// A buffer of `n` zero bytes.
///
/// # Safety
/// `n` must not be negative.
#[no_mangle]
pub extern "C" fn kode_bytes_new(n: i64) -> *mut Header {
    unsafe {
        if n < 0 {
            fatal(&format!("a byte buffer cannot have {n} bytes"));
        }
        // The size comes from the program, so reserve fallibly: an impossible
        // or unavailable allocation is a runtime error, not a Rust abort.
        let len = n as usize;
        let mut bytes = Vec::new();
        if bytes.try_reserve_exact(len).is_err() {
            fatal(&format!("out of memory (allocating {len} bytes)"));
        }
        bytes.resize(len, 0);
        let p = alloc_object(SIZE, LIST | PACKED1);
        let r = Raw(p);
        let mut v = ManuallyDrop::new(bytes);
        *r.ptr() = v.as_mut_ptr() as *mut u64;
        *r.len() = v.len() as i64;
        *r.cap() = v.capacity() as i64;
        p
    }
}

/// `b.set(i, v)`: one byte, `0..=255`, in range.
///
/// # Safety
/// `p` must be a byte buffer.
#[no_mangle]
pub unsafe extern "C" fn kode_bytes_set(p: *mut Header, idx: i64, value: i64, line: i64) {
    if !(0..=255).contains(&value) {
        fatal(&format!(
            "byte value {value} is not in 0..=255 at line {line}"
        ));
    }
    // SAFETY: caller guarantees `p` is a valid byte buffer (packed list).
    unsafe { kode_list_set8(p, idx, value, line) };
}

// ---- slicing: a copy of a range ----

/// A new list holding `start..end`. Bounds are clamped to the list, so a bound
/// past the end stops at the end and `start >= end` gives an empty list.
///
/// # Safety
/// `p` must be a valid list. Items are retained, so the copy owns them.
#[no_mangle]
pub unsafe extern "C" fn kode_list_slice(p: *mut Header, start: i64, end: i64) -> *mut Header {
    // SAFETY: caller guarantees `p` is a valid list; ref items are retained for the slice.
    unsafe {
        let r = Raw(p);
        let len = *r.len();
        let (s, e) = (start.clamp(0, len), end.clamp(0, len));
        let out = kode_list_new(r.is_refs() as i64);
        if s < e {
            let refs = r.is_refs();
            for item in &items(p)[s as usize..e as usize] {
                if refs {
                    kode_retain(*item as *mut Header);
                }
                kode_list_push(out, *item as i64);
            }
        }
        out
    }
}

/// A new packed list (bools, one byte each) holding `start..end`.
///
/// # Safety
/// `p` must be a valid packed list.
#[no_mangle]
pub unsafe extern "C" fn kode_list_slice8(p: *mut Header, start: i64, end: i64) -> *mut Header {
    // SAFETY: caller guarantees `p` is a valid packed list.
    unsafe {
        let r = Raw(p);
        let len = *r.len();
        let (s, e) = (start.clamp(0, len), end.clamp(0, len));
        let out = kode_list_new_packed();
        if s < e {
            let bytes = std::slice::from_raw_parts(*r.ptr() as *const u8, len as usize);
            for byte in &bytes[s as usize..e as usize] {
                kode_list_push8(out, *byte as i64);
            }
        }
        out
    }
}

// ---- wide lists: two u64 slots per item (optional scalars) ----

#[no_mangle]
pub extern "C" fn kode_list_new_wide() -> *mut Header {
    unsafe {
        let p = alloc_object(SIZE, LIST | WIDE);
        let r = Raw(p);
        let mut v = ManuallyDrop::new(Vec::<u64>::new());
        *r.ptr() = v.as_mut_ptr();
        *r.len() = 0;
        *r.cap() = 0;
        p
    }
}

#[no_mangle]
pub unsafe extern "C" fn kode_list_push_wide(p: *mut Header, value: i64, flag: i64) {
    // SAFETY: caller guarantees `p` is a valid wide list.
    unsafe {
        Raw(p).with_vec(|v| {
            v.push(value as u64);
            v.push(flag as u64);
        });
    }
}

#[no_mangle]
pub unsafe extern "C" fn kode_list_get_wide_value(p: *mut Header, idx: i64, line: i64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid wide list; bounds are checked before indexing.
    unsafe {
        let r = Raw(p);
        let len = *r.len() as usize;
        if idx < 0 || idx as usize >= len {
            fatal(&format!("index {idx} out of range at line {line}"));
        }
        let base = *r.ptr();
        *base.add((idx as usize) * 2) as i64
    }
}

#[no_mangle]
pub unsafe extern "C" fn kode_list_get_wide_flag(p: *mut Header, idx: i64, line: i64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid wide list; bounds are checked before indexing.
    unsafe {
        let r = Raw(p);
        let len = *r.len() as usize;
        if idx < 0 || idx as usize >= len {
            fatal(&format!("index {idx} out of range at line {line}"));
        }
        let base = *r.ptr();
        *base.add((idx as usize) * 2 + 1) as i64
    }
}

#[no_mangle]
pub unsafe extern "C" fn kode_list_set_wide(
    p: *mut Header,
    idx: i64,
    value: i64,
    flag: i64,
    line: i64,
) {
    // SAFETY: caller guarantees `p` is a valid wide list; bounds are checked before writing.
    unsafe {
        let r = Raw(p);
        let len = *r.len() as usize;
        if idx < 0 || idx as usize >= len {
            fatal(&format!("index {idx} out of range at line {line}"));
        }
        let base = *r.ptr();
        *base.add((idx as usize) * 2) = value as u64;
        *base.add((idx as usize) * 2 + 1) = flag as u64;
    }
}

#[no_mangle]
pub unsafe extern "C" fn kode_list_slice_wide(p: *mut Header, start: i64, end: i64) -> *mut Header {
    // SAFETY: caller guarantees `p` is a valid wide list.
    unsafe {
        let r = Raw(p);
        let len = *r.len();
        let (s, e) = (start.clamp(0, len), end.clamp(0, len));
        let out = kode_list_new_wide();
        if s < e {
            let base = *r.ptr();
            for i in s as usize..e as usize {
                kode_list_push_wide(out, *base.add(i * 2) as i64, *base.add(i * 2 + 1) as i64);
            }
        }
        out
    }
}

unsafe fn box_wide_pair(value: i64, flag: i64) -> *mut Header {
    // SAFETY: `kode_obj_new(2, 0)` allocates a 2-field scalar object (fields at offsets 40 and 48).
    unsafe {
        let p = crate::core::object::kode_obj_new(2, 0);
        *((p as *mut i64).add(5)) = value;
        *((p as *mut u8).add(48)) = if flag != 0 { 1 } else { 0 };
        p
    }
}

#[no_mangle]
pub unsafe extern "C" fn kode_list_insert_wide(
    p: *mut Header,
    idx: i64,
    value: i64,
    flag: i64,
    line: i64,
) {
    // SAFETY: caller guarantees `p` is a valid wide list; bounds are checked before inserting.
    unsafe {
        let r = Raw(p);
        let len = *r.len();
        if idx < 0 || idx > len {
            crate::core::error::throw_msg(&format!(
                "insert index {idx} is out of range (length {len}) at line {line}"
            ));
            return;
        }
        r.with_vec(|v| {
            let pos = (idx as usize) * 2;
            v.insert(pos, value as u64);
            v.insert(pos + 1, flag as u64);
        });
    }
}

// ---- library functions for lists ----

/// # Safety
/// `p` must be a list of strings and `sep` a string.
#[no_mangle]
pub unsafe extern "C" fn kode_list_join(p: *mut Header, sep: *const Header) -> *mut Header {
    // SAFETY: caller guarantees `p` is a valid list of strings and `sep` is a valid string.
    unsafe {
        let r = Raw(p);
        let items = std::slice::from_raw_parts(*r.ptr(), *r.len() as usize);
        let sep = crate::text::string::bytes(sep);
        let mut out: Vec<u8> = Vec::new();
        for (i, it) in items.iter().enumerate() {
            if i > 0 {
                out.extend_from_slice(sep);
            }
            out.extend_from_slice(crate::text::string::bytes(*it as *const Header));
        }
        crate::text::string::from_bytes(&out)
    }
}

unsafe fn items_mut<'a>(p: *mut Header) -> &'a mut [u64] {
    // SAFETY: `p` points to a valid non-packed list with `len` initialized `u64` items.
    unsafe {
        let r = Raw(p);
        std::slice::from_raw_parts_mut(*r.ptr(), *r.len() as usize)
    }
}

/// # Safety
/// `p` must be a list of ints.
#[no_mangle]
pub unsafe extern "C" fn kode_list_sort_int(p: *mut Header) {
    // SAFETY: caller guarantees `p` is a valid list of ints.
    unsafe { items_mut(p).sort_by_key(|v| *v as i64) };
}

/// # Safety
/// `p` must be a packed list of bools.
#[no_mangle]
pub unsafe extern "C" fn kode_list_sort_bool(p: *mut Header) {
    // SAFETY: caller guarantees `p` is a valid packed list.
    unsafe {
        let r = Raw(p);
        let len = *r.len() as usize;
        let bytes = std::slice::from_raw_parts_mut(*r.ptr() as *mut u8, len);
        bytes.sort();
    }
}

/// # Safety
/// `p` must be a list of floats.
#[no_mangle]
pub unsafe extern "C" fn kode_list_sort_float(p: *mut Header) {
    // total_cmp is a total order, so NaN cannot make the sort panic (a panic here would abort).
    // SAFETY: caller guarantees `p` is a valid list of floats.
    unsafe { items_mut(p).sort_by(|a, b| f64::from_bits(*a).total_cmp(&f64::from_bits(*b))) };
}

/// # Safety
/// `p` must be a list of strings.
#[no_mangle]
pub unsafe extern "C" fn kode_list_sort_str(p: *mut Header) {
    // SAFETY: caller guarantees `p` is a valid list of strings.
    unsafe {
        items_mut(p).sort_by(|a, b| {
            crate::text::string::bytes(*a as *const Header)
                .cmp(crate::text::string::bytes(*b as *const Header))
        });
    }
}

/// Remove the last item and give it to the caller.
///
/// # Safety
/// `p` must be a list that is not packed.
#[no_mangle]
pub unsafe extern "C" fn kode_list_pop(p: *mut Header) -> i64 {
    // SAFETY: caller guarantees `p` is a valid list.
    unsafe {
        let r = Raw(p);
        if (*p).kind & PACKED1 != 0 {
            if *r.len() == 0 {
                fatal("pop from an empty list");
            }
            let mut v = ManuallyDrop::new(Vec::from_raw_parts(
                *r.ptr() as *mut u8,
                *r.len() as usize,
                *r.cap() as usize,
            ));
            let b = v.pop().unwrap_or(0);
            *r.ptr() = v.as_mut_ptr() as *mut u64;
            *r.len() = v.len() as i64;
            *r.cap() = v.capacity() as i64;
            return b as i64;
        }
        if (*p).kind & WIDE != 0 {
            if *r.len() == 0 {
                fatal("pop from an empty list");
            }
            let (value, flag) = r.with_vec(|v| {
                let f = v.pop().unwrap_or(0);
                let val = v.pop().unwrap_or(0);
                (val, f)
            });
            return box_wide_pair(value as i64, flag as i64) as i64;
        }
        if *r.len() == 0 {
            fatal("pop from an empty list");
        }
        r.with_vec(|v| v.pop().unwrap_or(0)) as i64
    }
}

/// # Safety
/// `p` must be a list that is not packed.
#[no_mangle]
pub unsafe extern "C" fn kode_list_clear(p: *mut Header) {
    // SAFETY: caller guarantees `p` is a valid list.
    unsafe {
        let r = Raw(p);
        if (*p).kind & PACKED1 != 0 {
            let v = Vec::from_raw_parts(*r.ptr() as *mut u8, *r.len() as usize, *r.cap() as usize);
            drop(v);
            let mut empty = ManuallyDrop::new(Vec::<u8>::new());
            *r.ptr() = empty.as_mut_ptr() as *mut u64;
            *r.len() = 0;
            *r.cap() = 0;
            return;
        }
        if (*p).kind & WIDE != 0 {
            let old: Vec<u64> = r.with_vec(std::mem::take);
            drop(old);
            return;
        }
        let refs = r.is_refs();
        let old: Vec<u64> = r.with_vec(std::mem::take);
        if refs {
            for it in old {
                kode_release(it as *mut Header);
            }
        }
    }
}

// ---- searching, reordering and editing ----

unsafe fn items<'a>(p: *mut Header) -> &'a [u64] {
    // SAFETY: `p` points to a valid non-packed list with `len` initialized `u64` items.
    unsafe {
        let r = Raw(p);
        std::slice::from_raw_parts(*r.ptr(), *r.len() as usize)
    }
}

/// # Safety
/// `p` must be a list of ints.
#[no_mangle]
pub unsafe extern "C" fn kode_list_contains_int(p: *mut Header, v: i64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid list of ints.
    unsafe { items(p).iter().any(|x| *x as i64 == v) as i64 }
}

/// # Safety
/// `p` must be a list of floats.
#[no_mangle]
pub unsafe extern "C" fn kode_list_contains_float(p: *mut Header, v: f64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid list of floats.
    unsafe { items(p).iter().any(|x| f64::from_bits(*x) == v) as i64 }
}

/// # Safety
/// `p` must be a list of strings and `v` a string.
#[no_mangle]
pub unsafe extern "C" fn kode_list_contains_str(p: *mut Header, v: *const Header) -> i64 {
    // SAFETY: caller guarantees `p` is a valid list of strings and `v` is a valid string.
    unsafe {
        let needle = crate::text::string::bytes(v);
        items(p)
            .iter()
            .any(|x| crate::text::string::bytes(*x as *const Header) == needle) as i64
    }
}

/// # Safety
/// `p` must be a list of ints.
#[no_mangle]
pub unsafe extern "C" fn kode_list_index_int(p: *mut Header, v: i64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid list of ints.
    unsafe {
        items(p)
            .iter()
            .position(|x| *x as i64 == v)
            .map(|i| i as i64)
            .unwrap_or(-1)
    }
}

/// # Safety
/// `p` must be a list of floats.
#[no_mangle]
pub unsafe extern "C" fn kode_list_index_float(p: *mut Header, v: f64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid list of floats.
    unsafe {
        items(p)
            .iter()
            .position(|x| f64::from_bits(*x) == v)
            .map(|i| i as i64)
            .unwrap_or(-1)
    }
}

/// # Safety
/// `p` must be a list of strings and `v` a string.
#[no_mangle]
pub unsafe extern "C" fn kode_list_index_str(p: *mut Header, v: *const Header) -> i64 {
    // SAFETY: caller guarantees `p` is a valid list of strings and `v` is a valid string.
    unsafe {
        let needle = crate::text::string::bytes(v);
        items(p)
            .iter()
            .position(|x| crate::text::string::bytes(*x as *const Header) == needle)
            .map(|i| i as i64)
            .unwrap_or(-1)
    }
}

/// # Safety
/// `p` must be a packed list of bools.
#[no_mangle]
pub unsafe extern "C" fn kode_list_contains_bool(p: *mut Header, v: i64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid packed list.
    unsafe {
        let r = Raw(p);
        let len = *r.len() as usize;
        let bytes = std::slice::from_raw_parts(*r.ptr() as *const u8, len);
        bytes.iter().any(|b| (*b != 0) == (v != 0)) as i64
    }
}

/// # Safety
/// `p` must be a packed list of bools.
#[no_mangle]
pub unsafe extern "C" fn kode_list_index_bool(p: *mut Header, v: i64) -> i64 {
    // SAFETY: caller guarantees `p` is a valid packed list.
    unsafe {
        let r = Raw(p);
        let len = *r.len() as usize;
        let bytes = std::slice::from_raw_parts(*r.ptr() as *const u8, len);
        bytes
            .iter()
            .position(|b| (*b != 0) == (v != 0))
            .map(|i| i as i64)
            .unwrap_or(-1)
    }
}

/// Reverse in place. Ownership does not change, so nothing is retained or released.
///
/// # Safety
/// `p` must be a list that is not packed.
#[no_mangle]
pub unsafe extern "C" fn kode_list_reverse(p: *mut Header) {
    // SAFETY: caller guarantees `p` is a valid list.
    unsafe {
        let r = Raw(p);
        if (*p).kind & PACKED1 != 0 {
            let len = *r.len() as usize;
            let bytes = std::slice::from_raw_parts_mut(*r.ptr() as *mut u8, len);
            bytes.reverse();
            return;
        }
        if (*p).kind & WIDE != 0 {
            let len = *r.len() as usize;
            r.with_vec(|v| {
                for i in 0..len / 2 {
                    let l = i * 2;
                    let rr = (len - 1 - i) * 2;
                    v.swap(l, rr);
                    v.swap(l + 1, rr + 1);
                }
            });
            return;
        }
        items_mut(p).reverse();
    }
}

/// Insert before `idx`. The list retains the item when it holds heap values.
///
/// # Safety
/// `p` must be a list that is not packed.
#[no_mangle]
pub unsafe extern "C" fn kode_list_insert(p: *mut Header, idx: i64, raw: i64, line: i64) {
    // SAFETY: caller guarantees `p` is a valid list and `idx` is checked against `len`.
    unsafe {
        let r = Raw(p);
        if (*p).kind & WIDE != 0 {
            kode_list_insert_wide(p, idx, raw, 1, line);
            return;
        }
        if (*p).kind & PACKED1 != 0 {
            let len = *r.len();
            if idx < 0 || idx > len {
                crate::core::error::throw_msg(&format!(
                    "insert index {idx} is out of range (length {len}) at line {line}"
                ));
                return;
            }
            let mut v = ManuallyDrop::new(Vec::from_raw_parts(
                *r.ptr() as *mut u8,
                *r.len() as usize,
                *r.cap() as usize,
            ));
            v.insert(idx as usize, raw as u8);
            *r.ptr() = v.as_mut_ptr() as *mut u64;
            *r.len() = v.len() as i64;
            *r.cap() = v.capacity() as i64;
            return;
        }
        let len = *r.len();
        if idx < 0 || idx > len {
            crate::core::error::throw_msg(&format!(
                "insert index {idx} is out of range (length {len}) at line {line}"
            ));
            return;
        }
        if r.is_refs() {
            kode_retain(raw as *mut Header);
        }
        r.with_vec(|v| v.insert(idx as usize, raw as u64));
    }
}

/// Remove one item and release it when the list holds heap values.
///
/// # Safety
/// `p` must be a list that is not packed.
#[no_mangle]
pub unsafe extern "C" fn kode_list_remove_at(p: *mut Header, idx: i64, line: i64) {
    // SAFETY: caller guarantees `p` is a valid list and `idx` is checked against `len`.
    unsafe {
        let r = Raw(p);
        if (*p).kind & PACKED1 != 0 {
            let len = *r.len();
            if idx < 0 || idx >= len {
                crate::core::error::throw_msg(&format!(
                    "remove index {idx} is out of range (length {len}) at line {line}"
                ));
                return;
            }
            let mut v = ManuallyDrop::new(Vec::from_raw_parts(
                *r.ptr() as *mut u8,
                *r.len() as usize,
                *r.cap() as usize,
            ));
            v.remove(idx as usize);
            *r.ptr() = v.as_mut_ptr() as *mut u64;
            *r.len() = v.len() as i64;
            *r.cap() = v.capacity() as i64;
            return;
        }
        if (*p).kind & WIDE != 0 {
            let len = *r.len();
            if idx < 0 || idx >= len {
                crate::core::error::throw_msg(&format!(
                    "remove index {idx} is out of range (length {len}) at line {line}"
                ));
                return;
            }
            r.with_vec(|v| {
                let pos = idx as usize * 2;
                v.remove(pos + 1);
                v.remove(pos);
            });
            return;
        }
        let len = *r.len();
        if idx < 0 || idx >= len {
            crate::core::error::throw_msg(&format!(
                "remove index {idx} is out of range (length {len}) at line {line}"
            ));
            return;
        }
        let refs = r.is_refs();
        let removed = r.with_vec(|v| v.remove(idx as usize));
        if refs {
            kode_release(removed as *mut Header);
        }
    }
}

/// The first item, or a catchable error. The caller gets a new owner when the
/// list holds heap values.
///
/// # Safety
/// `p` must be a list that is not packed.
#[no_mangle]
pub unsafe extern "C" fn kode_list_first(p: *mut Header) -> i64 {
    // SAFETY: caller guarantees `p` is a valid list; non-empty check precedes element read.
    unsafe {
        let r = Raw(p);
        if (*p).kind & PACKED1 != 0 {
            if *r.len() == 0 {
                crate::core::error::throw_msg("`first()` on an empty list");
                return 0;
            }
            return *(*r.ptr() as *const u8) as i64;
        }
        if (*p).kind & WIDE != 0 {
            if *r.len() == 0 {
                crate::core::error::throw_msg("`first()` on an empty list");
                return 0;
            }
            let base = *r.ptr();
            return box_wide_pair(*base as i64, *base.add(1) as i64) as i64;
        }
        if *r.len() == 0 {
            crate::core::error::throw_msg("`first()` on an empty list");
            return 0;
        }
        let raw = *(*r.ptr());
        if r.is_refs() {
            kode_retain(raw as *mut Header);
        }
        raw as i64
    }
}

/// The last item, or a catchable error.
///
/// # Safety
/// `p` must be a list that is not packed.
#[no_mangle]
pub unsafe extern "C" fn kode_list_last(p: *mut Header) -> i64 {
    // SAFETY: caller guarantees `p` is a valid list; non-empty check precedes element read.
    unsafe {
        let r = Raw(p);
        if (*p).kind & PACKED1 != 0 {
            let len = *r.len();
            if len == 0 {
                crate::core::error::throw_msg("`last()` on an empty list");
                return 0;
            }
            return *(*r.ptr() as *const u8).add(len as usize - 1) as i64;
        }
        if (*p).kind & WIDE != 0 {
            let len = *r.len();
            if len == 0 {
                crate::core::error::throw_msg("`last()` on an empty list");
                return 0;
            }
            let base = *r.ptr();
            let idx = len as usize - 1;
            return box_wide_pair(*base.add(idx * 2) as i64, *base.add(idx * 2 + 1) as i64) as i64;
        }
        let len = *r.len();
        if len == 0 {
            crate::core::error::throw_msg("`last()` on an empty list");
            return 0;
        }
        let raw = *(*r.ptr()).add(len as usize - 1);
        if r.is_refs() {
            kode_retain(raw as *mut Header);
        }
        raw as i64
    }
}
