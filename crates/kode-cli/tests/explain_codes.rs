//! Every code the documentation lists must resolve through `kode explain`.
//!
//! `docs/reference/errors/index.md` and the compiler's code table are meant to be the same
//! set: a user who copies a code out of an error message, or out of the index,
//! gets the same explanation. This test reads the index and asks the binary for
//! each code, so a code that exists in one place and not the other fails here
//! instead of at a user's terminal.

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

/// The codes in the index's `| E0001 | ... |` table rows, in order.
fn documented_codes() -> Vec<String> {
    let index =
        std::fs::read_to_string(root().join("docs/reference/errors/index.md")).expect("read index");
    let mut codes = Vec::new();
    for line in index.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("| ") else {
            continue;
        };
        let code = rest.split('|').next().unwrap_or("").trim();
        if code.len() == 5 && code.starts_with('E') && code[1..].chars().all(|c| c.is_ascii_digit())
        {
            codes.push(code.to_string());
        }
    }
    codes
}

#[test]
fn every_documented_code_explains_itself() {
    let codes = documented_codes();
    assert!(
        codes.len() >= 90,
        "the index parser found only {} codes; the table probably changed shape",
        codes.len()
    );

    let mut failures = Vec::new();
    for code in &codes {
        let out = Command::new(env!("CARGO_BIN_EXE_kode"))
            .arg("explain")
            .arg(code)
            .output()
            .expect("run kode explain");
        let stdout = String::from_utf8_lossy(&out.stdout);
        if !out.status.success() || stdout.trim().is_empty() || !stdout.contains(code.as_str()) {
            failures.push(format!(
                "{code}: exit {:?}, output {:?}",
                out.status.code(),
                stdout.trim()
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} code(s) in docs/reference/errors/index.md do not resolve:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn an_unknown_code_is_refused_rather_than_invented() {
    let out = Command::new(env!("CARGO_BIN_EXE_kode"))
        .arg("explain")
        .arg("E9999")
        .output()
        .expect("run kode explain");
    assert!(
        !out.status.success(),
        "E9999 explained itself: {}",
        String::from_utf8_lossy(&out.stdout)
    );
}
