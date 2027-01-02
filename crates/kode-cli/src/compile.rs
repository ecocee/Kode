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
    pub graph_hash: String,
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
    crate::incremental::save_graph_snapshot(opts, file, &loaded.graph);
    let graph_hash = crate::incremental::graph_hash(&loaded.graph);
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
        graph_hash,
    })
}

fn lower_mir(opts: &Options, f: &Front, mode: Mode) -> Result<kode_mir::ir::MirProgram, String> {
    let debug_asserts = !opts.release || mode == Mode::Test;
    let mut mir =
        kode_mir::lower_with_debug_asserts(&f.program, &f.checked, &f.map, mode, debug_asserts);
    // `--debug` skips the MIR optimizer but leaves clang at `-O2` (its documented
    // behaviour); `--opt=none` turns both off, so a measurement can run two
    // compilers that are both unoptimized.
    if !(opts.debug || opts.opt_none) {
        kode_mir::opt::optimize(&mut mir);
    }
    kode_mir::verify::verify(&mir).map_err(|e| format!("internal compiler error: {e}"))?;
    Ok(mir)
}

/// Lower a checked program to an object file, with the options this run asked for.
pub(crate) fn object_for(opts: &Options, f: &Front, mode: Mode) -> Result<Vec<u8>, String> {
    let mir = lower_mir(opts, f, mode)?;
    let target = target_for(opts)?;
    let opt_flag = if opts.opt_none { "-O0" } else { "-O2" };
    llvm_object_for_mir(opts, f, &mir, mode, opt_flag, target)
}

/// Lower a checked program into one or more object files. With the incremental
/// caches enabled and the clang driver in use, unchanged functions come from the
/// function-object cache and only changed functions are compiled.
pub(crate) fn objects_for(opts: &Options, f: &Front, mode: Mode) -> Result<Vec<Vec<u8>>, String> {
    let mir = lower_mir(opts, f, mode)?;
    let target = target_for(opts)?;
    let opt_flag = if opts.opt_none { "-O0" } else { "-O2" };
    // Struct externs bypass the incremental cache: their calls need a generated
    // C wrapper that is compiled alongside the module.
    if mir_has_struct_extern(&mir) {
        let mut objects = vec![llvm_object_for_mir(opts, f, &mir, mode, opt_flag, target)?];
        if let Some(src) = generate_wrapper_c(&mir) {
            let tmp = tmpdir::private_dir("wrapper")?;
            let cpath = tmp.join("wrapper.c");
            std::fs::write(&cpath, src).map_err(|e| format!("cannot write wrapper source: {e}"))?;
            let opath = tmp.join("wrapper.o");
            let clang = std::env::var("KODE_CLANG").unwrap_or_else(|_| "clang".to_string());
            let mut cmd = std::process::Command::new(&clang);
            cmd.arg("-c")
                .arg(&cpath)
                .arg("-o")
                .arg(&opath)
                .arg(format!("--target={}", target.triple))
                .arg("-O2");
            let status = cmd.status().map_err(|e| format!("cannot run clang: {e}"))?;
            if !status.success() {
                let _ = std::fs::remove_dir_all(&tmp);
                return Err("clang failed to compile the C struct wrapper".to_string());
            }
            let bytes =
                std::fs::read(&opath).map_err(|e| format!("cannot read wrapper object: {e}"))?;
            objects.push(bytes);
            let _ = std::fs::remove_dir_all(&tmp);
        }
        return Ok(objects);
    }
    if crate::incremental::function_cache_possible(opts, target) {
        match crate::incremental::objects_incremental(opts, &mir, mode, opt_flag, target) {
            Ok(objects) if !objects.is_empty() => return Ok(objects),
            Ok(_) => {}
            Err(e) => {
                if std::env::var_os("KODE_INCREMENTAL_DEBUG").is_some() {
                    eprintln!("kode: incremental object cache fallback: {e}");
                }
            }
        }
    }
    Ok(vec![llvm_object_for_mir(
        opts, f, &mir, mode, opt_flag, target,
    )?])
}

fn llvm_object_for_mir(
    opts: &Options,
    f: &Front,
    mir: &kode_mir::ir::MirProgram,
    _mode: Mode,
    opt_flag: &str,
    target: &kode_target::TargetSpec,
) -> Result<Vec<u8>, String> {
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
    llvm_object(mir, opt_flag, target, debug, &file, &dir)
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
fn mir_has_struct_extern(mir: &kode_mir::ir::MirProgram) -> bool {
    mir.externs.iter().any(|e| {
        matches!(e.ret, kode_mir::ir::Ty::CStruct(_))
            || e.params
                .iter()
                .any(|t| matches!(t, kode_mir::ir::Ty::CStruct(_)))
    })
}

fn c_type_for_field(kind: kode_mir::ir::CFieldKind) -> &'static str {
    use kode_mir::ir::CFieldKind::*;
    match kind {
        U8 => "unsigned char",
        I8 => "signed char",
        U16 => "unsigned short",
        I16 => "short",
        U32 => "unsigned int",
        I32 => "int",
        U64 => "unsigned long long",
        I64 => "long long",
        Bool => "_Bool",
        F32 => "float",
        F64 => "double",
        Ptr => "void *",
        CStruct(_) => "struct FWD",
    }
}

