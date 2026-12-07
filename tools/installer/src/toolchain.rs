//! The two programs the compiler needs to build a program on Windows.
//!
//! The published tarball is the compiler alone, so `kode build` fails with
//! "the LLVM backend needs `clang` ..." until LLVM's `clang` (the backend) and
//! MinGW-w64's `gcc` (the linker driver) exist. This module finds them, offers
//! to install what is missing through winget, and writes `KODE_CLANG` and
//! `KODE_CC` so neither has to be on `PATH`.
//!
//! The winget ids match `setup.ps1`, so the one-line setup and this installer
//! put the same two packages on the machine.

use crate::doctor;
use anyhow::Result;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const CLANG_ID: &str = "LLVM.LLVM";
pub const MINGW_ID: &str = "BrechtSanders.WinLibs.POSIX.UCRT";

pub struct Toolchain {
    pub clang: Option<PathBuf>,
    pub cc: Option<PathBuf>,
}

impl Toolchain {
    pub fn complete(&self) -> bool {
        self.clang.is_some() && self.cc.is_some()
    }
}

pub struct Outcome {
    pub toolchain: Toolchain,
    pub installed: bool,
    pub doctor_ok: bool,
}

/// Find the toolchain, offer to install what is missing, then prove the pair
/// works on a real compile. A missing toolchain is reported, never fatal: the
/// compiler itself is already installed.
pub fn ensure(install_dir: &Path) -> Result<Outcome> {
    let mut toolchain = probe();
    let mut installed = false;

    if !toolchain.complete() && cfg!(target_os = "windows") {
        report_missing(&toolchain);
        if confirm("  Install them now with winget? [Y/n] ") {
            installed = install_missing(&toolchain);
            toolchain = probe();
            remember(&toolchain);
        }
    }

    if !toolchain.complete() && cfg!(target_os = "windows") {
        println!();
        println!("  Install them yourself, then run `kode doctor`:");
        println!("    winget install --id {CLANG_ID} --exact");
        println!("    winget install --id {MINGW_ID} --exact");
        println!("  Or re-run this installer; it will find them and set KODE_CLANG/KODE_CC.");
        println!();
    }

    let doctor_ok = toolchain.complete() && doctor::run_doctor(install_dir).is_ok();
    Ok(Outcome {
        toolchain,
        installed,
        doctor_ok,
    })
}

fn report_missing(t: &Toolchain) {
    println!();
    println!("  The compiler is installed, but it cannot build programs yet:");
    println!(
        "    clang (LLVM backend)   {}",
        if t.clang.is_some() {
            "found"
        } else {
            "not found"
        }
    );
    println!(
        "    gcc   (MinGW linker)   {}",
        if t.cc.is_some() { "found" } else { "not found" }
    );
}

fn confirm(prompt: &str) -> bool {
    print!("{prompt}");
    let _ = io::stdout().flush();
    let mut input = String::new();
    if io::stdin().read_line(&mut input).is_err() {
        return false;
    }
    !input.trim().eq_ignore_ascii_case("n")
}

fn install_missing(t: &Toolchain) -> bool {
    let mut ok = true;
    if t.clang.is_none() {
        ok &= winget_install(CLANG_ID);
    }
    if t.cc.is_none() {
        ok &= winget_install(MINGW_ID);
    }
    ok
}

fn winget_install(id: &str) -> bool {
    println!("  Installing {id} with winget...");
    let base = [
        "install",
        "--id",
        id,
        "--exact",
        "--accept-source-agreements",
        "--accept-package-agreements",
    ];
    let mut args: Vec<&str> = base.to_vec();
    args.push("--silent");
    if run("winget", &args) {
        return true;
    }
    // A portable package may reject --silent; retry with the package default.
    args.pop();
    if run("winget", &args) {
        return true;
    }
    println!("  winget could not install {id}.");
    false
}

fn run(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Point the compiler at what was installed, this session and the next.
fn remember(t: &Toolchain) {
    if let Some(clang) = &t.clang {
        remember_one("KODE_CLANG", clang);
    }
    if let Some(cc) = &t.cc {
        remember_one("KODE_CC", cc);
    }
}

fn remember_one(name: &str, value: &Path) {
    std::env::set_var(name, value);
    if cfg!(target_os = "windows") {
        // setx writes the user environment, which is where setup.ps1 writes too.
        let _ = Command::new("setx").arg(name).arg(value).status();
    }
}

pub fn probe() -> Toolchain {
    Toolchain {
        clang: find_clang(),
        cc: find_cc(),
    }
}

fn find_clang() -> Option<PathBuf> {
    if let Some(path) = from_env("KODE_CLANG") {
        return Some(path);
    }
    if let Some(path) = on_path("clang") {
        return Some(path);
    }
    for key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = std::env::var_os(key) {
            let candidate = PathBuf::from(base)
                .join("LLVM")
                .join("bin")
                .join("clang.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_cc() -> Option<PathBuf> {
    if let Some(path) = from_env("KODE_CC") {
        return Some(path);
    }
    if let Some(path) = on_path("gcc") {
        return Some(path);
    }
    if let Some(path) = find_winlibs_gcc() {
        return Some(path);
    }
    for candidate in [
        r"C:\msys64\ucrt64\bin\gcc.exe",
        r"C:\msys64\mingw64\bin\gcc.exe",
        r"C:\mingw64\bin\gcc.exe",
    ] {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

fn from_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_file())
}

/// winget's portable packages land under LOCALAPPDATA and are not on PATH in
/// the process that installed them, so look there before giving up.
fn find_winlibs_gcc() -> Option<PathBuf> {
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join("Microsoft")
        .join("WinGet")
        .join("Packages");
    for entry in std::fs::read_dir(&base).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("BrechtSanders.WinLibs") {
            continue;
        }
        if let Some(found) = find_file(&entry.path(), "gcc.exe", 5) {
            return Some(found);
        }
    }
    None
}

fn find_file(dir: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    if depth == 0 {
        return None;
    }
    let mut dirs = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            dirs.push(path);
        } else if entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(name)
        {
            return Some(path);
        }
    }
    dirs.into_iter()
        .find_map(|d| find_file(&d, name, depth - 1))
}

fn on_path(program: &str) -> Option<PathBuf> {
    let lister = if cfg!(target_os = "windows") {
        "where"
    } else {
        "which"
    };
    let out = Command::new(lister).arg(program).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .next()
        .map(|line| PathBuf::from(line.trim()))
        .filter(|p| p.is_file())
}
