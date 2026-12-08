//! `kode fmt` must be idempotent: formatting a formatted file changes nothing.
//!
//! An editor that formats on save, `kode fmt .` in a pre-commit hook and CI's
//! `kode fmt --check` all assume that. A re-indenter that moves one space per run
//! turns every save into a diff, and the second run in this test is exactly what
//! such a hook does.

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn copy_kode_files(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("temp dir");
    let entries = std::fs::read_dir(from).expect("read dir");
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let target = to.join(&name);
        if path.is_dir() {
            copy_kode_files(&path, &target);
        } else if path.extension().is_some_and(|ext| ext == "kode") {
            std::fs::copy(&path, &target).expect("copy");
        }
    }
}

/// Every `.kode` file under `dir`, with its bytes.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let entries = std::fs::read_dir(dir).expect("read dir");
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(snapshot(&path));
        } else if path.extension().is_some_and(|ext| ext == "kode") {
            out.push((path.clone(), std::fs::read(&path).expect("read")));
        }
    }
    out.sort();
    out
}

fn fmt(dir: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kode"))
        .arg("fmt")
        .arg(dir)
        .output()
        .expect("run kode fmt")
}

#[test]
fn formatting_twice_changes_nothing() {
    let workspace = root();
    let dir = std::env::temp_dir().join(format!("kode-fmt-idempotent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_kode_files(&workspace.join("tests/run-pass"), &dir.join("run-pass"));
    copy_kode_files(&workspace.join("examples"), &dir.join("examples"));

    let first = fmt(&dir);
    assert!(
        first.status.success(),
        "kode fmt failed: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    let after_first = snapshot(&dir);

    let second = fmt(&dir);
    assert!(
        second.status.success(),
        "the second kode fmt failed: {}",
        String::from_utf8_lossy(&second.stderr)
    );
    let after_second = snapshot(&dir);
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        !after_first.is_empty(),
        "no .kode files were copied into the scratch directory"
    );
    assert_eq!(
        after_first, after_second,
        "kode fmt is not idempotent: the second run changed files"
    );
}

#[test]
fn a_formatted_tree_passes_the_check_that_ci_runs() {
    let workspace = root();
    let dir = std::env::temp_dir().join(format!("kode-fmt-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_kode_files(&workspace.join("tests/run-pass"), &dir);

    // The repository's own files are expected to be formatted; if this fails, the
    // tree needs `kode fmt tests/run-pass` and not a change to the test.
    let out = Command::new(env!("CARGO_BIN_EXE_kode"))
        .arg("fmt")
        .arg(&dir)
        .arg("--check")
        .output()
        .expect("run kode fmt --check");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "committed run-pass programs are not formatted: {}",
        String::from_utf8_lossy(&out.stdout)
    );
}
