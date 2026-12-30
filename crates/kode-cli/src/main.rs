//! The `kode` command line tool.

mod args;
mod cache;
mod compile;
mod completions;
mod doc;
mod doctor;
mod driver;
mod explain;
mod fmt;
mod git_dep;
mod incremental;
mod inspect;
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
use compile::{
    front_end, link_objects_runtime, object_for, objects_for, run_object, run_objects,
    run_objects_capture, runtime_libs, target_for,
};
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
        "cache" => finish(cache::run(&opts)),
        "show" => finish(inspect::show(&opts)),
        "lint" => finish(inspect::lint(&opts)),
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

    if opts.command == "check" {
        return incremental::check_command(opts, file);
    }

    let started = std::time::Instant::now();
    if opts.command == "mir" {
        let front = match front_end(opts, file) {
            Ok(f) => f,
            Err(code) => return Ok(code),
        };
        let mir = kode_mir::lower(&front.program, &front.checked, &front.map, Mode::Run);
        kode_mir::verify::verify(&mir).map_err(|e| format!("internal compiler error: {e}"))?;
        print!("{}", kode_mir::dump::dump(&mir));
        return Ok(0);
    }

    let spec = target_for(opts)?;
    if opts.command == "run" && spec.wasm {
        return Err(
            "wasm32-wasi modules cannot be run directly; use `kode build --target wasm32-wasi` \
             and run the .wasm file with a WASI runtime"
                .into(),
        );
    }
    let extra_args = link_args(opts);
    let debug = debug_requested(opts);
    let cache_artifacts = incremental::artifact_cache_enabled(opts);

    // Warm artifact: the module graph and options match a cached executable.
    if cache_artifacts {
        if let Some(gh) = incremental::valid_graph_hash(file, opts) {
            let key = incremental::exe_key_for(opts, &gh, Mode::Run, spec);
            if incremental::cached_exe_path(&key).is_some() {
                if opts.command == "build" {
                    let out = output_path(opts, file);
                    incremental::copy_cached_exe(&key, &out)?;
                    if opts.self_profile {
                        let on = style::on_stderr();
                        eprintln!(
                            "{}",
                            style::dim(
                                on,
                                &format!(
                                    "profile: exe_cache={} total={}",
                                    style::millis(started.elapsed()),
                                    style::millis(started.elapsed())
                                )
                            )
                        );
                    }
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
                if opts.self_profile {
                    let on = style::on_stderr();
                    eprintln!(
                        "{}",
                        style::dim(
                            on,
                            &format!("profile: exe_cache={}", style::millis(started.elapsed()))
                        )
                    );
                }
                return incremental::run_cached_exe(&key, &opts.program_args);
            }
        }
    }

    let t_front_start = std::time::Instant::now();
    let front = match front_end(opts, file) {
        Ok(f) => f,
        Err(code) => return Ok(code),
    };
    let t_front = t_front_start.elapsed();
    let t_codegen_start = std::time::Instant::now();
    let objects = objects_for(opts, &front, Mode::Run)?;
    let t_codegen = t_codegen_start.elapsed();
    if opts.command == "build" {
        cache::maybe_auto_prune();
        let t_link_start = std::time::Instant::now();
        let out = output_path(opts, file);
        let tmp = tmpdir::private_dir("build")?;
        let linked = runtime_libs(&tmp, spec).and_then(|libs| {
            link_objects_runtime(
                &objects,
                &out,
                &libs,
                opts.release,
                spec,
                &extra_args,
                debug,
            )
        });
        let _ = std::fs::remove_dir_all(&tmp);
        linked?;
        let t_link = t_link_start.elapsed();
        if cache_artifacts {
            let key = incremental::exe_key_for(opts, &front.graph_hash, Mode::Run, spec);
            let _ = incremental::save_cached_exe(&key, &out);
        }
        if opts.self_profile {
            let on = style::on_stderr();
            eprintln!(
                "{}",
                style::dim(
                    on,
                    &format!(
                        "profile: front_end={} codegen={} link={} total={}",
                        style::millis(t_front),
                        style::millis(t_codegen),
                        style::millis(t_link),
                        style::millis(started.elapsed())
                    )
                )
            );
        }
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
    if opts.self_profile {
        let on = style::on_stderr();
        eprintln!(
            "{}",
            style::dim(
                on,
                &format!(
                    "profile: front_end={} codegen={} compile_total={}",
                    style::millis(t_front),
                    style::millis(t_codegen),
                    style::millis(started.elapsed())
                )
            )
        );
    }
    let cache_key = if cache_artifacts {
        Some(incremental::exe_key_for(
            opts,
            &front.graph_hash,
            Mode::Run,
            spec,
        ))
    } else {
        None
    };
    run_objects(
        &objects,
        "run",
        &opts.program_args,
        spec,
        &extra_args,
        debug,
        cache_key.as_deref(),
    )
}

fn output_path(opts: &Options, file: &str) -> PathBuf {
    match &opts.output {
        Some(o) => PathBuf::from(o),
        None => PathBuf::from(
            Path::new(file)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "a".to_string()),
        ),
    }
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

fn last_test_report_path() -> Option<PathBuf> {
    Some(incremental::cache_root()?.join("last_test_run.txt"))
}

struct TestRecord {
    file: String,
    elapsed_ms: f64,
    passed: bool,
}

fn save_last_test_report(records: &[TestRecord]) {
    let Some(path) = last_test_report_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut out = String::new();
    for r in records {
        let status = if r.passed { "pass" } else { "fail" };
        out.push_str(&format!("{status}\t{:.3}\t{}\n", r.elapsed_ms, r.file));
    }
    let _ = std::fs::write(path, out);
}

fn load_last_test_report() -> Option<Vec<TestRecord>> {
    let path = last_test_report_path()?;
    let text = std::fs::read_to_string(path).ok()?;
    let mut records = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(status), Some(ms), Some(file)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let elapsed_ms = ms.parse::<f64>().unwrap_or(0.0);
        records.push(TestRecord {
            file: file.to_string(),
            elapsed_ms,
            passed: status == "pass",
        });
    }
    Some(records)
}

