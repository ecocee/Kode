//! Every heap value starts with the same header: `[refcount: i64][kind: i64]`.
//! A refcount of -1 marks a static value (a string literal) that is never freed.

use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::collections::{HashMap, HashSet};
use std::ptr::addr_of_mut;
use std::sync::atomic::{fence, AtomicBool, AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};

pub const STR: i64 = 1;
pub const LIST: i64 = 2;
pub const MAP: i64 = 3;
pub const OBJ: i64 = 4;
pub const TASK: i64 = 5;
pub const CHAN: i64 = 6;
pub const BUFFER: i64 = 7;

/// Set in `kind` for lists and maps whose items are heap values.
pub const ITEMS_ARE_REFS: i64 = 1 << 8;

/// Set in `kind` for lists that store one byte per item (lists of bool).
pub const PACKED1: i64 = 1 << 9;

/// Set in `kind` for lists and maps that store two u64 slots per item (value and flag)
/// when their items are optional scalars (ADR 0058, ADR 0074).
pub const WIDE: i64 = 1 << 10;

/// Set in `kind` for weak objects, which do not keep their referents alive.
pub const WEAK: i64 = 1i64 << 32;

/// Strong count while a class instance is running its destructor. Weak drops
/// must not free the shell during this window.
const DROPPING: i64 = -2;

#[repr(C)]
pub struct Header {
    pub rc: i64,
    pub kind: i64,
}

static LIVE: AtomicI64 = AtomicI64::new(0);

/// Count live objects (only for `KODE_LEAK_CHECK`).
pub static COUNT_LIVE: AtomicBool = AtomicBool::new(false);

/// Adjust the live-object counter when `KODE_LEAK_CHECK=1`.
pub fn bump_live(delta: i64) {
    if COUNT_LIVE.load(Ordering::Relaxed) {
        if delta >= 0 {
            LIVE.fetch_add(delta, Ordering::Relaxed);
        } else {
            LIVE.fetch_sub(-delta, Ordering::Relaxed);
        }
    }
}

// ---- opt-in cycle collector (ADR 0066) ----
//
// Trial deletion over a snapshot of the live class instances. It is OFF by
// default (`KODE_CYCLE_COLLECT=1` turns it on) and takes a whole-registry
// snapshot at a safe point (`kode_rt_finish`), so no field-store barrier is
// needed: a store cannot slip between the snapshot and the trial counts
// because collection does not run concurrently with the program. The flag is
// checked per allocation/free and costs one relaxed load when off.

/// True when the collector is opted in. Read once in `kode_rt_init`.
static CYCLE_COLLECT: AtomicBool = AtomicBool::new(false);

/// True when `KODE_LEAK_CHECK` is enabled, so `CLASS_REGISTRY` records live
/// class instances for read-only exit-time cycle diagnostics.
static TRACK_CLASSES: AtomicBool = AtomicBool::new(false);

/// Set when the runtime starts a background thread. The snapshot collector is
/// only safe while the program is single-threaded; once a thread exists it
/// skips collection, leaving the old reference-counting result unchanged.
static THREADS_STARTED: AtomicBool = AtomicBool::new(false);

/// Serializes a collection with itself. It does not synchronize with other
/// threads: those make `THREADS_STARTED` true, which skips collection.
static GC_LOCK: Mutex<()> = Mutex::new(());

/// Every live class instance while the collector is opted in, by address.
static CLASS_REGISTRY: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();

fn registry() -> &'static Mutex<HashSet<usize>> {
    CLASS_REGISTRY.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Record that the runtime started a background thread (tasks, HTTP client or
/// server, TLS server). Called by the entry points that spawn threads.
pub fn mark_threads_started() {
    THREADS_STARTED.store(true, Ordering::Release);
}

fn collect_enabled() -> bool {
    CYCLE_COLLECT.load(Ordering::Relaxed)
}

fn track_enabled() -> bool {
    CYCLE_COLLECT.load(Ordering::Relaxed) || TRACK_CLASSES.load(Ordering::Relaxed)
}

/// Remember a new class object. Only runs when the collector or leak checker is opted in.
unsafe fn register_class(p: *mut Header) {
    if track_enabled() {
        registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(p as usize);
    }
}

/// Drop a destroyed object from the registry. Called at the start of `drop_obj`
/// so a dead shell that still has weak links is never seen by a collection.
unsafe fn unregister_class(p: *mut Header) {
    if track_enabled() {
        registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&(p as usize));
    }
}

