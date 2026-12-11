//! Runtime library linked into every compiled Kode program.
//! Compiled code calls these `extern "C"` functions.
//!
//! * `object`: the shared header and reference counting for every heap value
//! * `string`, `list`, `map`, `buffer`: the built-in heap types
//! * `error`: `throw`, `catch` and runtime errors
//! * `task`: `spawn` / `await`; `http`: the web server; `http_client`: the HTTP client
//! * `http_wire`: request parsing, limits, timeouts and response writing shared by both servers
//! * `json`: dynamic JSON values and their parser; `std_fns`: strings, files, sorting, ...
//! * `process`: `exec`, so a Kode program can run a compiler or a linker
//! * `router`: the `Router` / `Request` / `Response` web API layer
//! * `tls`: client TLS (rustls), shared by the PostgreSQL and HTTP clients
//! * `io`: printing to stdout and stderr; `repr`: the text of a list or map

mod base64;
mod buffer;
mod channel;
mod clock_time;
mod error;
mod http;
mod http_client;
mod http_wire;
mod io;
mod json;
mod json_parse;
mod list;
mod map;
mod math;
mod object;
mod pg;
mod pg_message;
mod pg_scram;
mod pg_url;
mod pg_wire;
mod process;
mod repr;
mod router;
mod sha256;
mod std_fns;
mod string;
mod task;
mod tls;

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

/// Called once when the program ends. With `KODE_LEAK_CHECK=1` it reports
/// objects that were never freed (used by the test suite).
#[no_mangle]
pub extern "C" fn kode_rt_finish() {
    kode_rt_abi_0006();
    io::flush();
    if std::env::var_os("KODE_LEAK_CHECK").is_some() {
        let live = object::live_objects();
        if object::COUNT_LIVE.load(std::sync::atomic::Ordering::Relaxed) && live != 0 {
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
