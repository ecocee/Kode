//! A missing closing delimiter is reported at the delimiter that opened it.
//!
//! Before this, `print("Hello"` reported `expected `)` or `,`, found `}`` at
//! the `}` on the *next* line, and `print("a"` reported the end of the file at
//! line 2, column 1. Neither named the `(`, and neither offered a hint: a reader
//! had to scroll up and count delimiters by hand, and an editor put the squiggle
//! on a line that was correct.
//!
//! These tests assert the whole diagnostic through `--format=json` — code,
//! message, line, column and help — because a test that only checks "compilation
//! failed" would pass on the old output as well.

use std::path::PathBuf;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_kode");

fn temp_file(tag: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kode-delimiters-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let file = dir.join("main.kode");
    std::fs::write(&file, source).expect("write");
    file
}

fn json(file: &PathBuf) -> String {
    let out = Command::new(BIN)
        .args(["check", "--format=json"])
        .arg(file)
        .output()
        .expect("run kode");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let _ = std::fs::remove_file(file);
    if let Some(parent) = file.parent() {
        let _ = std::fs::remove_dir_all(parent);
    }
    stdout
}

/// One missing closer and the exact diagnostic it must produce.
struct Case {
    tag: &'static str,
    source: &'static str,
    /// 1-based line and column of the opening delimiter.
    line: u32,
    column: u32,
    message: &'static str,
    help: &'static str,
}

fn assert_case(case: &Case) {
    let file = temp_file(case.tag, case.source);
    let out = json(&file);
    let expected_location = format!("\"line\":{},\"column\":{}", case.line, case.column);
    assert!(
        out.contains("\"code\":\"E0103\""),
        "{}: no E0103 in {out}",
        case.tag
    );
    assert!(
        out.contains(&format!("\"message\":\"{}\"", case.message)),
        "{}: expected message {:?} in {out}",
        case.tag,
        case.message
    );
    assert!(
        out.contains(&expected_location),
        "{}: expected the diagnostic at {}:{}, got {out}",
        case.tag,
        case.line,
        case.column
    );
    assert!(
        out.contains(&format!("\"help\":\"{}\"", case.help)),
        "{}: expected help {:?} in {out}",
        case.tag,
        case.help
    );
}

#[test]
fn missing_call_paren_points_at_the_paren_not_the_next_line() {
    assert_case(&Case {
        tag: "call-before-brace",
        source: "fn main() {\n    print(\"Hello\"\n}\n",
        line: 2,
        column: 10,
        message: "this `(` is never closed",
        help: "add a matching `)`",
    });
}

#[test]
fn missing_list_bracket_points_at_the_bracket() {
    assert_case(&Case {
        tag: "list",
        source: "xs = [1, 2\n",
        line: 1,
        column: 6,
        message: "this `[` is never closed",
        help: "add a matching `]`",
    });
}

#[test]
fn missing_paren_at_end_of_file_points_at_the_paren() {
    assert_case(&Case {
        tag: "eof",
        source: "print(\"a\"\n",
        line: 1,
        column: 6,
        message: "this `(` is never closed",
        help: "add a matching `)`",
    });
}

#[test]
fn a_mismatched_closing_delimiter_names_the_open_delimiter() {
    assert_case(&Case {
        tag: "mismatch",
        source: "x = f(1]\n",
        line: 1,
        column: 6,
        message: "this `(` is never closed",
        help: "add a matching `)`",
    });
}

#[test]
fn a_missing_map_brace_points_at_the_brace() {
    assert_case(&Case {
        tag: "map",
        source: "m = {\"a\": 1\n",
        line: 1,
        column: 5,
        message: "this `{` is never closed",
        help: "add a matching `}`",
    });
}

#[test]
fn a_missing_parameter_paren_points_at_the_paren() {
    assert_case(&Case {
        tag: "params",
        source: "fn f(a: int\n",
        line: 1,
        column: 5,
        message: "this `(` is never closed",
        help: "add a matching `)`",
    });
}

#[test]
fn a_missing_closer_reports_one_error_not_a_block_error_too() {
    let file = temp_file("no-duplicate", "fn main() {\n    print(\"Hello\"\n}\n");
    let out = json(&file);
    assert_eq!(
        out.matches("\"code\"").count(),
        1,
        "one unclosed `(` produced more than one diagnostic: {out}"
    );
    assert!(
        !out.contains("E0106"),
        "the closed block was reported as never closed: {out}"
    );
}

#[test]
fn nested_missing_closers_report_the_innermost_open_delimiter_first() {
    let file = temp_file("nested", "fn f() {\n    if true {\n        g(1\n}\n");
    let out = json(&file);
    // The call's `(` is the mistake nobody can overlook; the `fn` block really is
    // unclosed afterwards, and that is E0106 at its `{`.
    assert!(
        out.contains("\"code\":\"E0103\"")
            && out.contains("\"message\":\"this `(` is never closed\""),
        "the innermost unclosed `(` was not named: {out}"
    );
    assert!(
        out.contains("\"line\":3,\"column\":10"),
        "the call's `(` is at 3:10: {out}"
    );
    assert!(
        out.contains("\"code\":\"E0106\"") && out.contains("\"line\":1,\"column\":8"),
        "the unclosed `fn` block should still be reported once: {out}"
    );
    assert!(
        !out.contains("\"line\":2"),
        "the inner block, which is closed, must not be reported: {out}"
    );
}

#[test]
fn a_correctly_nested_program_has_no_diagnostics() {
    let file = temp_file(
        "valid",
        "fn f(xs: [int]) -> int {\n    if len(xs) > 0 {\n        m = {\"a\": xs[0]}\n        return m[\"a\"]\n    }\n    return 0\n}\n\nprint(f([1, 2]))\n",
    );
    let out = Command::new(BIN)
        .args(["check", "--format=json"])
        .arg(&file)
        .output()
        .expect("run kode");
    let _ = std::fs::remove_dir_all(file.parent().expect("parent"));
    assert_eq!(
        out.status.code(),
        Some(0),
        "a correctly delimited program failed: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.trim().is_empty() || stdout.trim() == "[]",
        "a clean program must report no diagnostics, got {stdout:?}"
    );
}
