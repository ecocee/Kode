//! Runtime library linked into every compiled Kode program.
//! Compiled code calls these `extern "C"` functions.
//!
//! The files are grouped into subsystems (ADR 0054); the `extern "C"` names do
//! not change with the module path.
//!
//! * `core`: `object` (header, reference counting, allocation) and `error`
//! * `text`: `string`, `buffer`, `repr`, `base64`, `sha256`, and the `std_fns`
//!   builtin dispatch table
//! * `collections`: `list` and `map`
//! * `json`: dynamic JSON values and their parser
//! * `net`: `channel`, `task`, `http`, `http_wire`, `http_client`, `tls`, `router`
//! * `pg`: the PostgreSQL protocol, SCRAM, URL, wire format and pool
//! * `system`: `process`, `clock_time`, `math`, `io`
//!
//! `crates/kode-rt/README.md` lists the dependencies and the ABI surface.

// Some helpers are only called from the modules `net` turns on.
#![cfg_attr(not(feature = "net"), allow(dead_code))]
#![deny(unsafe_op_in_unsafe_fn)]

mod collections;
mod core;
mod json;
mod net;
#[cfg(feature = "net")]
mod pg;
mod system;
mod text;

/// ABI marker. The compiler checks that the runtime library it links contains this
/// symbol name. Rename it (and `RT_ABI` in `kode-cli/src/doctor.rs`) whenever the
/// runtime functions or object layouts change, so an old library is never used by mistake.
#[no_mangle]
pub extern "C" fn kode_rt_abi_0006() {}

/// The object layout this runtime actually has, published for the compiler.
///
/// `kode-llvm` inlines list offsets into the IR it emits, so the compiler has to
/// know the layout of the archive it is about to link. It reads this string out
/// of the archive bytes (`kode-target::scan_layout_tag`) and compares it with
/// `kode-target::LAYOUT_TAG`; the numbers in it are asserted against the real
/// struct in `list.rs` at compile time.
///
/// `#[no_mangle]` keeps the symbol, and the text it points at, in the object file
/// even though nothing in the runtime reads it.
#[no_mangle]
pub static KODE_RT_LAYOUT: [u8; kode_target::LAYOUT_TAG.len() + 1] =
    *b"kode-layout/abi=0006/layout=3/hdr=16/rc=0/kind=8/refmask=16/weakmask=24/weakrc=32/field=40/mask=bitset64/ext=16/list=list-v1/len=16/cap=24/data=32/map=map-v1/mapptr=16\0";

/// Clang for the MSVC target, the default on Windows, refers to this marker from
/// every object that uses floating point. Microsoft's C runtime defines it and GNU
/// ld makes it up; LLD does neither, so a C library built that way needs it here.
#[cfg(all(windows, target_env = "gnu"))]
#[no_mangle]
pub static _fltused: i32 = 0;

/// Called once when the program ends. With `KODE_LEAK_CHECK=1` it reports
/// objects that were never freed (used by the test suite).
#[no_mangle]
pub extern "C" fn kode_rt_finish() {
    kode_rt_abi_0006();
    system::io::flush();
    // ADR 0066: reclaim strong cycles when the collector is opted in. This is
    // a no-op unless `KODE_CYCLE_COLLECT` is set and no thread ever started.
    unsafe {
        core::object::collect_cycles();
    }
    if std::env::var_os("KODE_LEAK_CHECK").is_some() {
        let live = core::object::live_objects();
        if core::object::COUNT_LIVE.load(std::sync::atomic::Ordering::Relaxed) && live != 0 {
            core::object::diagnose_leaks();
            eprintln!("kode: memory leak: {live} object(s) were never freed");
            std::process::exit(3);
        }
    }
}

#[cfg(test)]
mod layout_tag_tests {
    /// The bytes published above are what the compiler finds in the archive; this
    /// keeps the literal honest if `kode-target` ever changes its record.
    #[test]
    fn the_published_tag_matches_the_compilers() {
        let published = &super::KODE_RT_LAYOUT[..super::KODE_RT_LAYOUT.len() - 1];
        assert_eq!(published, kode_target::LAYOUT_TAG.as_bytes());
        assert_eq!(super::KODE_RT_LAYOUT[super::KODE_RT_LAYOUT.len() - 1], 0);
    }
}