// Per-thread live count for the tests in this crate. `LIVE` is process-wide, and
// `cargo test` runs tests in parallel, so a delta measured on it can include
// another test's allocations. The thread-local count is exact for tests that
// allocate and free on one thread, without weakening the assertions.
#[cfg(test)]
thread_local! {
    static LOCAL_COUNTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LOCAL_LIVE: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn local_count(delta: i64) {
    if LOCAL_COUNTING.with(|on| on.get()) {
        LOCAL_LIVE.with(|live| live.set(live.get() + delta));
    }
}

pub fn live_objects() -> i64 {
    LIVE.load(Ordering::Relaxed)
}

pub fn layout(size: usize) -> Layout {
    Layout::from_size_align(size, 8).expect("object too large")
}

/// The layout for an allocation whose size may come from the program.
///
/// `bytes(n)` and `s.repeat(n)` pass a user-controlled size, so a request above
/// `isize::MAX` must become a runtime error instead of a Rust panic.
fn alloc_layout(size: usize) -> Layout {
    match Layout::from_size_align(size, 8) {
        Ok(l) => l,
        Err(_) => crate::core::error::fatal(&format!("out of memory (allocating {size} bytes)")),
    }
}

/// Allocate zeroed memory with a header (refcount 1).
///
/// # Safety
/// `size` must be at least `size_of::<Header>()` (16 bytes) and 8-byte aligned.
pub unsafe fn alloc_object(size: usize, kind: i64) -> *mut Header {
    let l = alloc_layout(size);
    // SAFETY: `l` has non-zero 8-byte alignment checked by `alloc_layout`.
    let p = unsafe { alloc_zeroed(l) } as *mut Header;

    if p.is_null() {
        // Report the size before aborting: `handle_alloc_error` prints a Rust
        // message and aborts, which tells a server operator nothing about what
        // the program was doing when the allocation failed.
        crate::core::error::fatal(&format!("out of memory (allocating {size} bytes)"));
    }

    // SAFETY: `p` is newly allocated, non-null, and at least `size_of::<Header>()` bytes.
    unsafe {
        (*p).kind = kind;
        // Write the first count through the atomic too: every access to `rc` is then
        // atomic for the whole life of the object, which is the invariant the
        // retain/release protocol below relies on.
        rc_atomic(p).store(1, Ordering::Relaxed);
    }

    if COUNT_LIVE.load(Ordering::Relaxed) {
        LIVE.fetch_add(1, Ordering::Relaxed);
    }

    #[cfg(test)]
    local_count(1);

    p
}

/// Free an allocated object.
///
/// # Safety
/// `p` must have been allocated by `alloc_object(size, _)` and no references to `p` may remain.
pub unsafe fn free_object(p: *mut Header, size: usize) {
    // SAFETY: caller guarantees `p` was allocated with `layout(size)` and is uniquely owned.
    unsafe { dealloc(p as *mut u8, layout(size)) };

    if COUNT_LIVE.load(Ordering::Relaxed) {
        LIVE.fetch_sub(1, Ordering::Relaxed);
    }

    #[cfg(test)]
    local_count(-1);
}

/// Called first thing in `main`.
#[no_mangle]
pub extern "C" fn kode_rt_init() {
    if std::env::var_os("KODE_LEAK_CHECK").is_some() {
        COUNT_LIVE.store(true, Ordering::Relaxed);
        TRACK_CLASSES.store(true, Ordering::Relaxed);
    }
    // ADR 0066: the cycle collector is opt-in and off by default.
    if std::env::var_os("KODE_CYCLE_COLLECT").is_some() {
        CYCLE_COLLECT.store(true, Ordering::Relaxed);
    }
}

/// View the refcount as an atomic.
///
/// Every access to `rc`, in every thread, goes through this, so the field is never
/// touched both atomically and non-atomically.
#[inline(always)]
unsafe fn rc_atomic<'a>(p: *mut Header) -> &'a AtomicI64 {
    // SAFETY: caller guarantees `p` points to a valid `Header` with `rc` at offset 0.
    unsafe { AtomicI64::from_ptr(addr_of_mut!((*p).rc)) }
}

/// Outlined last-owner path of `kode_release`. Keeping this cold keeps the
/// hot decrement function small and avoids saving registers it does not use.
#[cold]
#[inline(never)]
unsafe fn release_last(p: *mut Header) {
    fence(Ordering::Acquire);
    // SAFETY: `p` is uniquely owned at `rc == 1` (now `DROPPING`).
    unsafe {
        let kind = (*p).kind & 0xff;
        if kind != OBJ {
            rc_atomic(p).store(0, Ordering::Release);
        }
        match kind {
            STR => crate::text::string::drop_str(p),
            LIST => crate::collections::list::drop_list(p),
            MAP => crate::collections::map::drop_map(p),
            OBJ => drop_obj(p),
            TASK => crate::net::task::drop_task(p),
            CHAN => crate::net::channel::drop_chan(p),
            BUFFER => crate::text::buffer::drop_buffer(p),
            _ => {}
        }
    }
}

#[cold]
#[inline(never)]
fn retain_overflow() -> ! {
    fatal_refcount("retain overflow");
}

/// # Safety
/// `p` must be null or a valid object.
#[no_mangle]
pub unsafe extern "C" fn kode_retain(p: *mut Header) {
    if p.is_null() {
        return;
    }

    // Always atomic. Any object can be handed to a task or a channel, and the
    // runtime cannot know which ones will be, so the decision cannot be made per
    // object without proving it never escapes. A global "threads exist" switch
    // is not sound either: a thread that read it before the switch would then
    // touch this field non-atomically while another thread touched it
    // atomically, which is undefined behaviour for the same memory.
    //
    // Use a CAS loop instead of load-then-fetch_add so that a concurrent
    // release cannot free the object between our load and our increment: if
    // the count moved to 0 (or changed) in the meantime, the CAS fails and we
    // retry, observing the new value. A count of 0 means the object is already
    // gone, so we must not touch it.
    // SAFETY: `p` is non-null and points to a valid `Header`.
    let rc = unsafe { rc_atomic(p) };
    loop {
        let cur = rc.load(Ordering::Acquire);
        if cur <= 0 {
            return;
        }
        if cur == i64::MAX {
            retain_overflow();
        }
        match rc.compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return,
            Err(_) => continue,
        }
    }
}

