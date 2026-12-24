//! Where the tools that build a Kode program come from.
//!
//! A Kode build needs two external programs: something that turns the textual
//! LLVM IR into an object file, and something that links that object with the
//! runtime archive into an executable. This crate answers *which* programs those
//! are, in one place, so the backend, the linker and `kode doctor` cannot
//! disagree about it.
//!
//! There are two kinds of answer, and they are not interchangeable:
//!
//! * **Bundled** — the managed installation the running `kode` belongs to holds
//!   `kode-codegen`, LLD and the LLVM library. Nothing else has to be installed.
//! * **System** — a source checkout: `clang` and `cc` from the machine's
//!   toolchain, which is what developers and cross-checks use.
//!
//! Discovery never mixes them silently. A bundle that is present but broken is an
//! error naming the file, not a quiet step sideways to `clang`, because a build
//! that works on the developer's machine and not on a user's is worse than one
//! that fails in both.

use std::path::{Path, PathBuf};

mod codegen;
mod linker;
#[cfg(windows)]
mod mingw;
mod pack;
pub mod sha256;
mod sysroot;

pub use codegen::{Codegen, CodegenKind, Origin};
pub use linker::{Linker, LinkerKind};
pub use pack::Pack;
pub use sysroot::system_interface;

/// The optimisation profile a build asks for.
///
/// These are the LLVM profiles the IR pipeline understands, not flags invented
/// here: `kode build --debug` has always meant "skip MIR optimisation, keep the
/// backend at -O2", and `--opt=none` means -O0 at both levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptLevel {
    O0,
    O1,
    O2,
    O3,
    Os,
    Oz,
}

impl OptLevel {
    pub fn flag(self) -> &'static str {
        match self {
            OptLevel::O0 => "-O0",
            OptLevel::O1 => "-O1",
            OptLevel::O2 => "-O2",
            OptLevel::O3 => "-O3",
            OptLevel::Os => "-Os",
            OptLevel::Oz => "-Oz",
        }
    }

    /// The same level as a `LLVMRunPasses` pipeline name, which is what
    /// `kode-codegen` takes.
    pub fn pipeline(self) -> &'static str {
        match self {
            OptLevel::O0 => "default<O0>",
            OptLevel::O1 => "default<O1>",
            OptLevel::O2 => "default<O2>",
            OptLevel::O3 => "default<O3>",
            OptLevel::Os => "default<Os>",
            OptLevel::Oz => "default<Oz>",
        }
    }

    /// Read `-O0`, `-O2`, `-Os` … back, for the tools that print their own flags.
    pub fn from_flag(flag: &str) -> OptLevel {
        match flag {
            "-O0" => OptLevel::O0,
            "-O1" => OptLevel::O1,
            "-O3" => OptLevel::O3,
            "-Os" => OptLevel::Os,
            "-Oz" => OptLevel::Oz,
            _ => OptLevel::O2,
        }
    }
}

/// The directory the running `kode` was installed into, if it looks like one.
///
/// A managed installation is `<root>/bin/kode` with `<root>/lib` beside it. A
/// `cargo run` binary has no such shape and gets `None`, which is how a source
/// checkout stays in system-toolchain mode without being asked.
pub fn install_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // Resolve a symlinked `kode` to the real file: a package manager that puts
    // `/usr/local/bin/kode` on PATH and the tree in `/opt/kode` must still find
    // its library.
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let bin = exe.parent()?;
    if bin.file_name()? != "bin" {
        return None;
    }
    let root = bin.parent()?;
    if root.join("lib").is_dir() {
        Some(root.to_path_buf())
    } else {
        None
    }
}

/// A tool file inside the installation, if it is there and runnable.
fn bundled(root: &Path, relative: &str) -> Option<PathBuf> {
    let path = root.join(relative);
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return None;
        }
    }
    Some(path)
}

/// Where installed target packs live inside an installation.
pub fn runtimes_dir() -> Option<PathBuf> {
    root().map(|r| r.join("lib/kode/runtimes"))
}

/// An installed pack for `triple`, if there is one with the archive it needs.
///
/// The absence of this directory is what keeps a machine in system-toolchain
/// mode: a source checkout has no packs and no installation root.
pub fn pack_dir(triple: &str) -> Option<PathBuf> {
    let root = runtimes_dir()?;
    let direct = root.join(triple);
    if direct.join("libkode_rt.a").is_file() {
        return Some(direct);
    }
    // A pack ships under its own name (`linux-x86_64`), which is a label a person
    // reads, not the triple the linker keys on. Looking only for the triple is
    // why a pack could be listed as installed and still be called missing by
    // `kode build --target`.
    for (dir, pack) in crate::pack::Pack::installed() {
        if pack.map(|p| p.triple == triple).unwrap_or(false) && dir.join("libkode_rt.a").is_file() {
            return Some(dir);
        }
    }
    None
}

/// `KODE_HOME` when set, then the installation the binary lives in.
pub fn root() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("KODE_HOME") {
        let path = PathBuf::from(home);
        if path.is_dir() {
            return Some(path);
        }
    }
    install_root()
}

/// Run `program --version` and return its first line.
///
/// The tools report the version that matters for compatibility: the LLVM one.
pub fn version_line(program: &Path) -> Result<String, String> {
    let mut cmd = std::process::Command::new(program);
    cmd.arg("--version");
    force_fork_exec(&mut cmd);
    let out = cmd.output().map_err(|e| format!("not found ({e})"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text
        .lines()
        .chain(String::from_utf8_lossy(&out.stderr).lines())
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_string();
    if !out.status.success() || line.is_empty() {
        return Err(if line.is_empty() {
            "it did not report a version".to_string()
        } else {
            line
        });
    }
    Ok(line)
}

/// Force `std::process` to start children through fork/exec instead of its
/// `posix_spawn` fast path.
///
/// `posix_spawn` can report success for a child whose `exec` failed. On Linux
/// x86-64 under Docker's Rosetta emulation that turned a missing clang or linker
/// into exit status 127 instead of a spawn error. The fork path returns the exec
/// errno through a pipe, so the caller sees `Err` and can print its install hint.
/// No-op on Windows, which has no fork.
pub fn force_fork_exec(cmd: &mut std::process::Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: the closure runs in the forked child, before exec, where only
        // async-signal-safe work is allowed. It does nothing and reports success,
        // so it allocates nothing, takes no locks and calls no libc function; the
        // fork/exec machinery itself is `std`'s responsibility.
        unsafe {
            cmd.pre_exec(|| Ok(()));
        }
    }
    #[cfg(not(unix))]
    let _ = cmd;
}
