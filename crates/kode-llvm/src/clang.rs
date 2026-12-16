//! Object files from textual IR, through whichever code generator this
//! installation provides.
//!
//! No LLVM libraries are linked into the compiler: the `.ll` text is written next
//! to the object and a separate tool lowers it. That tool is `kode-codegen` in a
//! managed installation and `clang` in a source checkout; `kode-toolchain`
//! decides which, and this module only knows how to run it and how to report what
//! went wrong.

use std::fmt;
use std::path::Path;
use std::process::Command;

use kode_toolchain::{Codegen, OptLevel};

#[derive(Debug)]
pub enum ClangError {
    /// The program could not be started at all.
    NotFound { program: String, error: String },
    /// The program ran and rejected the IR; the message is its stderr.
    Failed {
        program: String,
        status: String,
        stderr: String,
    },
    /// The IR or the object file could not be written.
    Io(String),
}

impl fmt::Display for ClangError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClangError::NotFound { program, error } => write!(
                f,
                "the LLVM backend needs `{program}` to turn the generated IR into an object, \
                 but it could not be run ({error}); {}",
                Codegen::resolve().install_hint()
            ),
            ClangError::Failed {
                program,
                status,
                stderr,
            } => write!(
                f,
                "`{program}` rejected the generated LLVM IR ({status}){}",
                if stderr.trim().is_empty() {
                    String::new()
                } else {
                    format!(":\n{}", stderr.trim_end())
                }
            ),
            ClangError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ClangError {}

/// A name for the code generator, for messages and for `kode doctor`.
pub fn clang_program() -> String {
    let tool = Codegen::resolve();
    tool.program.display().to_string()
}

/// Compile IR text into an object file at `object`, optimized (`-O2`).
pub fn compile_ir(ir: &str, object: &Path) -> Result<(), ClangError> {
    compile_ir_with(ir, object, "-O2")
}

/// Compile IR text into an object file at `object`, at the given optimisation
/// flag, for the host target.
pub fn compile_ir_with(ir: &str, object: &Path, opt_flag: &str) -> Result<(), ClangError> {
    compile_ir_for(ir, object, opt_flag, kode_target::TargetSpec::host())
}

/// Compile IR text into an object file for `target` at the given optimisation
/// flag. `-O0` exists for measurements (`kode build --opt=none`), so a benchmark
/// can compare two compilers that are both unoptimized.
pub fn compile_ir_for(
    ir: &str,
    object: &Path,
    opt_flag: &str,
    target: &kode_target::TargetSpec,
) -> Result<(), ClangError> {
    let ll = object.with_extension("ll");
    std::fs::write(&ll, ir)
        .map_err(|e| ClangError::Io(format!("cannot write {}: {e}", ll.display())))?;
    let tool = Codegen::resolve();
    let program = tool.program.display().to_string();
    let mut cmd = Command::new(&tool.program);
    let mut args = tool.args(OptLevel::from_flag(opt_flag), &ll, object, target);
    if let Ok(san) = std::env::var("KODE_SANITIZE") {
        for s in san.split(',') {
            let s = s.trim();
            if !s.is_empty() {
                args.push(format!("-fsanitize={s}").into());
            }
        }
        // Keep debug info so sanitizer reports are useful. Stop on the first
        // report so a sanitizer failure is visible in the process exit status.
        args.push("-g".into());
        args.push("-fno-omit-frame-pointer".into());
        args.push("-fno-sanitize-recover=all".into());
    }
    cmd.args(args);
    // A missing or non-executable code generator must be reported as such, never
    // as a child that "ran" and rejected the IR with exit status 127.
    kode_toolchain::force_fork_exec(&mut cmd);
    let output = cmd.output();
    match output {
        Ok(out) if out.status.success() => {
            if std::env::var_os("KODE_LLVM_KEEP_IR").is_none() {
                let _ = std::fs::remove_file(&ll);
            }
            Ok(())
        }
        Ok(out) => {
            let _ = std::fs::remove_file(&ll);
            Err(ClangError::Failed {
                program,
                status: out.status.to_string(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            })
        }
        Err(e) => {
            let _ = std::fs::remove_file(&ll);
            Err(ClangError::NotFound {
                program,
                error: e.to_string(),
            })
        }
    }
}
