//! `extern fn` against a real C library built in the test's temp folder.

use std::path::PathBuf;
use std::process::Command;

fn kode() -> String {
    std::env::var("KODE_TEST_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_kode").to_string())
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kode-ffi-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cc() -> Option<String> {
    for name in ["cc", "clang", "gcc"] {
        if Command::new(name).arg("--version").output().is_ok() {
            return Some(name.to_string());
        }
    }
    None
}

fn ar() -> Option<String> {
    for name in ["ar", "llvm-ar"] {
        if Command::new(name).arg("--version").output().is_ok() {
            return Some(name.to_string());
        }
    }
    None
}

#[test]
fn calls_a_c_fixture_library() {
    let (Some(cc), Some(ar)) = (cc(), ar()) else {
        eprintln!("skipping: no C compiler or ar on PATH");
        return;
    };
    let dir = temp_dir("fixture");
    let c = dir.join("fixture.c");
    std::fs::write(
        &c,
        "long long fixture_add(long long a, long long b) { return a + b; }\n\
         double fixture_scale(double x, double y) { return x * y; }\n\
         int fixture_not(int b) { return !b; }\n",
    )
    .unwrap();
    let obj = dir.join("fixture.o");
    let lib = dir.join("libfixture.a");
    let status = Command::new(&cc)
        .args(["-c"])
        .arg(&c)
        .arg("-o")
        .arg(&obj)
        .status()
        .unwrap();
    assert!(status.success(), "cc failed to build the fixture");
    let status = Command::new(&ar)
        .arg("rcs")
        .arg(&lib)
        .arg(&obj)
        .status()
        .unwrap();
    assert!(status.success(), "ar failed to archive the fixture");

    let src = dir.join("main.kode");
    std::fs::write(
        &src,
        "extern fn fixture_add(a: int, b: int) -> int\n\n\
         extern fn fixture_scale(x: float, y: float) -> float\n\n\
         extern fn fixture_not(b: bool) -> bool\n\n\
         print(fixture_add(2, 3))\n\
         print(fixture_scale(1.5, 2.0))\n\
         print(fixture_not(false))\n",
    )
    .unwrap();
    let out = Command::new(kode())
        .arg("run")
        .arg(&src)
        .arg("--link-search")
        .arg(&dir)
        .arg("--link-lib")
        .arg("fixture")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "kode run failed:\n{stderr}");
    assert_eq!(stdout, "5\n3.0\ntrue\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unlinked_extern_symbol_is_a_link_error() {
    let dir = temp_dir("missing");
    let src = dir.join("main.kode");
    std::fs::write(
        &src,
        "extern fn definitely_not_a_real_symbol(x: int) -> int\n\nprint(definitely_not_a_real_symbol(1))\n",
    )
    .unwrap();
    let out = Command::new(kode()).arg("run").arg(&src).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "the link must fail");
    assert!(
        stderr.contains("definitely_not_a_real_symbol"),
        "the missing symbol should be named:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
