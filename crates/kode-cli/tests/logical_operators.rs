//! Kode spells the logical operators as words: `and`, `or`, `not`.
//!
//! `&&`, `||` and `!` are not aliases, because each one already means something
//! else here: `|| 0` is a closure with no parameters, `&` and `|` are bitwise
//! operators on ints, and `!` after a value unwraps an optional. The tests below
//! check that the words work, that `||` still parses as a closure, and that a
//! programmer who reaches for the symbols gets a hint instead of a puzzle.

use std::process::Command;

fn kode(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kode"))
        .args(args)
        .output()
        .expect("run kode")
}

fn run(tag: &str, source: &str) -> (String, String) {
    let path = std::env::temp_dir().join(format!("kode-logic-{}-{tag}.kode", std::process::id()));
    std::fs::write(&path, source).unwrap();
    let out = kode(&["run", path.to_str().unwrap()]);
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn and_or_not_combine_conditions() {
    let (out, err) = run(
        "combine",
        "print(true and false, true or false, not true)\n\
         print(not (true and true) or false)\n",
    );
    assert_eq!(err, "");
    assert_eq!(out, "false true false\nfalse\n");
}

#[test]
fn and_binds_tighter_than_or() {
    let (out, err) = run(
        "precedence",
        "print(true or false and false)\nprint((true or false) and false)\n",
    );
    assert_eq!(err, "");
    assert_eq!(out, "true\nfalse\n");
}

#[test]
fn or_stops_before_the_right_side_when_the_left_is_true() {
    let (out, err) = run(
        "shortcircuit",
        "fn left() -> bool {\n\
         \x20   print(\"left\")\n\
         \x20   return true\n\
         }\n\
         fn right() -> bool {\n\
         \x20   print(\"right\")\n\
         \x20   return true\n\
         }\n\
         print(left() or right())\n\
         print(left() and right())\n",
    );
    assert_eq!(err, "");
    assert_eq!(out, "left\ntrue\nleft\nright\ntrue\n");
}

#[test]
fn a_closure_with_no_parameters_still_starts_with_two_pipes() {
    let (out, err) = run(
        "closures",
        "zero = || 0\n\
         twice = |x: int| x * 2\n\
         print(zero(), twice(21))\n\
         print([1, 2, 3].map(|x: int| x + 1))\n",
    );
    assert_eq!(err, "");
    assert_eq!(out, "0 42\n[2, 3, 4]\n");
}

fn check(tag: &str, source: &str) -> String {
    let path =
        std::env::temp_dir().join(format!("kode-logic-bad-{}-{tag}.kode", std::process::id()));
    std::fs::write(&path, source).unwrap();
    let out = kode(&["check", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "this must not compile");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn double_ampersand_points_at_and() {
    let err = check("and", "print(true && false)\n");
    assert!(err.contains("E0102"), "{err}");
    assert!(err.contains("write `and`"), "{err}");
}

#[test]
fn double_pipe_points_at_or_and_explains_the_closure() {
    let err = check("or", "print(true || false)\n");
    assert!(err.contains("E0110"), "{err}");
    assert!(err.contains("write `or`"), "{err}");
    assert!(err.contains("starts a closure"), "{err}");
}

#[test]
fn a_leading_bang_points_at_not() {
    let err = check("not", "print(!true)\n");
    assert!(err.contains("E0102"), "{err}");
    assert!(err.contains("write `not`"), "{err}");
    assert!(err.contains("unwraps an optional"), "{err}");
}
