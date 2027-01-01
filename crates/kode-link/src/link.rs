use std::path::Path;
use std::process::Command;

use kode_toolchain::{Linker, LinkerKind};

/// A name for the linker, for messages and for `kode doctor`.
pub fn cc_program() -> String {
    Linker::resolve().program.display().to_string()
}

/// Link an object file with the Kode runtime into an executable for the host.
pub fn link(
    object: &[u8],
    output: &Path,
    runtime_libs: &[&Path],
    strip: bool,
) -> Result<(), String> {
    link_for(
        object,
        output,
        runtime_libs,
        strip,
        kode_target::TargetSpec::host(),
    )
}

/// Link an object file with the Kode runtime into an executable for `target`.
///
/// The target decides the system libraries and the strip flag; the linker driver
/// itself is still the C compiler, which is what makes a static Kode binary link
/// against the platform's C runtime on every supported OS.
pub fn link_for(
    object: &[u8],
    output: &Path,
    runtime_libs: &[&Path],
    strip: bool,
    target: &kode_target::TargetSpec,
) -> Result<(), String> {
    link_for_with(object, output, runtime_libs, strip, target, &[], false)
}

/// Like [`link_for`], with extra linker arguments from the command line
/// (`--link-lib`, `--link-search`) appended after the target's own flags.
pub fn link_for_with(
    object: &[u8],
    output: &Path,
    runtime_libs: &[&Path],
    strip: bool,
    target: &kode_target::TargetSpec,
    extra_args: &[String],
    debug: bool,
) -> Result<(), String> {
    link_objects_for_with(
        &[object],
        output,
        runtime_libs,
        strip,
        target,
        extra_args,
        debug,
    )
}

/// Link several object files with the Kode runtime into an executable. The
/// objects are passed to the linker in the order given.
pub fn link_objects_for_with(
    objects: &[&[u8]],
    output: &Path,
    runtime_libs: &[&Path],
    strip: bool,
    target: &kode_target::TargetSpec,
    extra_args: &[String],
    debug: bool,
) -> Result<(), String> {
    if target.exe_format == kode_target::ExeFormat::Wasm {
        return match objects {
            [one] => crate::link_wasm(one, output, target),
            _ => Err("the wasm backend expects one object file".into()),
        };
    }
    let mut obj_paths: Vec<String> = Vec::with_capacity(objects.len());
    for (i, object) in objects.iter().enumerate() {
        let obj_path = format!("{}.kode.{i}.o", output.display());
        std::fs::write(&obj_path, object).map_err(|e| format!("cannot write {obj_path}: {e}"))?;
        obj_paths.push(obj_path);
    }
    let obj_refs: Vec<&Path> = obj_paths.iter().map(|p| Path::new(p.as_str())).collect();
    // The flavour of LLD is chosen by the name it runs under, so it must be
    // resolved for this target, not for the host.
    let tool = Linker::resolve_for(target);
    let cc = tool.program.display().to_string();
    // ELF and PE packs carry the startup objects and the C library they link
    // against. Passing `None` here made every cross link fail with "install the
    // pack" while the pack was installed, because nothing ever handed its
    // sysroot to the linker.
    let sysroot = kode_toolchain::pack_dir(target.triple)
        .map(|dir| dir.join("sysroot"))
        .filter(|dir| dir.is_dir());
    let mut args = tool.args_for_objects(
        &obj_refs,
        output,
        runtime_libs,
        strip,
        target,
        sysroot.as_deref(),
    )?;
    if debug && target.exe_format == kode_target::ExeFormat::MachO {
        // Keep the debug map so dsymutil can find the object while it runs.
        // `-Wl,-no_deduplicate` is a cc-driver -> Apple ld64 flag; ld64.lld
        // rejects `-Wl,` and does not require it.
        if tool.kind == LinkerKind::Cc {
            args.push("-Wl,-no_deduplicate".into());
        }
    }
    // GCC on Windows strips in the link (`-s`), and `strip` afterwards only pads.
    let mingw = target.exe_format == kode_target::ExeFormat::Coff && tool.kind == LinkerKind::Cc;
    if mingw && !debug && !strip {
        // PE keeps DWARF in the executable, and Rust's own libraries bring 2 MB
        // of it into hello world. Symbol names stay, and `-g` skips this.
        args.push("-Wl,--strip-debug".into());
    }
    for arg in extra_args {
        args.push(arg.clone().into());
    }
    // Opt-in sanitizer flags, applied to both compile and link. Must match
    // KODE_SANITIZE used when compiling the IR and the runtime.
    if let Ok(san) = std::env::var("KODE_SANITIZE") {
        for s in san.split(',') {
            let s = s.trim();
            if !s.is_empty() {
                args.push(format!("-fsanitize={s}").into());
            }
        }
        args.push("-g".into());
        args.push("-fno-omit-frame-pointer".into());
        args.push("-fno-sanitize-recover=all".into());
    }
    // Opt-in linker map, for tests that need to know which archive members were
    // pulled in. Never on by default: the map is large and only a diagnostic.
    if let Ok(map) = std::env::var("KODE_LINK_MAP") {
        if map.is_empty() {
            return Err("KODE_LINK_MAP names an empty path".to_string());
        }
        args.push(if target.exe_format == kode_target::ExeFormat::MachO {
            format!("-Wl,-map,{map}").into()
        } else {
            format!("-Wl,-Map={map}").into()
        });
    }
    let mut cmd = Command::new(&tool.program);
    cmd.args(&args);
    // A missing or non-executable linker must be reported as such, never as a
    // child that "ran" and exited 127.
    crate::force_fork_exec(&mut cmd);
    // The linker's own messages are captured, never inherited. A build that
    // retries a smaller runtime first would otherwise print the failed attempt's
    // "undefined symbols" to the user even though the next attempt succeeds, and
    // a real failure would be buried in that noise.
    let status = cmd.output();
    let result = match status {
        Ok(out) if out.status.success() => {
            let mut debug_result = Ok(());
            if debug && target.exe_format == kode_target::ExeFormat::MachO {
                debug_result = make_dsym(output);
            }
            if debug_result.is_ok() && strip && !mingw {
                strip_symbols(output);
            }
            debug_result
        }
        // Never leave a stale or half-written executable behind: a caller that
        // ignores the error must not find a binary from an earlier build here.
        Ok(out) => {
            let _ = std::fs::remove_file(output);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let detail = if stderr.trim().is_empty() {
                String::new()
            } else {
                format!(":\n{}", stderr.trim_end())
            };
            Err(format!(
                "the linker `{cc}` failed with {}{detail}",
                out.status
            ))
        }
        Err(e) => {
            let _ = std::fs::remove_file(output);
            Err(format!(
                "could not start the linker `{cc}` ({e}); {}",
                tool.install_hint()
            ))
        }
    };
    for obj_path in &obj_paths {
        let _ = std::fs::remove_file(obj_path);
    }
    result
}