fn generate_wrapper_c(mir: &kode_mir::ir::MirProgram) -> Option<String> {
    if !mir_has_struct_extern(mir) {
        return None;
    }
    let mut out = String::new();
    // Struct definitions.
    for s in &mir.cstructs {
        out.push_str("typedef struct {\n");
        for field in &s.fields {
            let name = &field.name;
            let kind = field.kind;
            let ty = match kind {
                kode_mir::ir::CFieldKind::CStruct(i) => mir.cstructs[i].name.clone(),
                other => c_type_for_field(other).to_string(),
            };
            out.push_str(&format!("    {} {};\n", ty, name));
        }
        out.push_str(&format!("}} {};\n", s.name));
    }
    out.push('\n');
    // Original declarations.
    for e in &mir.externs {
        if !(matches!(e.ret, kode_mir::ir::Ty::CStruct(_))
            || e.params
                .iter()
                .any(|t| matches!(t, kode_mir::ir::Ty::CStruct(_))))
        {
            continue;
        }
        // declare original
        let ret_ty = match &e.ret {
            kode_mir::ir::Ty::CStruct(i) => mir.cstructs[*i].name.clone(),
            kode_mir::ir::Ty::Int => "long long".to_string(),
            kode_mir::ir::Ty::Float => "double".to_string(),
            kode_mir::ir::Ty::Bool => "_Bool".to_string(),
            kode_mir::ir::Ty::Ref => "void *".to_string(),
            kode_mir::ir::Ty::Unit => "void".to_string(),
        };
        let params: Vec<String> = e
            .params
            .iter()
            .map(|t| match t {
                kode_mir::ir::Ty::CStruct(i) => mir.cstructs[*i].name.clone(),
                kode_mir::ir::Ty::Int => "long long".to_string(),
                kode_mir::ir::Ty::Float => "double".to_string(),
                kode_mir::ir::Ty::Bool => "_Bool".to_string(),
                kode_mir::ir::Ty::Ref => "void *".to_string(),
                _ => "void".to_string(),
            })
            .collect();
        out.push_str(&format!("{} {}({});\n", ret_ty, e.name, params.join(", ")));
    }
    out.push('\n');
    // Wrappers.
    for e in &mir.externs {
        if !(matches!(e.ret, kode_mir::ir::Ty::CStruct(_))
            || e.params
                .iter()
                .any(|t| matches!(t, kode_mir::ir::Ty::CStruct(_))))
        {
            continue;
        }
        let ret_is_struct = matches!(e.ret, kode_mir::ir::Ty::CStruct(_));
        // wrapper return type
        if ret_is_struct {
            out.push_str("void ");
        } else {
            let rt = match &e.ret {
                kode_mir::ir::Ty::Int => "long long",
                kode_mir::ir::Ty::Float => "double",
                kode_mir::ir::Ty::Bool => "_Bool",
                kode_mir::ir::Ty::Ref => "void *",
                kode_mir::ir::Ty::Unit => "void",
                _ => "void",
            };
            out.push_str(rt);
            out.push(' ');
        }
        out.push_str(&format!("kode_wrap_{}(", e.name));
        // params
        let mut wparams: Vec<String> = Vec::new();
        if ret_is_struct {
            if let kode_mir::ir::Ty::CStruct(i) = e.ret {
                wparams.push(format!("{} * __ret", mir.cstructs[i].name));
            }
        }
        for (idx, t) in e.params.iter().enumerate() {
            match t {
                kode_mir::ir::Ty::CStruct(i) => {
                    wparams.push(format!("const {} * __a{}", mir.cstructs[*i].name, idx));
                }
                kode_mir::ir::Ty::Int => wparams.push(format!("long long __a{}", idx)),
                kode_mir::ir::Ty::Float => wparams.push(format!("double __a{}", idx)),
                kode_mir::ir::Ty::Bool => wparams.push(format!("_Bool __a{}", idx)),
                kode_mir::ir::Ty::Ref => wparams.push(format!("void * __a{}", idx)),
                _ => wparams.push(format!("void * __a{}", idx)),
            }
        }
        out.push_str(&wparams.join(", "));
        out.push_str(") {\n");
        // body
        // build argument list for original call
        let mut call_args: Vec<String> = Vec::new();
        for (idx, t) in e.params.iter().enumerate() {
            match t {
                kode_mir::ir::Ty::CStruct(_) => call_args.push(format!("*__a{}", idx)),
                _ => call_args.push(format!("__a{}", idx)),
            }
        }
        if ret_is_struct {
            out.push_str(&format!(
                "    *__ret = {}({});\n",
                e.name,
                call_args.join(", ")
            ));
        } else {
            out.push_str(&format!(
                "    return {}({});\n",
                e.name,
                call_args.join(", ")
            ));
        }
        out.push_str("}\n\n");
    }
    Some(out)
}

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

    // Nano (C11, zero Rust std), core, and networking, in the order the linker
    // tries them. A foreign target gets its pack's archives instead: the
    // embedded ones are for this machine.
    let mut libs = crate::target::runtime_archives(
        target,
        &[
            (Path::new("libkode_rt_core.a"), RUNTIME_CORE),
            (Path::new("libkode_rt_net.a"), RUNTIME_NET),
        ],
        dir,
    )?;
    if target.triple == kode_target::TargetSpec::host().triple
        && std::env::var_os("KODE_SANITIZE").is_none()
        && libs.len() == 2
    {
        let nano_path = dir.join("libkode_rt_nano.a");
        std::fs::write(&nano_path, crate::RUNTIME_NANO)
            .map_err(|e| format!("cannot write {}: {e}", nano_path.display()))?;
        libs.insert(0, nano_path);
    }
    Ok(libs)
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

    let attempts: Vec<Vec<&Path>> = if libs.len() == 3 {
        let nano_path = libs[0].as_path();
        let core_path = libs[1].as_path();
        let net_path = libs[2].as_path();
        vec![vec![nano_path], vec![core_path], vec![net_path, core_path]]
    } else {
        let core_path = libs[0].as_path();
        let net_path = libs[1].as_path();
        vec![vec![core_path], vec![net_path, core_path]]
    };

    // Smallest first: nano (C11, <= 50 KB) -> core -> core+net. Each retry only
    // happens when the linker says something is missing.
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

