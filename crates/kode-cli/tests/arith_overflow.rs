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