/// # Safety
/// `p` must be null or a valid object.
#[no_mangle]
pub unsafe extern "C" fn kode_release(p: *mut Header) {
    if p.is_null() {
        return;
    }

    // SAFETY: `p` is non-null and points to a valid `Header`.
    let rc = unsafe { rc_atomic(p) };

    // CAS loop: never decrement a count that is already 0 (the object is gone),
    // and never race a concurrent retain/release on the same memory.
    loop {
        let cur = rc.load(Ordering::Acquire);
        if cur <= 0 {
            return;
        }
        let next = if cur == 1 { DROPPING } else { cur - 1 };
        match rc.compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => {
                if cur == 1 {
                    // SAFETY: we transitioned `rc` from `1` to `DROPPING` exclusively.
                    unsafe { release_last(p) };
                }
                return;
            }
            Err(_) => continue,
        }
    }
}

fn fatal_refcount(what: &str) -> ! {
    crate::core::error::fatal(&format!("reference count {what}"));
}

// ---- class instances: [rc][kind | nfields << 16][refmask][fields...] ----

/// # Safety
/// Always safe to call; the result is owned by the caller.
#[no_mangle]
pub unsafe extern "C" fn kode_obj_new(nfields: i64, refmask: i64) -> *mut Header {
    // Weak-capable layout: fields start at slot 5 for up to 64 slots.
    let size = class_base(nfields as usize) + 8 * nfields as usize;

    // SAFETY: `size >= 40` accommodates header, refmask, weakmask, weak_rc, and `nfields` slots.
    unsafe {
        let p = alloc_object(size, OBJ | (nfields << 16) | WEAK);
        *((p as *mut i64).add(2)) = refmask;
        *((p as *mut i64).add(3)) = 0;
        AtomicI64::from_ptr((p as *mut i64).add(4)).store(0, Ordering::Relaxed);
        register_class(p);
        p
    }
}

/// A class instance that remembers its class ID (bits 8..16 of `kind`),
/// so an interface call can dispatch to the right method.
///
/// # Safety
/// Always safe to call; the result is owned by the caller.
#[no_mangle]
pub unsafe extern "C" fn kode_obj_new_class(
    nfields: i64,
    refmask: i64,
    class_id: i64,
    weakmask: i64,
) -> *mut Header {
    // Every class instance is weak-capable: it carries a weak reference
    // count so that weak references to it can observe its destruction
    // without accessing freed memory. `weakmask` is 0 for objects with no
    // weak fields.
    let size = class_base(nfields as usize) + 8 * nfields as usize;
    let kind = OBJ | ((class_id & 0xff) << 8) | (nfields << 16) | WEAK;

    // SAFETY: `size >= 40` accommodates header, masks, weak_rc, and `nfields` slots.
    unsafe {
        let p = alloc_object(size, kind);
        *((p as *mut i64).add(2)) = refmask;
        *((p as *mut i64).add(3)) = weakmask;
        AtomicI64::from_ptr((p as *mut i64).add(4)).store(0, Ordering::Relaxed);
        register_class(p);
        p
    }
}

/// The class ID stored in a class instance.
/// Returns 0 for objects made by the runtime.
#[no_mangle]
pub extern "C" fn kode_obj_class(p: *mut Header) -> i64 {
    if p.is_null() {
        return -1;
    }

    unsafe { ((*p).kind >> 8) & 0xff }
}

/// The enum variant tag. An enum object stores it where a class id goes, so
/// `match` and `is` read it from the same bits (ADR 0039 §3).
///
/// # Safety
/// `p` must be null or an enum object built by `kode_obj_new_class`.
#[no_mangle]
pub unsafe extern "C" fn kode_enum_tag(p: *mut Header) -> i64 {
    if p.is_null() {
        return -1;
    }

    // SAFETY: caller guarantees `p` is a valid enum object header.
    (unsafe { (*p).kind } >> 8) & 0xff
}

/// Mask words a class needs: one per 64 slots, at least one.
fn class_words(nfields: usize) -> usize {
    nfields.max(1).div_ceil(64)
}

/// Byte offset of the first field. Up to 64 slots this is 40; each further 64
/// slots adds one reference and one weak mask word after the weak count.
fn class_base(nfields: usize) -> usize {
    40 + 16 * (class_words(nfields) - 1)
}

/// Read mask word `w` for a class. Word 0 is the inline mask at `first_offset`;
/// the extra words start at `extra_offset`.
pub(crate) unsafe fn mask_word(
    p: *const Header,
    first_offset: usize,
    extra_offset: usize,
    w: usize,
) -> i64 {
    // SAFETY: caller guarantees `p` has enough mask words for word index `w`.
    unsafe {
        if w == 0 {
            *((p as *const i64).add(first_offset / 8))
        } else {
            *((p as *const i64).add(extra_offset / 8 + w - 1))
        }
    }
}

/// Visit every strong field of a class instance, with the layout rules
/// `drop_obj` uses: one reference mask word (plus extra words past 64 slots),
/// and a field area after the weak count and any extra mask words.
unsafe fn for_each_strong_field(p: *mut Header, mut f: impl FnMut(*mut Header)) {
    // SAFETY: caller guarantees `p` is a live `OBJ` with valid `nfields` and masks.
    unsafe {
        let nfields = (((*p).kind >> 16) & 0xFFFF) as usize;
        if nfields == 0 {
            return;
        }
        if ((*p).kind & WEAK) != 0 {
            let base = class_base(nfields);
            let fields = (p as *mut *mut Header).add(base / 8);
            for i in 0..nfields {
                let w = i / 64;
                let mask = mask_word(p, 16, 40, w);
                if mask & (1i64 << (i % 64)) != 0 {
                    f(*fields.add(i));
                }
            }
        } else {
            let mask = *((p as *const i64).add(2));
            let fields = (p as *mut *mut Header).add(3);
            for i in 0..nfields.min(63) {
                if mask & (1 << i) != 0 {
                    f(*fields.add(i));
                }
            }
        }
    }
}

