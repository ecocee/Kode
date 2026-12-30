//! The `kode` command line tool.

mod args;
mod compile;
mod completions;
mod doc;
mod doctor;
mod driver;
mod explain;
mod fmt;
mod git_dep;
mod lsp;
mod manifest;
mod packages;
mod registry;
mod report;
mod resolve;
mod selfupdate;
mod source;
mod std_sources;
mod style;
mod target;
mod tmpdir;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use args::{Options, HELP};
use compile::{front_end, link_runtime, object_for, run_object, runtime_libs, target_for};
use kode_mir::Mode;
use kode_syntax::ast::Item;
use report::report;
use source::SourceMap;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Minimal C11 Tier-0 runtime for scalar/string programs (ADR 0071).
static RUNTIME_NANO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/libkode_rt_nano.a"));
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
    selfupdate::cleanup_old_exes();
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
        "self-update" => finish(selfupdate::run(&opts)),
        "completions" => finish(completions::run(&opts)),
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
        let linked = runtime_libs(&tmp, spec).and_then(|libs| {
            link_runtime(
                &object,
                &out,
                &libs,
                opts.release,
                spec,
                &link_args(opts),
                debug_requested(opts),
            )
        });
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
    run_object(
        &object,
        "run",
        &opts.program_args,
        target_for(opts)?,
        &link_args(opts),
        debug_requested(opts),
    )
}

/// Whether this invocation asked for DWARF line tables.
fn debug_requested(opts: &Options) -> bool {
    opts.debug || opts.debug_info
}

/// Extra linker arguments from `--link-lib` and `--link-search`.
fn link_args(opts: &Options) -> Vec<String> {
    let mut args = Vec::new();
    for dir in &opts.link_search {
        args.push(format!("-L{dir}"));
    }
    for lib in &opts.link_libs {
        args.push(format!("-l{lib}"));
    }
    args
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
        // Folder discovery runs only real test programs. A file with no
        // `test "..." { ... }` block is not one, so intentionally invalid
        // fixtures in the tree (`tests/compile-fail`, `selfhost/spec`
        // snippets, `tools/kode-codegen/test-profiles.kode`) are skipped
        // instead of failing the run. A file named on the command line is
        // never skipped, so its diagnostics stay visible.
        if !explicit_file && (!discovery_has_tests(file) || is_failing_fixture(file)) {
            continue;
        }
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
        let code = run_object(
            &object,
            &format!("test{n}"),
            &[],
            target_for(opts)?,
            &link_args(opts),
            debug_requested(opts),
        )?;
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

/// True when `file` contains a `test "..." { ... }` block at the start of a
/// line (the only thing `kode test` runs). Used by folder discovery so files
/// without any test block are not compiled by `kode test`.
fn discovery_has_tests(file: &Path) -> bool {
    let Ok(src) = std::fs::read_to_string(file) else {
        return true;
    };
    src.lines().any(|line| {
        let t = line.trim_start();
        t.starts_with("test ") || t.starts_with("test\"") || t.starts_with("test\t")
    })
}

/// `tests/kode-test/failing.kode` is the deliberate assertion-failure fixture
/// that conformance tests run by name. Folder discovery skips it so a bare
/// `kode test` exits 0 when the real test blocks pass.
fn is_failing_fixture(file: &Path) -> bool {
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let parent = file
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    name == "failing.kode" && parent == "kode-test"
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
