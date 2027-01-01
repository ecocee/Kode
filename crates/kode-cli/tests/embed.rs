//! The compiler carries the runtime inside it, so two release facts have to be
//! true at all times and neither is visible in a normal test:
//!
//! - the two halves are different archives. When the split once failed, the whole
//!   archive was copied into both, the linker merged the duplicates, and the
//!   compiler grew by a copy while `kode doctor` reported twice the real size;
//! - `kode doctor` reports the bytes actually embedded, not a cached or guessed
//!   number, and the compiler stays inside its size budget.
//!
//! Both are checked against `OUT_DIR`, which is the build script's own output.

use std::path::PathBuf;
use std::process::Command;

fn out_dir() -> PathBuf {
    PathBuf::from(env!("OUT_DIR"))
}

fn blob(name: &str) -> Vec<u8> {
    std::fs::read(out_dir().join(name)).unwrap_or_else(|e| panic!("cannot read {name}: {e}"))
}

fn budget(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

#[test]
fn the_two_embedded_halves_are_different_archives() {
    let core = blob("libkode_rt_core.a");
    let net = blob("libkode_rt_net.a");

    assert!(
        !core.is_empty(),
        "the core archive is empty, so the compiler carries no runtime"
    );
    assert_ne!(
        core,
        net,
        "core and net embed the same bytes ({} each): the split did not happen and \
         the runtime is stored twice",
        core.len()
    );
}

#[test]
fn doctor_reports_the_bytes_the_build_embedded() {
    let output = Command::new(env!("CARGO_BIN_EXE_kode"))
        .arg("doctor")
        .output()
        .expect("cannot run `kode doctor`");
    let text = String::from_utf8_lossy(&output.stdout);

    let line = text
        .lines()
        .find(|line| line.contains("core+net"))
        .unwrap_or_else(|| panic!("`kode doctor` printed no runtime line:\n{text}"));

    let reported: u64 = line
        .split_once("core+net")
        .and_then(|(_, rest)| {
            rest.split(|c: char| !c.is_ascii_digit())
                .find(|s| !s.is_empty())
        })
        .and_then(|digits| digits.parse().ok())
        .unwrap_or_else(|| panic!("cannot read the embedded size from `{line}`"));

    let embedded = (blob("libkode_rt_core.a").len() + blob("libkode_rt_net.a").len()) as u64;

    assert_eq!(
        reported,
        embedded / 1024,
        "`kode doctor` reports {reported} KB but OUT_DIR holds {embedded} bytes"
    );
}

#[test]
fn the_compiler_stays_inside_its_size_budget() {
    let path = env!("CARGO_BIN_EXE_kode");
    let size = std::fs::metadata(path)
        .unwrap_or_else(|e| panic!("cannot stat {path}: {e}"))
        .len();

    // A debug build embeds a debug runtime and is not the shipped artifact, so it
    // has its own, much larger budget rather than no check at all. Release is the
    // v0.4 target: 15 MB with the runtime inside.
    let default = if cfg!(debug_assertions) {
        125_000_000
    } else {
        15_000_000
    };
    let max = budget("KODE_MAX_COMPILER_BYTES", default);

    assert!(
        size <= max,
        "{path} is {size} bytes, over its {max}-byte budget \
         (raise KODE_MAX_COMPILER_BYTES deliberately, or find what grew)"
    );
}

#[test]
fn the_nano_runtime_matches_abi_and_layout() {
    let nano = blob("libkode_rt_nano.a");
    assert!(
        !nano.is_empty(),
        "the C11 nano runtime archive must not be empty"
    );
    kode_target::check_layout(&nano).expect("libkode_rt_nano.a must carry matching KODE_RT_LAYOUT");
    let abi = format!("kode_rt_abi_{}", kode_target::RUNTIME_ABI);
    assert!(
        nano.windows(abi.len()).any(|w| w == abi.as_bytes()),
        "libkode_rt_nano.a must export {abi}"
    );
}
