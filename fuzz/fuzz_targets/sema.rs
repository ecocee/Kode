#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(source) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(program) = kode_syntax::parse_source(source) else {
        return;
    };
    let _ = kode_sema::check(&program, &[]);
});