/// Visit every weak field of a class instance. Weak fields do not take part in
/// the trial counts; they are only dropped when the object is freed.
unsafe fn for_each_weak_field(p: *mut Header, mut f: impl FnMut(*mut Header)) {
    // SAFETY: caller guarantees `p` is a live `OBJ` with valid `nfields` and weak masks.
    unsafe {
        let nfields = (((*p).kind >> 16) & 0xFFFF) as usize;
        if nfields == 0 || ((*p).kind & WEAK) == 0 {
            return;
        }
        let weakmask = *((p as *const i64).add(3));
        if weakmask == 0 {
            // A wide object could still have weak fields in the extra mask words;
            // check only when the inline word is zero is not enough, so fall
            // through for nfields > 64 (the common case has no weak fields).
            if nfields <= 64 {
                return;
            }
        }
        let base = class_base(nfields);
        let fields = (p as *mut *mut Header).add(base / 8);
        let words = class_words(nfields);
        for i in 0..nfields {
            let w = i / 64;
            let mask = mask_word(p, 24, 40 + 8 * (words - 1), w);
            if mask & (1i64 << (i % 64)) != 0 {
                f(*fields.add(i));
            }
        }
    }
}

struct TrialSnapshot {
    ptrs: Vec<usize>,
    pos: HashMap<usize, usize>,
    live: Vec<bool>,
    dead: Vec<bool>,
}

/// Snapshot the live class registry and identify unreachable cycle members
/// via read-only trial deletion. Caller must hold `GC_LOCK` and guarantee
/// single-threaded execution (`!THREADS_STARTED`).
unsafe fn trial_delete_snapshot() -> Option<TrialSnapshot> {
    let mut ptrs: Vec<usize> = {
        let reg = registry().lock().unwrap_or_else(|e| e.into_inner());
        reg.iter().copied().collect()
    };
    if ptrs.is_empty() {
        return None;
    }
    ptrs.sort_unstable();
    let n = ptrs.len();
    let mut pos: HashMap<usize, usize> = HashMap::with_capacity(n);
    for (i, p) in ptrs.iter().enumerate() {
        pos.insert(*p, i);
    }

    let mut live = vec![false; n];
    let mut trial = vec![0i64; n];
    for i in 0..n {
        let p = ptrs[i] as *mut Header;
        // SAFETY: `p` is in `CLASS_REGISTRY` and single-threaded snapshot guarantees no concurrent free.
        let rc = unsafe { rc_atomic(p) }.load(Ordering::Acquire);
        if rc > 0 {
            live[i] = true;
            trial[i] = rc;
        }
    }
    for i in 0..n {
        if !live[i] {
            continue;
        }
        let p = ptrs[i] as *mut Header;
        // SAFETY: `p` has `rc > 0`, so its fields are live and initialized.
        unsafe {
            for_each_strong_field(p, |target| {
                if !target.is_null() {
                    if let Some(&j) = pos.get(&(target as usize)) {
                        if live[j] {
                            trial[j] -= 1;
                        }
                    }
                }
            });
        }
    }

    let mut dead = vec![false; n];
    let mut queue: Vec<usize> = Vec::new();
    for i in 0..n {
        if live[i] && trial[i] == 0 {
            dead[i] = true;
            queue.push(i);
        }
    }
    let mut q = 0;
    while q < queue.len() {
        let i = queue[q];
        q += 1;
        let p = ptrs[i] as *mut Header;
        // SAFETY: `p` has `rc > 0`, so its fields are live and initialized.
        unsafe {
            for_each_strong_field(p, |target| {
                if !target.is_null() {
                    if let Some(&j) = pos.get(&(target as usize)) {
                        if live[j] && !dead[j] {
                            trial[j] -= 1;
                            if trial[j] == 0 {
                                dead[j] = true;
                                queue.push(j);
                            }
                        }
                    }
                }
            });
        }
    }
    Some(TrialSnapshot {
        ptrs,
        pos,
        live,
        dead,
    })
}

/// Trial deletion over all live class instances (ADR 0066).
///
/// Returns the number of objects detached from cycles. Only runs when
/// `KODE_CYCLE_COLLECT` is set and no background thread has ever started.
///
/// Read-only exit-time leak diagnostic for `KODE_LEAK_CHECK=1`.
///
/// Only walks `CLASS_REGISTRY` when `!THREADS_STARTED` so it can never race
/// with detached threads at process exit. Prints up to 8 leaked cycle members
/// and a `weak` back-edge hint without mutating reference counts or freeing.
pub(crate) fn diagnose_leaks() {
    if !COUNT_LIVE.load(Ordering::Relaxed) || THREADS_STARTED.load(Ordering::Acquire) {
        return;
    }
    let _guard = GC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: `!THREADS_STARTED` and `GC_LOCK` guarantee exclusive access to live instances.
    let Some(snap) = (unsafe { trial_delete_snapshot() }) else {
        return;
    };
    let cyclic: Vec<usize> = (0..snap.ptrs.len()).filter(|&i| snap.dead[i]).collect();
    if cyclic.is_empty() {
        return;
    }
    eprintln!(
        "kode: hint: {} leaked class instance(s) form strong reference cycle(s); mark a back-edge field `weak` to break the cycle",
        cyclic.len()
    );
    for &i in cyclic.iter().take(8) {
        let p = snap.ptrs[i] as *mut Header;
        // SAFETY: `p` has `rc > 0` in the single-threaded exit snapshot.
        let (class_id, rc) = unsafe {
            (
                ((*p).kind >> 8) & 0xff,
                rc_atomic(p).load(Ordering::Relaxed),
            )
        };
        eprintln!(
            "  cycle member: class_id={class_id} rc={rc} addr=0x{:x}",
            snap.ptrs[i]
        );
    }
    if cyclic.len() > 8 {
        eprintln!("  ... and {} more cycle member(s)", cyclic.len() - 8);
    }
}

