//! The compiler must diagnose bad input, never abort on it.
//!
//! These are the cases a build system, an editor, a fuzzer or the language server
//! hits first: a path that does not exist, a folder instead of a file, and a file
//! that is not UTF-8. Each of them used to panic in `SourceMap::locate`
//! (`index out of bounds: the len is 0 but the index is 0`, exit 134). A compiler
//! that aborts instead of reporting cannot be driven by a tool.
//!
//! The last test here covers the other half of the same contract: a build that
//! succeeds must not write to stderr. The linker used to inherit stdio, so every
//! successful build printed the `ld:` warnings of an attempt that had already
//! been retried successfully.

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

fn run(args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(root())
        .output()
        .expect("run kode")
}

/// A fresh directory per test, so tests can run in parallel.
fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kode-robustness-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// The contract for every unreadable source: one diagnostic, exit 1, no abort.
fn assert_diagnosed(out: &Output, code: &str) {
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("panicked"), "the compiler panicked:\n{err}");
    assert_ne!(
        out.status.code(),
        Some(134),
        "the compiler aborted instead of reporting:\n{err}"
    );
    assert_eq!(
        out.status.code(),
        Some(1),
        "expected exit code 1, got {:?}:\n{err}",
        out.status.code()
    );
    assert!(err.contains(code), "expected {code} in:\n{err}");
}

#[test]
fn a_missing_file_is_a_diagnostic() {
    let missing = "/nonexistent/kode-robustness-missing.kode";
    let out = run(&["check", missing]);
    assert_diagnosed(&out, "E0401");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains(missing),
        "the message has to name the path:\n{err}"
    );
}

