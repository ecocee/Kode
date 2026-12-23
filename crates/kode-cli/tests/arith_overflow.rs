//! Runtime overflow cases for checked integer arithmetic (ADR 0009).

use std::process::Command;

fn kode() -> String {
    std::env::var("KODE_TEST_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_kode").to_string())
}

#[test]
fn add_overflow_aborts_at_runtime() {
    let dir = std::env::temp_dir().join(format!("kode-arith-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("add.kode");
    std::fs::write(&src, "print(9223372036854775807 + 1)\n").unwrap();
    let out = Command::new(kode()).arg("run").arg(&src).output().unwrap();
    assert!(!out.status.success(), "overflowing `+` must not succeed");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("integer overflow in `+`"), "got:\n{stderr}");
}

#[test]
fn div_min_by_neg_one_aborts_at_runtime() {
    let dir = std::env::temp_dir().join(format!("kode-arith-div-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("div.kode");
    std::fs::write(&src, "print(-9223372036854775808 / -1)\n").unwrap();
    let out = Command::new(kode()).arg("run").arg(&src).output().unwrap();
    assert!(!out.status.success(), "INT_MIN / -1 must not succeed");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("integer overflow in `/`"), "got:\n{stderr}");
}

#[test]
fn rem_min_by_neg_one_is_zero() {
    let dir = std::env::temp_dir().join(format!("kode-arith-rem-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("rem.kode");
    std::fs::write(&src, "print(-9223372036854775808 % -1)\n").unwrap();
    let out = Command::new(kode()).arg("run").arg(&src).output().unwrap();
    assert!(
        out.status.success(),
        "INT_MIN % -1 must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "0");
}

fn build_and_run(
    src: &std::path::Path,
    exe: &std::path::Path,
    extra: &[&str],
) -> std::process::Output {
    let build = Command::new(kode())
        .arg("build")
        .arg(src)
        .arg("-o")
        .arg(exe)
        .args(extra)
        .output()
        .expect("run kode build");
    assert!(
        build.status.success(),
        "kode build {:?} failed:\n{}",
        extra,
        String::from_utf8_lossy(&build.stderr)
    );
    Command::new(exe)
        .env("KODE_LEAK_CHECK", "1")
        .output()
        .expect("run built program")
}

#[test]
fn neg_min_aborts_for_both_optimization_levels() {
    let dir = std::env::temp_dir().join(format!("kode-arith-neg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("neg.kode");
    std::fs::write(&src, "min = -9223372036854775808\nprint(-min)\n").unwrap();
    for (tag, extra) in [("optimized", &[][..]), ("unoptimized", &["--opt=none"][..])] {
        let out = build_and_run(&src, &dir.join(format!("neg-{tag}")), extra);
        assert!(!out.status.success(), "{tag}: -INT_MIN must not succeed");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("integer overflow in unary `-`"),
            "{tag}: got:\n{stderr}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn if_convert_matches_opt_none_for_trapping_branches() {
    let dir = std::env::temp_dir().join(format!("kode-arith-if-convert-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("if_convert_checked.kode");
    std::fs::write(
        &src,
        r#"x = 0

y_add = 0
a_add = 9223372036854775807
if x == 1 {
    y_add = a_add + 1
} else {
    y_add = 7
}
print(y_add)

y_sub = 0
a_sub = -9223372036854775808
if x == 1 {
    y_sub = a_sub - 1
} else {
    y_sub = 7
}
print(y_sub)

y_mul = 0
a_mul = 9223372036854775807
if x == 1 {
    y_mul = a_mul * 2
} else {
    y_mul = 7
}
print(y_mul)

y_neg = 0
a_neg = -9223372036854775808
if x == 1 {
    y_neg = -a_neg
} else {
    y_neg = 7
}
print(y_neg)
"#,
    )
    .unwrap();

    let optimized = build_and_run(&src, &dir.join("optimized"), &[]);
    let unoptimized = build_and_run(&src, &dir.join("unoptimized"), &["--opt=none"]);
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(
        optimized.status.code(),
        Some(0),
        "optimized program failed:\n{}",
        String::from_utf8_lossy(&optimized.stderr)
    );
    assert_eq!(
        unoptimized.status.code(),
        Some(0),
        "--opt=none program failed:\n{}",
        String::from_utf8_lossy(&unoptimized.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&optimized.stdout), "7\n7\n7\n7\n");
    assert_eq!(optimized.stdout, unoptimized.stdout);
    assert_eq!(optimized.stderr, unoptimized.stderr);
}