/// Trial deletion over all live class instances (ADR 0066).
///
/// Returns the number of objects detached from cycles. Only runs when
/// `KODE_CYCLE_COLLECT` is set and no background thread has ever started.
///
/// # Safety
/// Must only be called at a single-threaded safe point (`kode_rt_finish`).
pub unsafe fn collect_cycles() -> i64 {
    if !collect_enabled() || THREADS_STARTED.load(Ordering::Acquire) {
        return 0;
    }
    let _guard = GC_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // SAFETY: `!THREADS_STARTED` and `GC_LOCK` guarantee exclusive snapshot access.
    let Some(TrialSnapshot {
        ptrs,
        pos,
        live,
        dead,
    }) = (unsafe { trial_delete_snapshot() })
    else {
        return 0;
    };
    let n = ptrs.len();

    let dead_indices: Vec<usize> = (0..n).filter(|&i| dead[i]).collect();
    if dead_indices.is_empty() {
        // Drop stale registry entries for dead shells (strong count <= 0).
        if track_enabled() {
            let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
            for i in 0..n {
                if !live[i] {
                    reg.remove(&ptrs[i]);
                }
            }
        }
        return 0;
    }

    // Phase 1: block retain and weak-upgrade paths on every cycle member.
    // DROPPING (-2) is the same state normal destruction uses; a retain or a
    // weak read returns without touching the object.
    for &i in &dead_indices {
        // SAFETY: `ptrs[i]` is a live cycle member in the snapshot.
        unsafe { rc_atomic(ptrs[i] as *mut Header) }.store(DROPPING, Ordering::Release);
    }

    // Phase 2: release references that leave the dead set, and drop weak fields.
    // References between dead members are skipped; they all disappear together.
    for &i in &dead_indices {
        let p = ptrs[i] as *mut Header;
        // SAFETY: `p` is live (marked `DROPPING`) and owned exclusively by this pass.
        unsafe {
            for_each_strong_field(p, |target| {
                if target.is_null() {
                    return;
                }
                let internal = pos
                    .get(&(target as usize))
                    .map(|&j| dead[j])
                    .unwrap_or(false);
                if !internal {
                    kode_release(target);
                }
            });
            for_each_weak_field(p, |target| {
                if !target.is_null() {
                    kode_weak_drop(target);
                }
            });
        }
    }

    // Phase 3: mark the members dead and free each shell when no weak link
    // remains. A shell with weak links stays until the last weak link drops
    // (`weak_dec_and_free`), exactly like a destroyed object with weak refs.
    for &i in &dead_indices {
        // SAFETY: `ptrs[i]` is a cycle member being finalized.
        unsafe { rc_atomic(ptrs[i] as *mut Header) }.store(0, Ordering::Release);
    }
    for &i in &dead_indices {
        let p = ptrs[i] as *mut Header;
        if track_enabled() {
            registry()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&(p as usize));
        }
        // SAFETY: `p` has `rc == 0`; if `weak_rc == 0` it has no remaining weak links.
        unsafe {
            if weak_rc_atomic(p).load(Ordering::Acquire) == 0 {
                let nfields = (((*p).kind >> 16) & 0xFFFF) as usize;
                free_object(p, class_base(nfields) + 8 * nfields);
            }
        }
    }
    dead_indices.len() as i64
}

/// Release all referenced fields and free a class instance.
unsafe fn drop_obj(p: *mut Header) {
    // SAFETY: `p` is uniquely entering destruction (`rc` transitioned from `1` to `DROPPING`).
    unsafe {
        unregister_class(p);
        let nfields = (((*p).kind >> 16) & 0xFFFF) as usize;
        let weak_layout = ((*p).kind & WEAK) != 0;

        if weak_layout {
            // Hold one weak credit until every field is gone. A nested drop can
            // drop a weak link back to this object, or a weak field can point to
            // itself; neither may free the shell while `drop_obj` still uses it.
            weak_rc_atomic(p).fetch_add(1, Ordering::AcqRel);
            if nfields <= 64 {
                // Original, proven path. Kept byte-for-byte for classes with up to 64
                // slots so existing programs and tests do not regress.
                let mask = *((p as *const i64).add(2));
                let weakmask = *((p as *const i64).add(3));
                let fields = (p as *mut *mut Header).add(5);
                for i in 0..nfields {
                    if mask & (1i64 << i) != 0 {
                        kode_release(*fields.add(i));
                    }
                }
                for i in 0..nfields {
                    if weakmask & (1i64 << i) != 0 {
                        let target = *fields.add(i);
                        if !target.is_null() {
                            kode_weak_drop(target);
                        }
                    }
                }
                rc_atomic(p).store(0, Ordering::Release);
                weak_dec_and_free(p);
            } else {
                let words = class_words(nfields);
                let base = class_base(nfields);
                let fields = (p as *mut *mut Header).add(base / 8);
                for i in 0..nfields {
                    let w = i / 64;
                    let mask = mask_word(p, 16, 40, w);
                    if mask & (1i64 << (i % 64)) != 0 {
                        kode_release(*fields.add(i));
                    }
                }
                for i in 0..nfields {
                    let w = i / 64;
                    let mask = mask_word(p, 24, 40 + 8 * (words - 1), w);
                    if mask & (1i64 << (i % 64)) != 0 {
                        let target = *fields.add(i);
                        if !target.is_null() {
                            kode_weak_drop(target);
                        }
                    }
                }
                rc_atomic(p).store(0, Ordering::Release);
                weak_dec_and_free(p);
            }
        } else {
            let mask = *((p as *const i64).add(2));
            let fields = (p as *mut *mut Header).add(3);
            for i in 0..nfields.min(63) {
                if mask & (1 << i) != 0 {
                    kode_release(*fields.add(i));
                }
            }
            rc_atomic(p).store(0, Ordering::Release);
            free_object(p, 24 + 8 * nfields);
        }
    }
}

