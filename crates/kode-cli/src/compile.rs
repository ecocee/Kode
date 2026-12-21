//! Source to executable: load and check a program, lower it to an object file,
//! and link it against the runtime.
//!
//! `main` owns command dispatch and the commands themselves. Everything that
//! turns source into a program — including the target and linker decisions —
//! lives here, so the entry point stays a map of the CLI rather than a second
//! compiler module.

use std::path::{Path, PathBuf};
use std::process::Command;

use kode_mir::Mode;
use kode_sema::Checked;
use kode_syntax::ast::Program;

use crate::args::Options;
use crate::report::report;
use crate::source::SourceMap;
use crate::{tmpdir, RUNTIME_CORE, RUNTIME_NET};

/// A program that passed the front end, with the source map its spans belong to.
pub(crate) struct Front {
    pub program: Program,
    pub checked: Checked,
    pub map: SourceMap,
}

/// Load, parse and check a program (and its imports). `Err` carries the exit code.
pub(crate) fn front_end(opts: &Options, file: &str) -> Result<Front, u8> {
    let loaded = match crate::driver::load(Path::new(file)) {
        Ok(l) => l,
        Err((map, errs)) => {
            report(opts.json, &map, &errs);
            return Err(1);
        }
    };
    let checked = match kode_sema::check(&loaded.program, &loaded.modules) {
        Ok(c) => c,
        Err(errs) => {
            report(opts.json, &loaded.map, &errs);
            return Err(1);
        }
    };
    report(opts.json, &loaded.map, &checked.warnings);
    if opts.strict && !checked.warnings.is_empty() {
        return Err(1);
    }
    Ok(Front {
        program: loaded.program,
        checked,
        map: loaded.map,
    })
}

/// Lower a checked program to an object file, with the options this run asked for.
pub(crate) fn object_for(opts: &Options, f: &Front, mode: Mode) -> Result<Vec<u8>, String> {
    let mut mir = kode_mir::lower(&f.program, &f.checked, &f.map, mode);
    // `--debug` skips the MIR optimizer but leaves clang at `-O2` (its documented
    // behaviour); `--opt=none` turns both off, so a measurement can run two
    // compilers that are both unoptimized.
    if !(opts.debug || opts.opt_none) {
        kode_mir::opt::optimize(&mut mir);
    }
    kode_mir::verify::verify(&mir).map_err(|e| format!("internal compiler error: {e}"))?;
    let target = target_for(opts)?;
    let debug = opts.debug || opts.debug_info;
    let (file, dir) = if debug {
        let name = f
            .map
            .files
            .first()
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "<input>".to_string());
        let path = Path::new(&name);
        let file = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.clone());
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| ".".to_string());
        (file, dir)
    } else {
        (String::new(), String::new())
    };
    llvm_object(
        &mir,
        if opts.opt_none { "-O0" } else { "-O2" },
        target,
        debug,
        &file,
        &dir,
    )
}

/// Compile and link a three-line program through the real pipeline, into `dir`.
///
/// `kode doctor` calls this: a clang that answers `--version` but cannot produce a
/// usable object, or a runtime archive from a different ABI, is the failure mode
/// that matters, and only an actual compile notices it.
pub(crate) fn smoke(dir: &Path) -> Result<(), String> {
    let src = dir.join("doctor.kode");
    std::fs::write(&src, "print(\"kode doctor ok\")\n")
        .map_err(|e| format!("cannot write the check program: {e}"))?;
    let opts = Options::default();
    let file = src.to_string_lossy().to_string();
    let front =
        front_end(&opts, &file).map_err(|_| "the compiler rejected its own program".to_string())?;
    let object = object_for(&opts, &front, Mode::Run)?;
    let spec = target_for(&opts)?;
    let libs = runtime_libs(dir, spec)?;
    let exe = dir.join("doctor-program");
    link_runtime(&object, &exe, &libs, false, spec, &[], false)
}

/// The target this invocation builds for: `--target`, or the host.
///
/// An unsupported target is refused here, before any IR is written, so a
/// half-built binary for a platform Kode cannot link for never appears.
pub(crate) fn target_for(opts: &Options) -> Result<&'static kode_target::TargetSpec, String> {
    let spec = match opts.target.as_deref() {
        Some(name) => kode_target::TargetSpec::by_name(name).ok_or_else(|| {
            let known: Vec<&str> = kode_target::TargetSpec::all()
                .iter()
                .map(|t| t.name)
                .collect();
            format!(
                "unknown target `{name}`; this compiler knows {}",
                known.join(", ")
            )
        })?,
        None => kode_target::TargetSpec::host(),
    };
    // `check` also rejects a target with no embedded runtime, which describes
    // every foreign target until a pack is installed. Whether a pack supplies one
    // is decided below, where the installation can actually be looked at.
    if let Err(why) = spec.check() {
        if !why.contains("carries no runtime archive") {
            return Err(why);
        }
    }
    // A host target links the archives this binary carries. A foreign target
    // needs an installed pack, and linking the host's archives for it would
    // produce a binary that looks right and is wrong, so it is refused here —
    // before any IR is written — until a pack for it is installed.
    if spec.is_host() || spec.wasm {
        return Ok(spec);
    }
    // Every foreign target reads as `Missing` to `kode-target`, which has no
    // filesystem; the installation on disk is what decides. Resolving this by
    // triple rather than by name is also what makes `kode target add linux-x64`
    // and `kode build --target linux-aarch64-musl` agree about the same pack.
    match crate::target::pack_archive_dir(spec) {
        Some(_) => Ok(spec),
        None => Err(format!(
            "the `{}` runtime pack is not installed; `kode target add {} --path <dir>` \
             installs one, and `kode target list` shows what is there",
            spec.name, spec.name
        )),
    }
}