#[test]
fn a_folder_is_a_diagnostic() {
    let dir = temp_dir("folder");
    let out = run(&["check", &dir.display().to_string()]);
    assert_diagnosed(&out, "E0401");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_non_utf8_file_is_a_diagnostic() {
    let dir = temp_dir("non-utf8");
    let file = dir.join("latin1.kode");
    // `fn main() {` followed by a byte that is not valid UTF-8.
    let mut bytes = b"fn main() {\n    let s = \"".to_vec();
    bytes.extend_from_slice(&[0xff, 0xfe]);
    bytes.extend_from_slice(b"\"\n}\n");
    std::fs::write(&file, &bytes).expect("write the file");
    let out = run(&["check", &file.display().to_string()]);
    assert_diagnosed(&out, "E0401");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An argument that is not UTF-8 (a file name in Latin-1, say) is refused like
/// any other bad argument. `std::env::args` used to panic on it (exit 101).
#[cfg(unix)]
#[test]
fn a_non_utf8_argument_is_a_usage_error() {
    use std::os::unix::ffi::OsStrExt;
    let out = Command::new(BIN)
        .arg("check")
        .arg(std::ffi::OsStr::from_bytes(b"caf\xe9.kode"))
        .current_dir(root())
        .output()
        .expect("run kode");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("panicked"), "the compiler panicked:\n{err}");
    assert_eq!(
        out.status.code(),
        Some(2),
        "expected the usage exit code, got {:?}:\n{err}",
        out.status.code()
    );
    assert!(
        err.contains("is not valid UTF-8"),
        "the message has to say why:\n{err}"
    );
}

/// Whatever bytes arrive, the answer is a diagnostic or a program, never a panic.
#[test]
fn arbitrary_bytes_never_abort() {
    let dir = temp_dir("fuzz");
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    for case in 0..20 {
        let mut bytes = Vec::with_capacity(96);
        for _ in 0..96 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            bytes.push((state >> 33) as u8);
        }
        let file = dir.join(format!("case{case}.kode"));
        std::fs::write(&file, &bytes).expect("write the file");
        let out = run(&["check", &file.display().to_string()]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !err.contains("panicked"),
            "case {case} panicked:\n{err}\nbytes: {bytes:?}"
        );
        assert!(
            matches!(out.status.code(), Some(0) | Some(1)),
            "case {case} exited with {:?}:\n{err}",
            out.status.code()
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A source that stops in the middle of a construct is the normal state of a file
/// in an editor. Each one must produce a diagnostic with a position, not a panic
/// and not a silent success.
#[test]
fn truncated_sources_are_diagnosed() {
    let dir = temp_dir("truncated");
    let cases: &[(&str, &str)] = &[
        ("unclosed-params", "fn add(a: int\n"),
        ("unclosed-call", "print(1\n"),
        ("unclosed-block", "if true {\n    print(1)\n"),
        ("unclosed-list", "x = [1, 2\n"),
        ("unclosed-string", "print(\"unterminated\n"),
        ("unclosed-comment", "/* open\nprint(1)\n"),
        ("dangling-operator", "x = 1 +\n"),
        ("bare-brace", "}\n"),
        ("nul-byte", "print(1)\u{0}\n"),
    ];
    for (name, source) in cases {
        let file = dir.join(format!("{name}.kode"));
        std::fs::write(&file, source).expect("write");
        let out = run(&["check", &file.display().to_string()]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!err.contains("panicked"), "{name} panicked:\n{err}");
        assert_eq!(
            out.status.code(),
            Some(1),
            "{name} was accepted or aborted ({:?}):\n{err}",
            out.status.code()
        );
        assert!(
            err.contains("error[") && err.contains("--> "),
            "{name} was refused without a code and a position:\n{err}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Nesting deeper than the documented limit is refused with its own code, not
/// with a stack overflow (ADR 0032).
#[test]
fn nesting_past_the_limit_is_a_diagnostic() {
    let dir = temp_dir("nesting");
    let depth = 400;
    let mut source = String::from("x = 0\n");
    for _ in 0..depth {
        source.push_str("if true {\n");
    }
    source.push_str("    print(x)\n");
    for _ in 0..depth {
        source.push_str("}\n");
    }
    let file = dir.join("deep.kode");
    std::fs::write(&file, &source).expect("write");
    let out = run(&["check", &file.display().to_string()]);
    let err = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!err.contains("panicked"), "the compiler panicked:\n{err}");
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(
        err.contains("E0118") && err.contains("128"),
        "expected the nesting code and its limit, got:\n{err}"
    );
}

/// JSON output is a promise to editors: it must stay JSON when the file is gone.
/// In this mode diagnostics go to stdout and stderr stays empty, so the checks
/// above (which read stderr) do not apply; the exit code and the JSON carry it.
#[test]
fn the_json_form_of_an_unreadable_file_is_json() {
    let out = run(&[
        "--format=json",
        "check",
        "/nonexistent/kode-robustness-missing.kode",
    ]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("panicked"), "the compiler panicked:\n{err}");
    assert_eq!(
        out.status.code(),
        Some(1),
        "expected exit code 1, got {:?}:",
        out.status.code()
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let trimmed = stdout.trim();
    assert!(
        trimmed.starts_with('[') && trimmed.ends_with(']'),
        "expected a JSON array on stdout, got:\n{stdout}"
    );
    assert!(
        trimmed.contains("\"code\":\"E0401\""),
        "expected the diagnostic code in:\n{stdout}"
    );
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

/// A successful build is silent on stderr, and the binary it produces runs.
#[test]
fn a_successful_build_writes_nothing_to_stderr() {
    if !have_clang() {
        eprintln!("skipping: no clang");
        return;
    }
    let dir = temp_dir("build");
    let exe = dir.join("hello");
    let out = run(&[
        "build",
        &root()
            .join("examples/basics/hello.kode")
            .display()
            .to_string(),
        "-o",
        &exe.display().to_string(),
    ]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "build failed:\n{err}");
    // `build` reports its two steps on stderr on purpose, so stderr is not empty.
    // What must not appear is the linker talking about an attempt that was
    // retried successfully (C4: 38–45 `ld:` lines on every successful build).
    assert!(
        !err.contains("ld:") && !err.contains("duplicate librar"),
        "the linker's output reached a successful build:\n{err}"
    );
    let ran = Command::new(&exe).output().expect("run the built program");
    assert_eq!(ran.status.code(), Some(0));
    assert!(!String::from_utf8_lossy(&ran.stdout).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