unsafe fn weak_rc_atomic(p: *mut Header) -> &'static AtomicI64 {
    // SAFETY: caller guarantees `p` is a weak-capable class object (`WEAK` set) with `weak_rc` at slot 4.
    unsafe { AtomicI64::from_ptr((p as *mut i64).add(4)) }
}

/// # Safety
/// `holder` must be null or a valid weak-capable `OBJ`, `offset` a byte-aligned weak slot offset,
/// and `value` null or a valid weak-capable `OBJ`.
#[no_mangle]
pub unsafe extern "C" fn kode_weak_set(holder: *mut Header, offset: i64, value: *mut Header) {
    if holder.is_null() {
        return;
    }

    // Acquire a temporary strong reference to the holder before reading or
    // writing its weak slot. A successful retain proves the holder is still
    // alive for this call; if the last strong reference has already begun
    // destruction, retain leaves the count unchanged and we do not touch the
    // holder.
    // SAFETY: `holder` is non-null and valid; `weak_rc` / `field` slots are in bounds.
    unsafe {
        kode_retain(holder);
        if rc_atomic(holder).load(Ordering::Acquire) <= 0 {
            return;
        }

        let field = (holder as *mut i64).add((offset / 8) as usize);
        let old = *field as *mut Header;
        if old == value {
            kode_release(holder);
            return;
        }
        if !old.is_null() {
            kode_weak_drop(old);
        }
        if value.is_null() {
            *field = 0;
            kode_release(holder);
            return;
        }

        // Acquire a temporary strong reference to the target before taking a weak
        // credit. This keeps the target alive until the weak credit exists, so a
        // concurrent last strong release cannot free it first.
        kode_retain(value);
        if rc_atomic(value).load(Ordering::Acquire) <= 0 {
            *field = 0;
            kode_release(holder);
            return;
        }
        weak_rc_atomic(value).fetch_add(1, Ordering::AcqRel);
        *field = value as i64;

        kode_release(value);
        kode_release(holder);
    }
}

/// # Safety
/// `holder` must be a live weak-capable `OBJ` and `offset` a byte-aligned weak slot offset.
#[no_mangle]
pub unsafe extern "C" fn kode_weak_get(holder: *mut Header, offset: i64) -> i64 {
    // SAFETY: caller guarantees `holder` is live and `offset` points to a weak slot.
    let target = unsafe { *((holder as *mut i64).add((offset / 8) as usize)) } as *mut Header;
    if target.is_null() {
        return 0;
    }
    // SAFETY: `target` was stored with a `weak_rc` credit, keeping its shell valid.
    let rc = unsafe { rc_atomic(target) };
    loop {
        let cur = rc.load(Ordering::Acquire);
        if cur <= 0 {
            return 0;
        }
        if cur == i64::MAX {
            fatal_refcount("upgrade overflow");
        }
        match rc.compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return target as i64,
            Err(_) => continue,
        }
    }
}

/// Drop one weak credit and free the shell only when no strong or weak credit
/// remains. The last strong release holds a guard credit during `drop_obj`, so
/// exactly one side observes the final zero and frees the shell.
unsafe fn weak_dec_and_free(target: *mut Header) {
    if target.is_null() {
        return;
    }
    // SAFETY: caller transfers one weak credit on a valid shell.
    let weak_rc = unsafe { weak_rc_atomic(target) };
    loop {
        let cur = weak_rc.load(Ordering::Acquire);
        if cur <= 0 {
            return;
        }
        match weak_rc.compare_exchange_weak(cur, cur - 1, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => {
                let now = cur - 1;
                // SAFETY: `target` shell stays alive until both `weak_rc` and `rc` reach 0.
                let strong = unsafe { rc_atomic(target) }.load(Ordering::Acquire);
                if now == 0 && strong == 0 {
                    unsafe {
                        let nfields = (((*target).kind >> 16) & 0xFFFF) as usize;
                        free_object(target, class_base(nfields) + 8 * nfields);
                    }
                }
                return;
            }
            Err(_) => continue,
        }
    }
}

