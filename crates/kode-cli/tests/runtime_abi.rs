//! The runtime archive's layout record is a hard gate, not a printed number.
//!
//! A build must refuse an archive that declares a different object layout, and
//! one that has no record at all, before the linker can produce a binary that
//! crashes at run time. These tests drive the real `kode build` path through
//! `KODE_RT_LIB`, so a regression in the check is visible without a corrupt
//! runtime build.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_kode");

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kode-runtime-abi-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn have_clang() -> bool {
    Command::new(
        std::env::var("KODE_CLANG")
            .or_else(|_| std::env::var("CLANG"))
            .unwrap_or_else(|_| "clang".into()),
    )
    .arg("--version")
    .output()
    .map(|o| o.status.success())
    .unwrap_or(false)
}

fn build_with_runtime(tag: &str, archive: &[u8]) -> Output {
    let dir = temp_dir(tag);
    let runtime = dir.join("libkode_rt.a");
    std::fs::write(&runtime, archive).expect("write the fake runtime");
    let exe = dir.join("program");
    let out = Command::new(BIN)
        .current_dir(root())
        .env("KODE_RT_LIB", &runtime)
        .args([
            "build",
            &root()
                .join("examples/basics/hello.kode")
                .display()
                .to_string(),
            "-o",
            &exe.display().to_string(),
        ])
        .output()
        .expect("run kode build");
    let _ = std::fs::remove_dir_all(&dir);
    out
}

#[test]
fn an_old_layout_record_is_refused_before_the_link() {
    if !have_clang() {
        eprintln!("skipping: no clang");
        return;
    }
    // The tag before class fields moved to offset 40. It names the same ABI, so
    // an ABI-only check would accept it; the full layout tag must not.
    let old = b"!<arch>\n\0kode-layout/abi=0006/list=list-v1/len=16/cap=24/data=32/hdr=16\0";
    let out = build_with_runtime("old", old);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(1),
        "build accepted the old archive:\n{err}"
    );
    assert!(
        err.contains("declares layout") && err.contains("rebuild the runtime"),
        "expected a layout refusal, got:\n{err}"
    );
}

#[test]
fn an_archive_without_a_layout_record_is_refused() {
    if !have_clang() {
        eprintln!("skipping: no clang");
        return;
    }
    let out = build_with_runtime("untagged", b"!<arch>\nnot a kode runtime\0");
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(1),
        "build accepted an untagged archive:\n{err}"
    );
    assert!(
        err.contains("no layout record"),
        "expected a missing-record refusal, got:\n{err}"
    );
}
