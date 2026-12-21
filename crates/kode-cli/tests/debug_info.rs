//! Opt-in DWARF line tables and runtime backtraces (ADR 0063).

use std::path::PathBuf;
use std::process::Command;

fn kode() -> String {
    std::env::var("KODE_TEST_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_kode").to_string())
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kode-dbg-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn boom_source() -> &'static str {
    "fn boom(a: int, b: int) -> int {\n    y = a / b\n    return y\n}\n\nprint(boom(3, 0))\n"
}

fn failed(out: &std::process::Output) -> String {
    format!(
        "status: {}\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn default_build_keeps_runtime_errors_short() {
    let dir = temp_dir("default");
    let src = dir.join("boom.kode");
    std::fs::write(&src, boom_source()).unwrap();
    let exe = dir.join("program");
    let build = Command::new(kode())
        .arg("build")
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(build.status.success(), "{}", failed(&build));
    let run = Command::new(&exe).output().unwrap();
    assert!(!run.status.success(), "the program must fail at runtime");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("division by zero"), "{stderr}");
    assert!(
        !stderr.contains("backtrace:"),
        "default build must not print one:\n{stderr}"
    );
    #[cfg(target_os = "macos")]
    assert!(
        !PathBuf::from(format!("{}.dSYM", exe.display())).exists(),
        "default build must not create a dSYM"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn debug_build_prints_a_source_line_backtrace() {
    let dir = temp_dir("debug");
    let src = dir.join("boom.kode");
    std::fs::write(&src, boom_source()).unwrap();
    let exe = dir.join("program");
    let build = Command::new(kode())
        .arg("build")
        .arg("--debug")
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(build.status.success(), "{}", failed(&build));
    let run = Command::new(&exe).output().unwrap();
    assert!(!run.status.success(), "the program must fail at runtime");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("backtrace:"), "{stderr}");
    assert!(
        stderr.contains("boom.kode:2"),
        "the failing expression on line 2 must appear:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn run_debug_also_prints_the_backtrace() {
    let dir = temp_dir("run");
    let src = dir.join("boom.kode");
    std::fs::write(&src, boom_source()).unwrap();
    let out = Command::new(kode())
        .arg("run")
        .arg("--debug")
        .arg(&src)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "the program must fail at runtime");
    assert!(
        stderr.contains("boom.kode:2"),
        "run --debug must resolve the source line:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
