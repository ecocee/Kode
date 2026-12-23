//! A Windows program links only the runtime it uses (ADR 0068).
//!
//! Hello world was 2.07 MB with `--release` because the network half came along
//! with it. A link that falls back to the whole runtime still works, so only its
//! size and the linker map show that something broke.

#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// The budget for hello world from a release build of the compiler. A debug build
/// embeds an unoptimized runtime, which gets a looser one.
const HELLO_BUDGET: u64 = if cfg!(debug_assertions) {
    1_500_000
} else {
    400_000
};

/// Every symbol of the TLS library starts with this. Only the network half has it.
const TLS: &str = "ring_core_";

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

/// Builds `source` in a folder of its own. Returns the size of the program, its
/// output when `run` is set, and the linker map.
fn build(tag: &str, source: &Path, flags: &[&str], run: bool) -> (u64, String, String) {
    let dir = std::env::temp_dir().join(format!("kode-size-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (exe, map) = (dir.join("program.exe"), dir.join("program.map"));
    let out = Command::new(env!("CARGO_BIN_EXE_kode"))
        .arg("build")
        .args(flags)
        .arg(source)
        .arg("-o")
        .arg(&exe)
        .env("KODE_LINK_MAP", &map)
        .output()
        .expect("run kode build");
    assert!(
        out.status.success(),
        "{tag}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let size = std::fs::metadata(&exe).unwrap().len();
    let map = String::from_utf8_lossy(&std::fs::read(&map).unwrap()).into_owned();
    let printed = if run {
        let out = Command::new(&exe).output().expect("run the program");
        assert!(out.status.success(), "{tag}: {:?}", out.status);
        String::from_utf8_lossy(&out.stdout).into_owned()
    } else {
        String::new()
    };
    std::fs::remove_dir_all(&dir).unwrap();
    (size, printed, map)
}

#[test]
fn hello_world_stays_small() {
    let hello = example("basics/hello.kode");
    let (size, printed, map) = build("release", &hello, &["--release"], true);
    assert_eq!(printed.trim_end(), "hello world");
    assert!(
        size <= HELLO_BUDGET,
        "hello world is {size} bytes, over the budget of {HELLO_BUDGET}"
    );
    assert!(map.contains("kode_print_str"), "the map has no symbols");
    assert!(
        !map.contains(TLS),
        "hello world linked the network half of the runtime"
    );
}

/// The other direction: a program that needs the network half still gets it.
#[test]
fn a_web_program_links_the_network_half() {
    let (_, _, map) = build("web", &example("web/api.kode"), &["--release"], false);
    assert!(map.contains(TLS), "no network half");
}