/// Bundle the executable's DWARF into `<output>.dSYM` on macOS while the
/// object file is still present. macOS links keep DWARF out of the executable;
/// `atos` reads it from the bundle, and the runtime looks there.
fn make_dsym(output: &Path) -> Result<(), String> {
    let dsym = format!("{}.dSYM", output.display());
    let mut cmd = Command::new("dsymutil");
    cmd.arg("-o").arg(&dsym).arg(output);
    crate::force_fork_exec(&mut cmd);
    match cmd.output() {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(format!(
            "debug build on macOS needs `dsymutil` to bundle line tables: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        Err(e) => Err(format!(
            "debug build on macOS needs `dsymutil`, which could not be run ({e})"
        )),
    }
}

/// Take the local symbols off a release binary.
///
/// `-Wl,-x` asks the linker to leave them out, and on Mach-O it leaves most of
/// them in: a hello-world binary keeps 1,995 symbols at 392 KB, where `strip -x`
/// afterwards leaves 65 at 302 KB. So `--release` strips after the link.
///
/// Deliberately best-effort. The build has already succeeded and the binary
/// already runs; a machine or an SDK without `strip` (the standalone SDK goal)
/// must keep producing working programs, only larger ones. `KODE_STRIP` names a
/// different tool and `KODE_NO_STRIP=1` turns this off.
fn strip_symbols(output: &Path) {
    if std::env::var_os("KODE_NO_STRIP").is_some() {
        return;
    }
    let tool = std::env::var("KODE_STRIP").unwrap_or_else(|_| "strip".to_string());
    let mut cmd = Command::new(&tool);
    // `-x` drops local symbols and keeps global ones, which is what an executable
    // needs to be loaded and what `strip` does by default almost everywhere.
    cmd.arg("-x").arg(output);
    crate::force_fork_exec(&mut cmd);
    let _ = cmd.output();
}
