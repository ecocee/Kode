//! Runtime backtraces for debug builds (ADR 0063).
//!
//! The compiler emits DWARF line tables and calls `kode_debug_enable` from
//! `main` only when `--debug` or `-g` is used. Default builds never enable this
//! path, so their output and behaviour are unchanged.
//!
//! Stack capture uses the platform unwinder (`backtrace` on Linux and macOS,
//! `RtlCaptureStackBackTrace` on Windows). Linux resolves addresses with
//! `addr2line`; macOS uses `atos`. Windows prints raw addresses because the
//! runtime does not ship a PDB reader. If the resolver is missing or fails, the
//! raw addresses are printed instead of crashing.

use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Called from `main` in a debug build.
#[no_mangle]
pub extern "C" fn kode_debug_enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Print a backtrace to stderr when debug info is enabled.
pub fn print_backtrace() {
    if !enabled() {
        return;
    }
    let frames = sys::frames();
    let mut resolved = 0usize;
    let mut raw: Vec<usize> = Vec::new();
    for addr in frames {
        if let Some(line) = resolve(addr) {
            eprintln!("  at {line}");
            resolved += 1;
            if resolved >= 16 {
                break;
            }
        } else {
            raw.push(addr);
        }
    }
    if resolved == 0 {
        if raw.is_empty() {
            eprintln!("  (no stack frames)");
        } else {
            for (i, addr) in raw.iter().take(12).enumerate() {
                eprintln!("  #{i} 0x{addr:x}");
            }
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod sys {
    use std::ffi::{c_char, c_int, c_void};

    #[repr(C)]
    struct DlInfo {
        dli_fname: *const c_char,
        dli_fbase: *mut c_void,
        dli_sname: *const c_char,
        dli_saddr: *mut c_void,
    }

    extern "C" {
        fn backtrace(buffer: *mut *mut c_void, size: c_int) -> c_int;
        fn dladdr(addr: *const c_void, info: *mut DlInfo) -> c_int;
    }

    pub fn frames() -> Vec<usize> {
        let mut buf: [*mut c_void; 64] = [std::ptr::null_mut(); 64];
        let n = unsafe { backtrace(buf.as_mut_ptr(), buf.len() as c_int) };
        if n <= 0 {
            return Vec::new();
        }
        buf[..n as usize]
            .iter()
            .map(|p| *p as usize)
            .filter(|a| *a != 0)
            .collect()
    }

    /// The load base of the executable that contains `addr`, if any.
    pub fn image_base(addr: usize) -> Option<usize> {
        let mut info = DlInfo {
            dli_fname: std::ptr::null(),
            dli_fbase: std::ptr::null_mut(),
            dli_sname: std::ptr::null(),
            dli_saddr: std::ptr::null_mut(),
        };
        let ok = unsafe { dladdr(addr as *const c_void, &mut info) };
        if ok == 0 || info.dli_fbase.is_null() {
            None
        } else {
            Some(info.dli_fbase as usize)
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod sys {
    pub fn frames() -> Vec<usize> {
        Vec::new()
    }
}

#[cfg(target_os = "windows")]
mod sys {
    use std::ffi::c_void;

    extern "system" {
        fn RtlCaptureStackBackTrace(
            frames_to_skip: u32,
            frames_to_capture: u32,
            backtrace: *mut *mut c_void,
            backtrace_hash: *mut u32,
        ) -> u16;
    }

    pub fn frames() -> Vec<usize> {
        let mut buf: [*mut c_void; 64] = [std::ptr::null_mut(); 64];
        let n = unsafe {
            RtlCaptureStackBackTrace(0, buf.len() as u32, buf.as_mut_ptr(), std::ptr::null_mut())
        };
        buf[..n as usize]
            .iter()
            .map(|p| *p as usize)
            .filter(|a| *a != 0)
            .collect()
    }
}

#[cfg(target_os = "linux")]
fn resolve(addr: usize) -> Option<String> {
    use std::process::Command;
    let exe = std::env::current_exe().ok()?;
    let base = sys::image_base(addr).unwrap_or(0);
    // PIE executables are linked at address 0; non-PIE ones keep their linked
    // virtual address. Try the PIE-relative address first, then the raw one.
    // `backtrace` stores return addresses; step back one byte so addr2line
    // lands on the call instruction instead of the following source line.
    let raw = if base != 0 && addr >= base {
        vec![addr - base, addr]
    } else {
        vec![addr]
    };
    let candidates: Vec<usize> = raw.iter().flat_map(|a| [a.saturating_sub(1), *a]).collect();
    for a in candidates {
        let out = Command::new("addr2line")
            .arg("-e")
            .arg(&exe)
            .arg("-f")
            .arg("-C")
            .arg(format!("0x{a:x}"))
            .output()
            .ok()?;
        if !out.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut lines = text.lines();
        let func = lines.next().unwrap_or("").trim();
        let loc = lines.next().unwrap_or("").trim();
        if loc.is_empty() || loc.starts_with("??") || loc.ends_with(":0") {
            continue;
        }
        if func.is_empty() || func == "??" {
            return Some(loc.to_string());
        }
        return Some(format!("{loc} in {func}"));
    }
    None
}

#[cfg(target_os = "macos")]
fn resolve(addr: usize) -> Option<String> {
    use std::process::Command;
    let exe = std::env::current_exe().ok()?;
    let base = sys::image_base(addr).unwrap_or(0);
    // macOS keeps DWARF in `<exe>.dSYM`; use it when the debug build made one.
    let dwarf = exe
        .file_name()
        .map(|name| {
            let mut p = std::path::PathBuf::from(format!(
                "{}.dSYM/Contents/Resources/DWARF",
                exe.display()
            ));
            p.push(name);
            p
        })
        .filter(|p| p.is_file());
    let target = dwarf.as_deref().unwrap_or(&exe);
    let mut cmd = Command::new("atos");
    cmd.arg("-o").arg(target);
    cmd.arg("-i");
    if base != 0 {
        cmd.arg("-l").arg(format!("0x{base:x}"));
    }
    cmd.arg(format!("0x{addr:x}"));
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.trim())
        .filter(|l| l.contains(':') && l.contains('('))
        .collect();
    if lines.is_empty() {
        return None;
    }
    Some(lines.join("\n  at "))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn resolve(_addr: usize) -> Option<String> {
    None
}