fn print_slowest(records: &[TestRecord], n: usize) {
    if n == 0 || records.is_empty() {
        return;
    }
    let mut sorted: Vec<&TestRecord> = records.iter().collect();
    sorted.sort_by(|a, b| {
        b.elapsed_ms
            .partial_cmp(&a.elapsed_ms)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    eprintln!("slowest {} test(s):", n.min(sorted.len()));
    for r in sorted.into_iter().take(n) {
        let tag = if r.passed { "pass" } else { "FAIL" };
        eprintln!("  {:>8.2} ms  [{tag}] {}", r.elapsed_ms, r.file);
    }
}

fn test_command(opts: &Options) -> Result<u8, String> {
    if opts.last {
        let Some(records) = load_last_test_report() else {
            return Err("no previous test run recorded".into());
        };
        let passed = records.iter().filter(|r| r.passed).count();
        let failed = records.len() - passed;
        println!(
            "last test run: {} total, {} passed, {} failed",
            records.len(),
            passed,
            failed
        );
        for r in records.iter().filter(|r| !r.passed) {
            println!("  FAIL {}", r.file);
        }
        if let Some(n) = opts.slowest {
            print_slowest(&records, n);
        }
        return Ok(u8::from(failed > 0));
    }

    if opts.list {
        let (filter, raw_paths): (Option<&str>, Vec<String>) =
            if opts.files.len() == 1 && !Path::new(&opts.files[0]).exists() {
                (Some(opts.files[0].as_str()), vec![".".into()])
            } else if opts.files.is_empty() {
                (None, vec![".".into()])
            } else {
                (None, opts.files.clone())
            };
        let all_files = collect_kode_files(&raw_paths)?;
        let test_files: Vec<PathBuf> = all_files
            .iter()
            .filter(|f| discovery_has_tests(f) && !is_failing_fixture(f))
            .cloned()
            .collect();
        if let Some(pat) = filter {
            if let Some(reaching) = inspect::tests_reaching(&all_files, pat) {
                for file in reaching {
                    if test_files.contains(&file) {
                        println!("{}", file.display());
                    }
                }
                return Ok(0);
            }
            for file in test_files {
                let matches_name = file.display().to_string().contains(pat);
                let matches_body = std::fs::read_to_string(&file)
                    .map(|s| s.contains(pat))
                    .unwrap_or(false);
                if matches_name || matches_body {
                    println!("{}", file.display());
                }
            }
        } else {
            for file in test_files {
                println!("{}", file.display());
            }
        }
        return Ok(0);
    }

    cache::maybe_auto_prune();

    if let Some(seed) = &opts.seed {
        std::env::set_var("KODE_PROP_SEED", seed);
    }
    if let Some(replay) = &opts.replay {
        std::env::set_var("KODE_PROP_REPLAY", replay);
    }
    if opts.deterministic_tasks {
        std::env::set_var("KODE_DETERMINISTIC_TASKS", "1");
    }

    let paths: Vec<String> = if opts.failed {
        let Some(records) = load_last_test_report() else {
            return Err("no previous test run recorded for `--failed`".into());
        };
        let failed_files: Vec<String> = records
            .into_iter()
            .filter(|r| !r.passed)
            .map(|r| r.file)
            .collect();
        if failed_files.is_empty() {
            println!("kode: no failed tests from last run");
            return Ok(0);
        }
        failed_files
    } else if opts.files.is_empty() {
        vec![".".into()]
    } else {
        opts.files.clone()
    };
    let explicit_file = opts.failed || (paths.len() == 1 && Path::new(&paths[0]).is_file());
    let files = collect_kode_files(&paths)?;
    let multi = files.len() > 1;
    let mut failed = false;
    let mut ran = 0;
    let mut records = Vec::new();
    let total_started = std::time::Instant::now();
    let cache_tests = incremental::artifact_cache_enabled(opts)
        && opts.seed.is_none()
        && opts.replay.is_none()
        && !opts.deterministic_tasks;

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
        let spec = target_for(opts)?;
        let file_started = std::time::Instant::now();

        // Replay a passing test run when this file's whole graph and options
        // are byte-for-byte unchanged.
        if cache_tests {
            if let Some(gh) = incremental::valid_graph_hash(&file_s, opts) {
                let key = incremental::exe_key_for(opts, &gh, Mode::Test, spec);
                if let Some((out, err)) = incremental::load_test_result(&key) {
                    if multi {
                        println!("== {file_s}");
                    }
                    let _ = std::io::Write::write_all(&mut std::io::stdout(), &out);
                    let _ = std::io::Write::write_all(&mut std::io::stderr(), &err);
                    ran += 1;
                    records.push(TestRecord {
                        file: file_s,
                        elapsed_ms: file_started.elapsed().as_secs_f64() * 1000.0,
                        passed: true,
                    });
                    continue;
                }
            }
        }

        let front = match front_end(opts, &file_s) {
            Ok(f) => f,
            Err(_) => {
                failed = true;
                records.push(TestRecord {
                    file: file_s,
                    elapsed_ms: file_started.elapsed().as_secs_f64() * 1000.0,
                    passed: false,
                });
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
        let file_passed = if cache_tests {
            let objects = objects_for(opts, &front, Mode::Test)?;
            let (code, out, err) = run_objects_capture(
                &objects,
                &format!("test{n}"),
                spec,
                &link_args(opts),
                debug_requested(opts),
            )?;
            let _ = std::io::Write::write_all(&mut std::io::stdout(), &out);
            let _ = std::io::Write::write_all(&mut std::io::stderr(), &err);
            let key = incremental::exe_key_for(opts, &front.graph_hash, Mode::Test, spec);
            if code == 0 {
                incremental::store_test_result(&key, &out, &err);
                true
            } else {
                incremental::remove_test_result(&key);
                failed = true;
                false
            }
        } else {
            let object = object_for(opts, &front, Mode::Test)?;
            let code = run_object(
                &object,
                &format!("test{n}"),
                &[],
                spec,
                &link_args(opts),
                debug_requested(opts),
            )?;
            if code != 0 {
                failed = true;
                false
            } else {
                true
            }
        };
        records.push(TestRecord {
            file: file_s,
            elapsed_ms: file_started.elapsed().as_secs_f64() * 1000.0,
            passed: file_passed,
        });
    }
    if ran == 0 && !explicit_file {
        eprintln!("kode: no `test` blocks found");
    }
    if !records.is_empty() {
        save_last_test_report(&records);
    }
    if let Some(n) = opts.slowest {
        print_slowest(&records, n);
    }
    if opts.self_profile {
        let on = style::on_stderr();
        eprintln!(
            "{}",
            style::dim(
                on,
                &format!(
                    "profile: test_files={ran} total={}",
                    style::millis(total_started.elapsed())
                )
            )
        );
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