/// # Safety
/// `target` must be null or a weak-capable object with a weak credit to drop.
#[no_mangle]
pub unsafe extern "C" fn kode_weak_drop(target: *mut Header) {
    // SAFETY: caller transfers one weak credit on `target`.
    unsafe { weak_dec_and_free(target) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Tests that count live objects take this lock,
    /// so their deltas are exact.
    static LOCK: Mutex<()> = Mutex::new(());

    fn counting() -> std::sync::MutexGuard<'static, ()> {
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());

        COUNT_LIVE.store(true, Ordering::Relaxed);
        LOCAL_COUNTING.with(|on| on.set(true));

        guard
    }

    /// Objects this thread allocated and has not freed yet.
    fn local_live() -> i64 {
        LOCAL_LIVE.with(|live| live.get())
    }

    fn rc_of(p: *mut Header) -> i64 {
        unsafe { AtomicI64::from_ptr(std::ptr::addr_of_mut!((*p).rc)).load(Ordering::SeqCst) }
    }

    #[test]
    fn static_objects_are_never_changed() {
        let mut h = Header { rc: -1, kind: STR };

        let p = &mut h as *mut Header;

        unsafe {
            kode_retain(p);
            kode_release(p);
        }

        assert_eq!(rc_of(p), -1);
    }

    #[test]
    fn concurrent_retain_release_stays_balanced() {
        let s = crate::text::string::from_bytes(b"shared");
        let addr = s as usize;

        let threads: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(move || {
                    for _ in 0..50_000 {
                        unsafe {
                            kode_retain(addr as *mut Header);
                            kode_release(addr as *mut Header);
                        }
                    }
                })
            })
            .collect();

        for t in threads {
            t.join().expect("worker");
        }

        assert_eq!(rc_of(s), 1);

        unsafe {
            kode_release(s);
        }
    }

    #[test]
    fn last_release_from_many_threads_frees_exactly_once() {
        let _g = counting();

        let before = local_live();

        let s = crate::text::string::from_bytes(b"many owners");

        unsafe {
            kode_retain(s);
            kode_retain(s);
            kode_retain(s);
        }

        assert_eq!(rc_of(s), 4);

        unsafe {
            kode_release(s);
            kode_release(s);
            kode_release(s);
            kode_release(s);
        }

        assert_eq!(local_live(), before, "the string was freed exactly once");
    }

    #[test]
    fn an_object_allocated_after_threads_start_stays_balanced() {
        // No flag is set anywhere: counts are atomic for every object, so an
        // object created while worker threads already exist can be shared.
        let (tx, rx) = std::sync::mpsc::channel::<usize>();
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));

        let workers: Vec<_> = (0..4)
            .map(|_| {
                let rx = std::sync::Arc::clone(&rx);
                std::thread::spawn(move || {
                    let addr: usize = rx.lock().expect("pointer").recv().expect("address");
                    for _ in 0..20_000 {
                        unsafe {
                            kode_retain(addr as *mut Header);
                            kode_release(addr as *mut Header);
                        }
                    }
                })
            })
            .collect();

        let s = crate::text::string::from_bytes(b"allocated during the race");

        for _ in 0..workers.len() {
            tx.send(s as usize).expect("send");
        }

        for t in workers {
            t.join().expect("worker");
        }

        assert_eq!(rc_of(s), 1);

        unsafe {
            kode_release(s);
        }
    }

    #[test]
    fn nested_objects_free_everything() {
        let _g = counting();

        let before = local_live();

        unsafe {
            let list = crate::collections::list::kode_list_new(1);

            for word in [&b"a"[..], b"bb", b"ccc"] {
                crate::collections::list::kode_list_push(
                    list,
                    crate::text::string::from_bytes(word) as i64,
                );
            }

            let obj = kode_obj_new(2, 0b11);

            *((obj as *mut *mut Header).add(5)) = crate::text::string::from_bytes(b"name");

            *((obj as *mut *mut Header).add(6)) = list;

            kode_release(obj);
        }

        assert_eq!(local_live(), before);
    }

    #[test]
    fn maps_containing_references_free_everything() {
        let _g = counting();

        let before = local_live();

        unsafe {
            let map = crate::collections::map::kode_map_new(1);

            for (k, v) in [("one", "1"), ("two", "2")] {
                let key = crate::text::string::from_bytes(k.as_bytes());
                let val = crate::text::string::from_bytes(v.as_bytes());

                crate::collections::map::kode_map_set(map, key, val as i64);

                kode_release(key);
            }

            // Replacing a value releases the old one.
            let key = crate::text::string::from_bytes(b"one");

            crate::collections::map::kode_map_set(
                map,
                key,
                crate::text::string::from_bytes(b"uno") as i64,
            );

            kode_release(key);
            kode_release(map);
        }

        assert_eq!(local_live(), before);
    }

    #[test]
    fn replacing_a_pending_error_releases_the_old_one() {
        let _g = counting();

        let before = local_live();

        crate::core::error::throw_msg("first");
        crate::core::error::throw_msg("second");

        let e = crate::core::error::take_err();

        assert!(!e.is_null());

        unsafe {
            kode_release(e);
        }

        assert_eq!(local_live(), before);
    }

    // The closure is required: an extern "C" fn item
    // does not implement FnOnce.
    #[allow(clippy::redundant_closure)]
    #[test]
    fn errors_are_isolated_between_threads() {
        crate::core::error::throw_msg("only on this thread");

        let other = std::thread::spawn(|| crate::core::error::kode_err_pending())
            .join()
            .expect("thread");

        assert_eq!(other, 0);

        unsafe {
            kode_release(crate::core::error::take_err());
        }
    }

    #[test]
    fn external_bytes_always_become_valid_utf8() {
        unsafe {
            let s = crate::text::string::from_external(&[b'o', b'k', 0xff, 0xfe, b'!']);

            assert!(std::str::from_utf8(crate::text::string::bytes(s)).is_ok());

            kode_release(s);
        }
    }

    #[test]
    fn sixty_three_referenced_fields_are_all_released() {
        let _g = counting();
        let before = local_live();

        unsafe {
            let obj = kode_obj_new(63, i64::MAX);
            for i in 0..63usize {
                let text = crate::text::string::from_bytes(format!("field{i}").as_bytes());
                *((obj as *mut *mut Header).add(5 + i)) = text;
            }
            kode_release(obj);
        }

        assert_eq!(local_live(), before);
    }

    #[test]
    fn a_zero_count_release_is_a_noop() {
        let _g = counting();
        let before = local_live();

        let s = crate::text::string::from_bytes(b"zero count");
        unsafe {
            rc_atomic(s).store(0, Ordering::Relaxed);
            kode_release(s);
            assert_eq!(local_live(), before + 1);
            rc_atomic(s).store(1, Ordering::Relaxed);
            kode_release(s);
        }

        assert_eq!(local_live(), before);
    }

    #[test]
    fn weak_self_link_drops_once() {
        let _g = counting();
        let before = local_live();
        unsafe {
            let obj = kode_obj_new_class(1, 0, 0, 0b1);
            kode_weak_set(obj, 40, obj);
            kode_release(obj);
        }
        assert_eq!(local_live(), before);
    }

    #[test]
    fn nested_weak_back_reference_drops_once() {
        let _g = counting();
        let before = local_live();
        unsafe {
            let parent = kode_obj_new_class(1, 0b1, 0, 0);
            let child = kode_obj_new_class(1, 0, 0, 0b1);
            *((parent as *mut *mut Header).add(5)) = child;
            kode_weak_set(child, 40, parent);
            kode_release(parent);
        }
        assert_eq!(local_live(), before);
    }

    #[test]
    fn two_weak_self_fields_drop_once() {
        let _g = counting();
        let before = local_live();
        unsafe {
            let obj = kode_obj_new_class(2, 0, 0, 0b11);
            kode_weak_set(obj, 40, obj);
            kode_weak_set(obj, 48, obj);
            kode_release(obj);
        }
        assert_eq!(local_live(), before);
    }

    #[test]
    fn weak_set_does_not_touch_holder_after_concurrent_release() {
        let _g = counting();
        let before = local_live();
        unsafe {
            let holder = kode_obj_new_class(1, 0, 0, 0b1);
            // Keep one strong reference in this thread for the whole call.
            kode_retain(holder);
            let holder_addr = holder as usize;
            let releaser = std::thread::spawn(move || {
                kode_release(holder_addr as *mut Header);
            });
            for _ in 0..1000 {
                kode_weak_set(holder, 40, holder);
            }
            releaser.join().expect("releaser");
            kode_release(holder);
        }
        assert_eq!(local_live(), before);
    }

    #[test]
    fn weak_set_does_not_take_weak_credit_after_target_release() {
        let _g = counting();
        let before = local_live();
        unsafe {
            let holder = kode_obj_new_class(1, 0, 0, 0b1);
            let target = kode_obj_new_class(1, 0, 0, 0);
            kode_retain(target);
            let target_addr = target as usize;
            let releaser = std::thread::spawn(move || {
                kode_release(target_addr as *mut Header);
            });
            for _ in 0..1000 {
                kode_weak_set(holder, 40, target);
            }
            releaser.join().expect("releaser");
            kode_weak_set(holder, 40, std::ptr::null_mut());
            kode_release(target);
            kode_release(holder);
        }
        assert_eq!(local_live(), before);
    }

    #[test]
    fn trial_delete_snapshot_detects_strong_cycle_without_mutating_rc() {
        let _g = counting();
        unsafe {
            let a = kode_obj_new_class(1, 0b1, 11, 0);
            let b = kode_obj_new_class(1, 0b1, 12, 0);
            // Build an isolated 2-node strong cycle a <-> b, then release stack refs.
            *((a as *mut *mut Header).add(5)) = b;
            kode_retain(b);
            *((b as *mut *mut Header).add(5)) = a;
            kode_retain(a);

            // Manually register in CLASS_REGISTRY for snapshot inspection without mutating TRACK_CLASSES.
            {
                let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
                reg.insert(a as usize);
                reg.insert(b as usize);
            }

            // Drop local stack references so only the cycle keeps a and b alive (rc == 1 each).
            kode_release(a);
            kode_release(b);
            assert_eq!(rc_atomic(a).load(Ordering::Acquire), 1);
            assert_eq!(rc_atomic(b).load(Ordering::Acquire), 1);

            let snap = {
                let _lock = GC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                trial_delete_snapshot().expect("snapshot")
            };
            let dead_addrs: Vec<usize> = (0..snap.ptrs.len())
                .filter(|&i| snap.dead[i])
                .map(|i| snap.ptrs[i])
                .collect();
            assert!(dead_addrs.contains(&(a as usize)));
            assert!(dead_addrs.contains(&(b as usize)));
            // Snapshot is read-only: refcounts are untouched.
            assert_eq!(rc_atomic(a).load(Ordering::Acquire), 1);
            assert_eq!(rc_atomic(b).load(Ordering::Acquire), 1);

            // Clean up the cycle and registry entries so leak check stays balanced.
            {
                let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
                reg.remove(&(a as usize));
                reg.remove(&(b as usize));
            }
            *((a as *mut *mut Header).add(5)) = std::ptr::null_mut();
            *((b as *mut *mut Header).add(5)) = std::ptr::null_mut();
            kode_release(a);
            kode_release(b);
        }
    }
}
