#![no_main]

use kode_mir::Mode;
use libfuzzer_sys::fuzz_target;

struct Source<'a>(&'a str);

impl kode_mir::LineMap for Source<'_> {
    fn line_of(&self, offset: usize) -> i64 {
        let mut end = offset.min(self.0.len());
        while end > 0 && !self.0.is_char_boundary(end) {
            end -= 1;
        }
        self.0[..end].matches('\n').count() as i64 + 1
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(source) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(program) = kode_syntax::parse_source(source) else {
        return;
    };
    let Ok(checked) = kode_sema::check(&program, &[]) else {
        return;
    };
    let src = Source(source);
    let mir = kode_mir::lower(&program, &checked, &src, Mode::Run);
    if let Err(error) = kode_mir::verify::verify(&mir) {
        panic!("MIR verifier rejected fuzz input: {error}");
    }
});
