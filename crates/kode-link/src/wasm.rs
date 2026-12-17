//! Link a wasm32-wasi module with the minimal runtime shim (ADR 0064).

use std::path::{Path, PathBuf};
use std::process::Command;

const RUNTIME_C: &str = include_str!("../../../tools/wasm/runtime.c");

fn clang() -> String {
    std::env::var("KODE_WASM_CC")
        .or_else(|_| std::env::var("KODE_CLANG"))
        .or_else(|_| std::env::var("CLANG"))
        .unwrap_or_else(|_| "clang".to_string())
}

fn runnable(program: &Path) -> bool {
    Command::new(program)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let cand = dir.join(name);
        if cand.is_file() && runnable(&cand) {
            return Some(cand);
        }
    }
    None
}

/// Find `wasm-ld` or `rust-lld` (which carries the wasm flavor).
fn wasm_lld() -> Result<(PathBuf, bool), String> {
    if let Ok(p) = std::env::var("KODE_WASM_LD") {
        let path = PathBuf::from(&p);
        if runnable(&path) {
            let flavor = path
                .file_name()
                .map(|n| n.to_string_lossy().contains("rust-lld"))
                .unwrap_or(false);
            return Ok((path, flavor));
        }
        return Err(format!("KODE_WASM_LD `{p}` could not be run"));
    }
    for name in [
        "wasm-ld",
        "wasm-ld-21",
        "wasm-ld-20",
        "wasm-ld-19",
        "wasm-ld-18",
    ] {
        if let Some(p) = on_path(name) {
            return Ok((p, false));
        }
    }
    if let Some(p) = on_path("rust-lld") {
        return Ok((p, true));
    }
    if let Ok(home) = std::env::var("RUSTUP_HOME")
        .or_else(|_| std::env::var("HOME").map(|h| format!("{h}/.rustup")))
    {
        let toolchains = PathBuf::from(home).join("toolchains");
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(&toolchains)
            .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).collect())
            .unwrap_or_default();
        // Prefer the stable toolchain when several are installed.
        dirs.sort_by_key(|p| {
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            (!name.starts_with("stable"), name)
        });
        for tc in dirs {
            let rustlib = tc.join("lib/rustlib");
            let Ok(targets) = std::fs::read_dir(&rustlib) else {
                continue;
            };
            for target in targets.flatten() {
                let wasm_ld = target.path().join("bin/gcc-ld/wasm-ld");
                if wasm_ld.is_file() && runnable(&wasm_ld) {
                    return Ok((wasm_ld, false));
                }
                let rust_lld = target.path().join("bin/rust-lld");
                if rust_lld.is_file() && runnable(&rust_lld) {
                    return Ok((rust_lld, true));
                }
            }
        }
    }
    Err(
        "wasm32-wasi needs a WebAssembly linker (`wasm-ld` or `rust-lld`); install LLVM/rustup \
         or set KODE_WASM_LD"
            .to_string(),
    )
}

fn fail(program: &str, out: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let detail = stderr.trim();
    if detail.is_empty() {
        format!("`{program}` failed with {}", out.status)
    } else {
        format!("`{program}` failed with {}:\n{detail}", out.status)
    }
}

/// Compile the IR object and the runtime shim, then link a WASI command module.
pub fn link_wasm(
    object: &[u8],
    output: &Path,
    _target: &kode_target::TargetSpec,
) -> Result<(), String> {
    let parent = output.parent().unwrap_or_else(|| Path::new("."));
    let stem = output
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "program".to_string());
    let dir = parent.join(format!(".{stem}.wasm-link"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let obj = dir.join("program.o");
    let csrc = dir.join("runtime.c");
    let rtobj = dir.join("runtime.o");
    let result = (|| {
        std::fs::write(&obj, object).map_err(|e| format!("cannot write wasm object: {e}"))?;
        std::fs::write(&csrc, RUNTIME_C).map_err(|e| format!("cannot write wasm runtime: {e}"))?;
        let cc = clang();
        let out = Command::new(&cc)
            .args(["--target=wasm32-unknown-wasi", "-O2", "-c"])
            .arg(&csrc)
            .arg("-o")
            .arg(&rtobj)
            .output()
            .map_err(|e| format!("cannot run `{cc}` for the wasm runtime: {e}"))?;
        if !out.status.success() {
            return Err(fail(&cc, &out));
        }
        let (ld, flavor) = wasm_lld()?;
        let mut cmd = Command::new(&ld);
        if flavor {
            cmd.arg("-flavor").arg("wasm");
        }
        cmd.args(["--no-entry", "--export=_start", "--export-memory", "-o"])
            .arg(output)
            .arg(&obj)
            .arg(&rtobj);
        let out = cmd
            .output()
            .map_err(|e| format!("cannot run {}: {e}", ld.display()))?;
        if !out.status.success() {
            return Err(fail(&ld.display().to_string(), &out));
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    if result.is_err() {
        let _ = std::fs::remove_file(output);
    }
    result
}
