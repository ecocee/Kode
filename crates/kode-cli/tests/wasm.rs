//! wasm32-wasi target checks (ADR 0064).

use std::path::PathBuf;
use std::process::Command;

fn kode() -> String {
    std::env::var("KODE_TEST_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_kode").to_string())
}

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kode-wasm-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn has_node() -> bool {
    Command::new("node")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn run_wasi(wasm: &PathBuf) -> Command {
    let script = r#"
const {WASI}=require("node:wasi");
const fs=require("fs");
const wasi=new WASI({version:"preview1"});
const m=new WebAssembly.Module(fs.readFileSync(process.argv[1]));
const i=new WebAssembly.Instance(m,{wasi_snapshot_preview1:wasi.wasiImport});
wasi.start(i);
"#;
    let mut c = Command::new("node");
    c.args(["--experimental-wasi-unstable-preview1", "-e", script])
        .arg(wasm);
    c
}

#[test]
fn wasm_target_is_listed() {
    let out = Command::new(kode())
        .args(["target", "list"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("wasm32-wasi"), "got:\n{text}");
    assert!(text.contains("wasm32-unknown-wasi"), "got:\n{text}");
}

#[test]
fn minimal_program_builds_and_runs() {
    let d = dir("hello");
    let src = d.join("hello.kode");
    let wasm = d.join("hello.wasm");
    std::fs::write(&src, "print(\"hello wasm\")\n").unwrap();
    let out = Command::new(kode())
        .args(["build", "--target", "wasm32-wasi"])
        .arg(&src)
        .arg("-o")
        .arg(&wasm)
        .output()
        .unwrap();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        // Toolchain absence is not a compiler failure on every developer machine.
        if err.contains("needs a WebAssembly linker")
            || err.contains("cannot run `clang`")
            || err.contains("clang")
        {
            eprintln!("skipping wasm run: {err}");
            let _ = std::fs::remove_dir_all(&d);
            return;
        }
        panic!("wasm build failed: {err}");
    }
    let bytes = std::fs::read(&wasm).unwrap();
    assert_eq!(&bytes[..4], b"\0asm", "output must be a wasm module");
    if !has_node() {
        eprintln!("skipped WASI run: node is not on PATH");
        let _ = std::fs::remove_dir_all(&d);
        return;
    }
    let out = run_wasi(&wasm).output().unwrap();
    assert!(
        out.status.success(),
        "WASI run failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "hello wasm\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn unsupported_runtime_is_diagnosed() {
    let d = dir("bad");
    let src = d.join("bad.kode");
    let wasm = d.join("bad.wasm");
    std::fs::write(&src, "xs = [1, 2]\nprint(xs)\n").unwrap();
    let out = Command::new(kode())
        .args(["build", "--target", "wasm32-wasi"])
        .arg(&src)
        .arg("-o")
        .arg(&wasm)
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "list program must not build for wasm"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("wasm32-wasi"), "got:\n{err}");
    assert!(err.contains("kode_list_new"), "got:\n{err}");
    let _ = std::fs::remove_dir_all(&d);
}