/// Link several object files against the runtime, smallest archive first.
pub(crate) fn link_objects_runtime(
    objects: &[Vec<u8>],
    output: &Path,
    libs: &[PathBuf],
    strip: bool,
    target: &kode_target::TargetSpec,
    extra_args: &[String],
    debug: bool,
) -> Result<(), String> {
    let refs: Vec<&[u8]> = objects.iter().map(|o| o.as_slice()).collect();
    if libs.len() < 2 {
        let librefs: Vec<&Path> = libs.iter().map(|p| p.as_path()).collect();
        return kode_link::link_objects_for_with(
            &refs, output, &librefs, strip, target, extra_args, debug,
        );
    }
    let attempts: Vec<Vec<&Path>> = if libs.len() == 3 {
        let nano_path = libs[0].as_path();
        let core_path = libs[1].as_path();
        let net_path = libs[2].as_path();
        vec![vec![nano_path], vec![core_path], vec![net_path, core_path]]
    } else {
        let core_path = libs[0].as_path();
        let net_path = libs[1].as_path();
        vec![vec![core_path], vec![net_path, core_path]]
    };
    let mut last_error: Option<String> = None;
    for attempt in &attempts {
        match kode_link::link_objects_for_with(
            &refs, output, attempt, strip, target, extra_args, debug,
        ) {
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

/// Link several objects, optionally save the executable in the cache, run it,
/// and clean up. Returns the program's exit code.
pub(crate) fn run_objects(
    objects: &[Vec<u8>],
    tag: &str,
    prog_args: &[String],
    target: &kode_target::TargetSpec,
    extra_args: &[String],
    debug: bool,
    cache_key: Option<&str>,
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
        .and_then(|libs| {
            link_objects_runtime(objects, &exe, &libs, false, target, extra_args, debug)
        })
        .and_then(|_| {
            if let Some(key) = cache_key {
                let _ = crate::incremental::save_cached_exe(key, &exe);
            }
            Command::new(&exe)
                .args(prog_args)
                .status()
                .map_err(|e| format!("cannot run the program: {e}"))
        });
    let _ = std::fs::remove_dir_all(&dir);
    Ok(result?.code().unwrap_or(1) as u8)
}

/// Like [`run_objects`], but capture the program's stdout and stderr. Used by
/// the test runner so a passing run can be replayed from the test cache.
pub(crate) fn run_objects_capture(
    objects: &[Vec<u8>],
    tag: &str,
    target: &kode_target::TargetSpec,
    extra_args: &[String],
    debug: bool,
) -> Result<(u8, Vec<u8>, Vec<u8>), String> {
    if target.wasm {
        return Err(
            "wasm32-wasi modules cannot be run directly; use `kode build --target wasm32-wasi` \
             and run the .wasm file with a WASI runtime"
                .into(),
        );
    }
    let dir = tmpdir::private_dir(tag)?;
    let exe = dir.join("program");
    let result = runtime_libs(&dir, target).and_then(|libs| {
        link_objects_runtime(objects, &exe, &libs, false, target, extra_args, debug)?;
        Command::new(&exe)
            .output()
            .map_err(|e| format!("cannot run the program: {e}"))
    });
    let _ = std::fs::remove_dir_all(&dir);
    let out = result?;
    Ok((out.status.code().unwrap_or(1) as u8, out.stdout, out.stderr))
}