/// Lower MIR to textual LLVM IR, then ask clang for an object file.
/// A missing clang is an error, never a quiet fallback to another code path.
fn llvm_object(
    mir: &kode_mir::ir::MirProgram,
    opt_flag: &str,
    target: &kode_target::TargetSpec,
    debug: bool,
    filename: &str,
    directory: &str,
) -> Result<Vec<u8>, String> {
    let ir = kode_llvm::emit_with_debug(mir, target, debug, filename, directory)?;
    let dir = tmpdir::private_dir("llvm")?;
    let object = dir.join("program.o");
    let result = kode_llvm::compile_ir_for(&ir, &object, opt_flag, target)
        .map_err(|e| e.to_string())
        .and_then(|_| {
            std::fs::read(&object).map_err(|e| format!("cannot read the object file: {e}"))
        });
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// Write the runtime library to `dir` and return its path.
/// `KODE_RT_LIB` can point at another runtime (for compiler development).
pub(crate) fn runtime_libs(
    dir: &Path,
    target: &kode_target::TargetSpec,
) -> Result<Vec<PathBuf>, String> {
    if target.wasm {
        return Ok(Vec::new());
    }
    if let Ok(p) = std::env::var("KODE_RT_LIB") {
        let path = PathBuf::from(p);
        let bytes = std::fs::read(&path)
            .map_err(|e| format!("cannot read the runtime archive {}: {e}", path.display()))?;
        kode_target::check_layout(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        return Ok(vec![path]);
    }

    // Core plus networking, in the order the linker sees them. The third archive
    // this used to write was byte-for-byte the concatenation of these two, so a
    // program that needed both paid for the same code twice. A foreign target
    // gets its pack's archives instead: the embedded ones are for this machine.
    crate::target::runtime_archives(
        target,
        &[
            (Path::new("libkode_rt_core.a"), RUNTIME_CORE),
            (Path::new("libkode_rt_net.a"), RUNTIME_NET),
        ],
        dir,
    )
}

/// Link against core alone, and only fall back to core plus the network archive if
/// the linker asks for something core does not have. Programs that never touch the
/// network stay on the first path; a program whose runtime shape pulls a symbol
/// that merely shares an object with TLS code still links, just larger.
pub(crate) fn link_runtime(
    object: &[u8],
    output: &Path,
    libs: &[PathBuf],
    strip: bool,
    target: &kode_target::TargetSpec,
    extra_args: &[String],
    debug: bool,
) -> Result<(), String> {
    if libs.len() < 2 {
        let refs: Vec<&Path> = libs.iter().map(|p| p.as_path()).collect();
        return kode_link::link_for_with(object, output, &refs, strip, target, extra_args, debug);
    }

    // `libs` is [core, net]. Linking with --gc-sections drops objects that no
    // *earlier* archive references, so a core object only needed by the net
    // archive (for example the object holding `is_aligned_to`, which
    // rustls-pki-types references) would be removed before the net archive is
    // seen. Putting the net archive first on the combined attempt keeps those
    // references visible while --gc-sections still trims the rest.
    let core_path = libs[0].as_path();
    let net_path = libs[1].as_path();
    let core_only: Vec<&Path> = vec![core_path];
    let combined: Vec<&Path> = vec![net_path, core_path];
    let attempts: [Vec<&Path>; 2] = [core_only, combined];

    // Smallest first: core alone is what keeps hello world at ~302 KB. Each retry
    // only happens when the linker says something is missing, and the last attempt
    // is core plus networking. The last error is the one reported: it is the
    // attempt that links everything, so it explains the failure, while the smaller
    // attempt only reports what it was missing.
    let mut last_error: Option<String> = None;

    for attempt in &attempts {
        match kode_link::link_for_with(object, output, attempt, strip, target, extra_args, debug) {
            Ok(()) => return Ok(()),
            Err(why) => last_error = Some(why),
        }
    }

    Err(format!(
        "could not link against the runtime in {} attempts (smallest first: {})",
        attempts.len(),
        last_error.unwrap_or_default()
    ))
}

/// Link into a temporary folder, run with the program arguments, clean up.
/// Returns the program's exit code.
pub(crate) fn run_object(
    object: &[u8],
    tag: &str,
    prog_args: &[String],
    target: &kode_target::TargetSpec,
    extra_args: &[String],
    debug: bool,
) -> Result<u8, String> {
    if target.wasm {
        return Err(
            "wasm32-wasi modules cannot be run directly; use `kode build --target wasm32-wasi` \
             and run the .wasm file with a WASI runtime"
                .into(),
        );
    }
    let dir = tmpdir::private_dir(tag)?;
    let exe = dir.join("program");
    let result = runtime_libs(&dir, target)
        .and_then(|libs| link_runtime(object, &exe, &libs, false, target, extra_args, debug))
        .and_then(|_| {
            Command::new(&exe)
                .args(prog_args)
                .status()
                .map_err(|e| format!("cannot run the program: {e}"))
        });
    let _ = std::fs::remove_dir_all(&dir);
    Ok(result?.code().unwrap_or(1) as u8)
}
