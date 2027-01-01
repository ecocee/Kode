//! `exec(program, args, cwd)`: run another program and collect its output.
//!
//! This is the process API a self-hosted Kode compiler needs: it must be able to
//! call the C compiler and the linker. Arguments are passed as a list, never
//! through a shell, so a path or an argument containing spaces or quotes is safe.
//!
//! `std::process::Command::output` reads stdout and stderr concurrently, so a
//! program that writes more than a pipe buffer to either stream cannot deadlock.
//! stdin is closed: a program that asks for input sees end of file instead of
//! hanging the compiler.

use std::process::Command;

use crate::collections::list::{kode_list_get, kode_list_len};
use crate::core::error::throw_msg;
use crate::core::object::{kode_obj_new, Header};
use crate::text::string::{bytes, from_external};

/// `ProcessResult { code: int, stdout: string, stderr: string }`, mirroring the
/// class declared in `kode-sema/src/check/mod.rs`.
const FIELDS: i64 = 3;
/// Fields 1 and 2 are strings; field 0 (`code`) is an int.
const MASK: i64 = 0b110;

unsafe fn text(p: *const Header) -> String {
    // SAFETY: Caller guarantees `p` is a valid string header.
    String::from_utf8_lossy(unsafe { bytes(p) }).to_string()
}

fn result(code: i64, out: &[u8], err: &[u8]) -> *mut Header {
    // SAFETY: `kode_obj_new(3, 0b110)` allocates 3 fields (`code`, `stdout`, `stderr`)
    // at 8-byte slots 5, 6, 7.
    unsafe {
        let p = kode_obj_new(FIELDS, MASK);
        *((p as *mut i64).add(5)) = code;
        *((p as *mut *mut Header).add(6)) = from_external(out);
        *((p as *mut *mut Header).add(7)) = from_external(err);
        p
    }
}

/// # Safety
/// `program` and `cwd` must be valid strings, and `args` a list of strings.
#[no_mangle]
pub unsafe extern "C" fn kode_proc_exec(
    program: *const Header,
    args: *const Header,
    cwd: *const Header,
) -> *mut Header {
    // SAFETY: Caller guarantees `program`, `cwd`, and `args` elements are valid headers.
    let name = unsafe { text(program) };
    if name.is_empty() {
        throw_msg("exec needs a program name");
        return std::ptr::null_mut();
    }
    let mut cmd = Command::new(&name);
    let len = unsafe { kode_list_len(args) };
    for i in 0..len {
        let item = unsafe { kode_list_get(args as *mut Header, i, 0) } as *const Header;
        cmd.arg(unsafe { text(item) });
    }
    let dir = unsafe { text(cwd) };
    if !dir.is_empty() {
        cmd.current_dir(&dir);
    }
    // Force the fork/exec path in `std::process`. Its `posix_spawn` fast path can
    // report success for a child whose `exec` failed (observed on Linux x86-64
    // under emulation, where a missing program became a silent exit 127); fork
    // reports the exec errno through a pipe, so "cannot run" really raises.
    //
    // This is duplicated from `kode_link::force_fork_exec` because `kode-rt` is a
    // dependency-free static library: it cannot depend on the linker crate.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: the closure runs in the forked child, before exec, where only
        // async-signal-safe work is allowed. It does nothing and reports success,
        // so it allocates nothing, takes no locks and calls no libc function.
        unsafe {
            cmd.pre_exec(|| Ok(()));
        }
    }
    match cmd.output() {
        Ok(out) => result(
            out.status.code().map(|c| c as i64).unwrap_or(-1),
            &out.stdout,
            &out.stderr,
        ),
        Err(e) => {
            throw_msg(&format!("cannot run `{name}`: {e}"));
            std::ptr::null_mut()
        }
    }
}
