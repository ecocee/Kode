//! Standard-library tests: every `.kode` file under `tests/std/` that imports a
//! `std/` module must build and run.
//!
//! A test beside an `.out` file must print exactly that text. A test without one
//! must exit 0. This mirrors `scripts/test-std.sh`, so `cargo test --workspace`
//! covers the Kode-source library without a second command.

use std::path::{Path, PathBuf};
use std::process::Command;

fn kode() -> String {
    std::env::var("KODE_TEST_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_kode").to_string())
}

fn tests_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/std")
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries =
        std::fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().map(|e| e == "kode").unwrap_or(false) {
            out.push(path);
        }
    }
}

#[test]
fn std_library() {
    let mut files = Vec::new();
    collect(&tests_dir(), &mut files);
    files.sort();
    assert!(!files.is_empty(), "no tests under tests/std/");

    let mut failures = Vec::new();
    for file in &files {
        let name = file
            .strip_prefix(tests_dir())
            .unwrap_or(file)
            .display()
            .to_string();
        let result = Command::new(kode())
            .arg("run")
            .arg(file)
            .env("KODE_LEAK_CHECK", "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout).to_string();
        let stderr = String::from_utf8_lossy(&result.stderr).to_string();
        if !result.status.success() {
            failures.push(format!("{name}: failed to run\n{stderr}"));
            continue;
        }
        let expected_path = file.with_extension("out");
        if expected_path.exists() {
            let expected = std::fs::read_to_string(&expected_path)
                .unwrap()
                .replace("\r\n", "\n");
            if stdout != expected {
                failures.push(format!(
                    "{name}: wrong output\n--- expected\n{expected:?}\n--- got\n{stdout:?}"
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} standard-library tests failed:\n\n{}",
        failures.len(),
        files.len(),
        failures.join("\n\n")
    );
}
