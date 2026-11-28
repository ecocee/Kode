//! The `kode` command line tool.

mod args;
mod doc;
mod doctor;
mod driver;
mod explain;
mod fmt;
mod lsp;
mod manifest;
mod packages;
mod report;
mod resolve;
mod source;
mod style;
mod target;
mod tmpdir;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use args::{Options, HELP};
use kode_mir::Mode;
use kode_sema::Checked;
use kode_syntax::ast::{Item, Program};
use report::report;
use source::SourceMap;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The runtime library, built by `build.rs` and embedded in this binary.
static RUNTIME_CORE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/libkode_rt_core.a"));
/// TLS, HTTP and PostgreSQL. Linked only when the generated IR calls into it.
static RUNTIME_NET: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/libkode_rt_net.a"));

/// Stack for the compiler thread.
///
/// Parsing, checking and lowering recurse over nested source, and the guard that
/// reports E0118 is reached deep enough that the 1 MB main thread Windows gives a
/// process is not enough: there, a 400-deep `if` chain crashed the compiler
/// instead of producing the diagnostic. Running every command on one predictable
/// stack means a program either compiles or gets the same error code everywhere.
const COMPILER_STACK: usize = 64 * 1024 * 1024;

fn main() -> ExitCode {
    let opts = match args::parse() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("kode: {e}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    match std::thread::Builder::new()
        .name("kode".into())
        .stack_size(COMPILER_STACK)
        .spawn(move || dispatch(opts))
    {
        Ok(handle) => handle.join().unwrap_or_else(|_| ExitCode::from(101)),
        Err(e) => {
            eprintln!("kode: cannot start the compiler thread: {e}");
            ExitCode::from(1)
        }
    }
}

fn dispatch(opts: Options) -> ExitCode {
    match opts.command.as_str() {
        "" | "help" => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        "version" => {
            println!("kode {VERSION}");
            ExitCode::SUCCESS
        }
        "doctor" => finish(doctor::run()),
        "target" => finish(target::run(&opts)),
        "doc" => finish(doc::run(&opts)),
        "lsp" => finish(lsp::serve()),
        "init" => finish(packages::init(&opts)),
        "new" => finish(packages::new_package(&opts)),
        "add" => finish(packages::add(&opts)),
        "remove" => finish(packages::remove(&opts)),
        "install" => finish(packages::install(&opts)),
        "run" | "build" | "check" | "tokens" | "ast" | "mir" | "test" | "fmt" | "explain" => {
            match run_command(&opts) {
                Ok(code) => ExitCode::from(code),
                Err(msg) => {
                    eprintln!("kode: {msg}");
                    ExitCode::from(1)
                }
            }
        }
        other => {
            eprintln!("kode: unknown command `{other}`\n\n{HELP}");
            ExitCode::from(2)
        }
    }
}

fn finish(result: Result<u8, String>) -> ExitCode {
    match result {
        Ok(code) => ExitCode::from(code),
        Err(msg) => {
            eprintln!("kode: {msg}");
            ExitCode::from(1)
        }
    }
}

struct Front {
    program: Program,
    checked: Checked,
    map: SourceMap,
}

/// Load, parse and check a program (and its imports). `Err` carries the exit code.
fn front_end(opts: &Options, file: &str) -> Result<Front, u8> {
    let loaded = match driver::load(Path::new(file)) {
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

fn object_for(opts: &Options, f: &Front, mode: Mode) -> Result<Vec<u8>, String> {
    let mut mir = kode_mir::lower(&f.program, &f.checked, &f.map, mode);
    // `--debug` skips the MIR optimizer but leaves clang at `-O2` (its documented
    // behaviour); `--opt=none` turns both off, so a measurement can run two
    // compilers that are both unoptimized.
    if !(opts.debug || opts.opt_none) {
        kode_mir::opt::optimize(&mut mir);
    }
    kode_mir::verify::verify(&mir).map_err(|e| format!("internal compiler error: {e}"))?;
    let target = target_for(opts)?;
    llvm_object(&mir, if opts.opt_none { "-O0" } else { "-O2" }, target)
}

/// Compile and link a three-line program through the real pipeline, into `dir`.
///
/// `kode doctor` calls this: a clang that answers `--version` but cannot produce a
/// usable object, or a runtime archive from a different ABI, is the failure mode
/// that matters, and only an actual compile notices it.
pub(crate) fn compile_smoke(dir: &Path) -> Result<(), String> {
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
    link_runtime(&object, &exe, &libs, false, spec)
}

/// The target this invocation builds for: `--target`, or the host.
///
/// An unsupported target is refused here, before any IR is written, so a
/// half-built binary for a platform Kode cannot link for never appears.
fn target_for(opts: &Options) -> Result<&'static kode_target::TargetSpec, String> {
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
    if spec.is_host() {
        return Ok(spec);
    }
    // Every foreign target reads as `Missing` to `kode-target`, which has no
    // filesystem; the installation on disk is what decides. Resolving this by
    // triple rather than by name is also what makes `kode target add linux-x64`
    // and `kode build --target linux-aarch64-musl` agree about the same pack.
    match target::pack_archive_dir(spec) {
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
) -> Result<Vec<u8>, String> {
    let ir = kode_llvm::emit_for(mir, target)?;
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

/// Write the embedded runtime library to `dir` and return its path.
/// `KODE_RT_LIB` can point at another runtime (for compiler development).
fn runtime_libs(dir: &Path, target: &kode_target::TargetSpec) -> Result<Vec<PathBuf>, String> {
    if let Ok(p) = std::env::var("KODE_RT_LIB") {
        return Ok(vec![PathBuf::from(p)]);
    }

    // Core plus networking, in the order the linker sees them. The third archive
    // this used to write was byte-for-byte the concatenation of these two, so a
    // program that needed both paid for the same code twice. A foreign target
    // gets its pack's archives instead: the embedded ones are for this machine.
    target::runtime_archives(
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
fn link_runtime(
    object: &[u8],
    output: &Path,
    libs: &[PathBuf],
    strip: bool,
    target: &kode_target::TargetSpec,
) -> Result<(), String> {
    let refs = link_with(libs);

    if refs.len() < 2 {
        return kode_link::link_for(object, output, &refs, strip, target);
    }

    // Smallest first: core alone is what keeps hello world at ~302 KB. Each retry
    // only happens when the linker says something is missing, and the last attempt
    // is core plus networking. The last error is the one reported: it is the
    // attempt that links everything, so it explains the failure, while the smaller
    // attempt only reports what it was missing.
    let mut last_error: Option<String> = None;

    for attempt in 1..=refs.len() {
        match kode_link::link_for(object, output, &refs[..attempt], strip, target) {
            Ok(()) => return Ok(()),
            Err(why) => last_error = Some(why),
        }
    }

    Err(format!(
        "could not link against the runtime in {} attempts (smallest first: {})",
        refs.len(),
        last_error.unwrap_or_default()
    ))
}

fn link_with(libs: &[PathBuf]) -> Vec<&Path> {
    libs.iter().map(|p| p.as_path()).collect()
}

/// Link into a temporary folder, run with the program arguments, clean up.
/// Returns the program's exit code.
fn run_object(
    object: &[u8],
    tag: &str,
    prog_args: &[String],
    target: &kode_target::TargetSpec,
) -> Result<u8, String> {
    let dir = tmpdir::private_dir(tag)?;
    let exe = dir.join("program");
    let result = runtime_libs(&dir, target)
        .and_then(|libs| link_runtime(object, &exe, &libs, false, target))
        .and_then(|_| {
            Command::new(&exe)
                .args(prog_args)
                .status()
                .map_err(|e| format!("cannot run the program: {e}"))
        });
    let _ = std::fs::remove_dir_all(&dir);
    Ok(result?.code().unwrap_or(1) as u8)
}

fn run_command(opts: &Options) -> Result<u8, String> {
    match opts.command.as_str() {
        "explain" => return explain_command(opts),
        "fmt" => return fmt_command(opts),
        "test" => return test_command(opts),
        _ => {}
    }

    let file = opts
        .file()
        .ok_or_else(|| format!("`kode {}` needs a file name", opts.command))?;

    if opts.command == "tokens" || opts.command == "ast" {
        let src = std::fs::read_to_string(file).map_err(|e| format!("cannot read {file}: {e}"))?;
        let mut map = SourceMap::default();
        map.add(file.to_string(), src.clone());
        if opts.command == "tokens" {
            return match kode_syntax::lexer::lex(&src) {
                Ok(tokens) => {
                    print!(
                        "{}",
                        if opts.json {
                            kode_syntax::dump::tokens_json(&src, &tokens)
                        } else {
                            kode_syntax::dump::tokens_text(&src, &tokens)
                        }
                    );
                    Ok(0)
                }
                Err(errs) => {
                    report(opts.json, &map, &errs);
                    Ok(1)
                }
            };
        }
        return match kode_syntax::parse_source(&src) {
            Ok(p) => {
                print!(
                    "{}",
                    if opts.json {
                        kode_syntax::dump::ast_json(&p)
                    } else {
                        kode_syntax::dump::ast_text(&p)
                    }
                );
                Ok(0)
            }
            Err(errs) => {
                report(opts.json, &map, &errs);
                Ok(1)
            }
        };
    }

    let started = std::time::Instant::now();
    let front = match front_end(opts, file) {
        Ok(f) => f,
        Err(code) => return Ok(code),
    };
    let elapsed = started.elapsed();
    if opts.command == "check" {
        if !opts.json {
            let on = style::on_stderr();
            eprintln!("{} {file} has no errors", style::green(on, "ok:"));
            eprintln!(
                "{}",
                style::dim(on, &format!("checked in {}", style::millis(elapsed)))
            );
        }
        return Ok(0);
    }
    if opts.command == "mir" {
        let mir = kode_mir::lower(&front.program, &front.checked, &front.map, Mode::Run);
        kode_mir::verify::verify(&mir).map_err(|e| format!("internal compiler error: {e}"))?;
        print!("{}", kode_mir::dump::dump(&mir));
        return Ok(0);
    }

    let object = object_for(opts, &front, Mode::Run)?;
    if opts.command == "build" {
        let out = match &opts.output {
            Some(o) => PathBuf::from(o),
            None => PathBuf::from(
                Path::new(file)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "a".to_string()),
            ),
        };
        let tmp = tmpdir::private_dir("build")?;
        let spec = target_for(opts)?;
        let linked = runtime_libs(&tmp, spec)
            .and_then(|libs| link_runtime(&object, &out, &libs, opts.release, spec));
        let _ = std::fs::remove_dir_all(&tmp);
        linked?;
        let on = style::on_stderr();
        eprintln!("{} {}", style::green(on, "built"), out.display());
        eprintln!(
            "{}",
            style::dim(
                on,
                &format!("linked in {}", style::millis(started.elapsed()))
            )
        );
        return Ok(0);
    }
    run_object(&object, "run", &opts.program_args, target_for(opts)?)
}

// ---- kode test ---------------------------------------------------------

fn test_command(opts: &Options) -> Result<u8, String> {
    let paths: Vec<String> = if opts.files.is_empty() {
        vec![".".into()]
    } else {
        opts.files.clone()
    };
    let explicit_file = paths.len() == 1 && Path::new(&paths[0]).is_file();
    let files = collect_kode_files(&paths)?;
    let multi = files.len() > 1;
    let mut failed = false;
    let mut ran = 0;

    for (n, file) in files.iter().enumerate() {
        let file_s = file.display().to_string();
        let front = match front_end(opts, &file_s) {
            Ok(f) => f,
            Err(_) => {
                failed = true;
                continue;
            }
        };
        if !front
            .program
            .items
            .iter()
            .any(|i| matches!(i, Item::Test(_)))
        {
            if explicit_file {
                eprintln!("kode: no `test` blocks in {file_s}");
            }
            continue;
        }
        if multi {
            println!("== {file_s}");
        }
        ran += 1;
        let object = object_for(opts, &front, Mode::Test)?;
        let code = run_object(&object, &format!("test{n}"), &[], target_for(opts)?)?;
        if code != 0 {
            failed = true;
        }
    }
    if ran == 0 && !explicit_file {
        eprintln!("kode: no `test` blocks found");
    }
    Ok(u8::from(failed))
}

// ---- kode fmt ----------------------------------------------------------

fn fmt_command(opts: &Options) -> Result<u8, String> {
    if opts.files.is_empty() {
        return Err("`kode fmt` needs a file or folder".into());
    }
    let mut changed = 0;
    for file in collect_kode_files(&opts.files)? {
        let src = std::fs::read_to_string(&file)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let out = fmt::format_source(&src);
        if out != src {
            changed += 1;
            if opts.check {
                println!("would reformat {}", file.display());
            } else {
                std::fs::write(&file, out)
                    .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
                println!("formatted {}", file.display());
            }
        }
    }
    Ok(u8::from(opts.check && changed > 0))
}

// ---- kode explain ------------------------------------------------------

fn explain_command(opts: &Options) -> Result<u8, String> {
    let code = opts
        .file()
        .ok_or("`kode explain` needs an error code, for example `kode explain E0201`")?;
    match explain::explain(code) {
        Some(text) => {
            print!("{text}");
            Ok(0)
        }
        None => Err(format!("unknown error code `{code}`")),
    }
}

/// Files given on the command line, plus every `.kode` file inside given folders.
fn collect_kode_files(paths: &[String]) -> Result<Vec<PathBuf>, String> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        entries.sort();
        for p in entries {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if p.is_dir() {
                if name != "target" && !name.starts_with('.') {
                    walk(&p, out)?;
                }
            } else if p.extension().map(|e| e == "kode").unwrap_or(false) {
                out.push(p);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    for p in paths {
        let path = Path::new(p);
        if path.is_dir() {
            walk(path, &mut out)?;
        } else if path.is_file() {
            out.push(path.to_path_buf());
        } else {
            return Err(format!("cannot find {p}"));
        }
    }
    Ok(out)
}
