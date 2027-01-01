//! Conformance of the shipped compiler (LLVM is the only backend).
//!
//! Every program is built through the real `kode` binary and run with
//! `KODE_LEAK_CHECK=1` under a timeout: run-pass programs must match their
//! checked-in `.out`, examples must run, and compile-fail programs must report
//! the code in their `.err` file. The backend flag is covered too: `--backend=llvm`
//! is an accepted no-op and `--backend=cranelift` fails with a clear message
//! rather than silently choosing something else.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static NEXT_DIR_ID: AtomicUsize = AtomicUsize::new(0);

/// The compiler under test. `KODE_TEST_BIN` runs the suite through a packaged
/// SDK, which is how the shipped pipeline is checked: the installation's code
/// generator, LLVM, LLD and runtime, with `KODE_CLANG`/`KODE_CC` pointed at
/// nothing so a silent fall back to a system tool fails loudly instead.
fn bin() -> String {
    std::env::var("KODE_TEST_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_kode").to_string())
}
const TIMEOUT: Duration = Duration::from_secs(30);

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

/// Can the compiler under test lower IR at all?
///
/// A source checkout needs `clang` on PATH, and these tests skip when it is
/// absent. A packaged SDK carries its own code generator and linker, so its
/// availability does not depend on the host PATH — skipping a `KODE_TEST_BIN`
/// run because the *machine* has no clang would report a vacuous pass for the
/// very pipeline the run exists to check.
fn have_clang() -> bool {
    if std::env::var_os("KODE_TEST_BIN").is_some() {
        return true;
    }
    Command::new(
        std::env::var("KODE_CLANG")
            .or_else(|_| std::env::var("CLANG"))
            .unwrap_or_else(|_| "clang".into()),
    )
    .arg("--version")
    .output()
    .map(|o| o.status.success())
    .unwrap_or(false)
}

struct Ran {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run_with_timeout(exe: &Path, args: &[String], cwd: &Path) -> Ran {
    let mut child = Command::new(exe)
        .args(args)
        .current_dir(cwd)
        .env("KODE_LEAK_CHECK", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run the built program");
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match child.try_wait().expect("poll the program") {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("program {:?} did not finish within {TIMEOUT:?}", exe);
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    let out: Output = child.wait_with_output().expect("collect output");
    Ran {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn build(src: &Path, exe: &Path, extra: &[&str], tag: &str) -> Output {
    let mut cmd = Command::new(bin());
    cmd.arg("build")
        .arg(src)
        .arg("-o")
        .arg(exe)
        .args(extra)
        .current_dir(root());
    let out = cmd.output().expect("run kode");
    assert!(
        out.status.success(),
        "{tag}: build failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn compare(src: &Path, expected: Option<&str>, args: &[String]) {
    let name = src.file_stem().unwrap().to_string_lossy().replace('.', "_");
    let seq = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "kode-cli-conformance-{}-{seq}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let exe = dir.join("program");
    build(src, &exe, &[], &name);
    let r = run_with_timeout(&exe, args, &root());
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        r.code == Some(0),
        "{}: exit {:?}, stderr:\n{}",
        src.display(),
        r.code,
        r.stderr
    );
    // A program that writes to stderr names what it expects in `name.err`.
    // Everything else must keep stderr empty, so a leak message is a failure.
    match std::fs::read_to_string(src.with_extension("err")) {
        Ok(want) => assert_eq!(
            r.stderr,
            want,
            "{}: stderr does not match the checked-in .err file",
            src.display()
        ),
        Err(_) => assert!(
            r.stderr.trim().is_empty(),
            "{}: leaked or reported a runtime problem:\n{}",
            src.display(),
            r.stderr
        ),
    }
    if let Some(want) = expected {
        assert_eq!(
            r.stdout.trim_end(),
            want.trim_end(),
            "{}: output does not match the checked-in .out file",
            src.display()
        );
    }
}

/// A test that only runs on one family of systems says so on its first line:
/// `// skip-os: windows` or `// skip-os: unix`. This is the same marker the older
/// conformance harness uses, and it matters here because these programs are built
/// and run through the real compiler on every platform.
fn skipped_on_this_os(path: &Path) -> bool {
    let Ok(source) = std::fs::read_to_string(path) else {
        return false;
    };
    let Some(os) = source
        .lines()
        .next()
        .and_then(|l| l.strip_prefix("// skip-os: "))
    else {
        return false;
    };
    match os.trim() {
        "windows" => cfg!(windows),
        "unix" => !cfg!(windows),
        _ => false,
    }
}

fn run_pass() -> Vec<PathBuf> {
    let dir = root().join("tests/run-pass");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("tests/run-pass")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "kode"))
        .filter(|p| p.with_extension("out").is_file())
        .filter(|p| !skipped_on_this_os(p))
        .collect();
    files.sort();
    files
}

fn batch(name: &str, batch_index: usize) {
    if !have_clang() {
        eprintln!("skipping {name}: no clang on PATH");
        return;
    }
    let files = run_pass();
    // Three batches that together cover every file, however many there are.
    let count = files.len().div_ceil(3);
    let start = batch_index * count;
    let end = (start + count).min(files.len());
    assert!(
        start < files.len(),
        "batch {batch_index} has nothing to run ({} files)",
        files.len()
    );
    for src in &files[start..end] {
        let expected = std::fs::read_to_string(src.with_extension("out")).expect(".out file");
        compare(src, Some(&expected), &[]);
    }
}

#[test]
fn run_pass_matches_expected_output_1() {
    batch("run-pass 1", 0);
}

#[test]
fn run_pass_matches_expected_output_2() {
    batch("run-pass 2", 1);
}

#[test]
fn run_pass_matches_expected_output_3() {
    batch("run-pass 3", 2);
}

#[test]
fn examples_run() {
    if !have_clang() {
        eprintln!("skipping examples: no clang on PATH");
        return;
    }
    // Examples that are complete enough to have a checked-in expectation.
    let expected: &[(&str, &[&str], Option<&str>)] = &[
        (
            "apps/ledger",
            &["examples/data/ledger.csv"],
            Some(
                "entries: 8
flagged: 0
skipped: 0
trial balance:
  cash            1380.00
  hosting         270.00
  sales           -1650.00
debits 1920.00 / credits 1920.00
balanced",
            ),
        ),
        (
            "concurrency/worker",
            &[],
            Some(
                "#1 build: ok on attempt 1
#2 test: ok on attempt 2
#3 package: ok on attempt 3
#4 deploy: gave up after 3 attempts (attempt 3 was rejected)
4 jobs: 3 finished, 1 gave up",
            ),
        ),
    ];

    let plain = [
        "basics/bank",
        "data/config",
        "basics/fib",
        "basics/hello",
        "concurrency/pipeline",
        "data/report",
        "basics/tour",
    ];
    for name in plain {
        compare(&root().join(format!("examples/{name}.kode")), None, &[]);
    }

    for (name, args, want) in expected {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        compare(&root().join(format!("examples/{name}.kode")), *want, &args);
    }

    // wordcount reads the file named in its first argument.
    compare(
        &root().join("examples/data/wordcount.kode"),
        None,
        &["README.md".to_string()],
    );
}

/// The task tracker writes a JSON store, reads it back, finishes a task and
/// rejects an unknown id with a nonzero exit: the whole application, not a toy.
#[test]
fn example_tasks_persists_and_reports() {
    if !have_clang() {
        eprintln!("skipping tasks: no clang on PATH");
        return;
    }
    let dir = std::env::temp_dir().join(format!("kode-cli-tasks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let store = dir.join("tasks.json").display().to_string();
    let exe = dir.join("tasks");
    build(&root().join("examples/apps/tasks.kode"), &exe, &[], "tasks");

    let run = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        run_with_timeout(&exe, &args, &root())
    };

    let mut out = String::new();
    for args in [
        vec![store.as_str(), "add", "write the B9 report"],
        vec![store.as_str(), "add", "ship the release notes"],
        vec![store.as_str(), "list"],
        vec![store.as_str(), "done", "1"],
        vec![store.as_str(), "list"],
    ] {
        let r = run(&args);
        assert_eq!(r.code, Some(0), "{args:?} failed: {}", r.stderr);
        assert!(r.stderr.trim().is_empty(), "{args:?}: {}", r.stderr);
        out.push_str(&r.stdout);
    }
    assert_eq!(
        out.trim_end(),
        "added #1: write the B9 report
added #2: ship the release notes
1 [ ] write the B9 report
2 [ ] ship the release notes
2 tasks: 2 open, 0 done
done #1: write the B9 report
1 [x] write the B9 report
2 [ ] ship the release notes
2 tasks: 1 open, 1 done"
    );

    // The store is a plain JSON array, not an internal format: a person or
    // another tool can read it, and a second run of the program did.
    let stored = std::fs::read_to_string(&store).expect("store");
    assert!(stored.trim_start().starts_with('['), "got: {stored}");
    assert!(stored.contains("\"write the B9 report\""), "got: {stored}");
    assert!(stored.contains("\"done\":true"), "got: {stored}");

    // An unknown id is an error, not a panic or a silent no-op.
    let r = run(&[store.as_str(), "done", "99"]);
    assert_eq!(r.code, Some(1), "got: {}", r.stdout);
    assert!(r.stdout.contains("no task #99"), "got: {}", r.stdout);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn compile_fail_diagnostics_match_the_checked_in_codes() {
    // Mirrors `crates/kode-cli/tests/conformance.rs`: `check --strict` so that
    // warning-only fixtures (W codes) are rejected too.
    let dir = root().join("tests/compile-fail");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("tests/compile-fail")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "kode"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no compile-fail programs found");
    for src in files {
        let codes: Vec<String> = std::fs::read_to_string(src.with_extension("err"))
            .unwrap_or_else(|_| panic!("{}: missing .err file", src.display()))
            .split_whitespace()
            .map(str::to_string)
            .collect();
        assert!(!codes.is_empty(), "{}: empty .err file", src.display());
        let expected = codes.join(" ");
        let out = Command::new(bin())
            .args([
                "check",
                "--strict",
                "--format=json",
                &src.display().to_string(),
            ])
            .current_dir(root())
            .output()
            .expect("run kode");
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(
            !out.status.success(),
            "{}: expected {expected} but it compiled",
            src.display()
        );
        for code in &codes {
            assert!(
                stdout.contains(&format!("\"code\":\"{code}\"")),
                "{}: expected {expected}, got:\n{stdout}",
                src.display()
            );
        }
    }
}

#[test]
fn the_only_backend_is_llvm() {
    let exe = std::env::temp_dir().join(format!("kode-cli-backend-{}.exe", std::process::id()));
    // `--backend=llvm` is an accepted compatibility alias.
    build(
        &root().join("examples/basics/hello.kode"),
        &exe,
        &["--backend=llvm"],
        "llvm alias",
    );
    let out = Command::new(&exe)
        .env("KODE_LEAK_CHECK", "1")
        .output()
        .expect("run hello");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "hello world");
    let _ = std::fs::remove_file(&exe);

    // The removed backend is a clear error, not a fallback.
    let out = Command::new(bin())
        .args(["build", "examples/basics/hello.kode", "--backend=cranelift"])
        .current_dir(root())
        .output()
        .expect("run kode");
    assert_eq!(out.status.code(), Some(2));
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(
        text.contains("the Cranelift backend was removed"),
        "expected a clear removal message, got:\n{text}"
    );

    let out = Command::new(bin())
        .args(["build", "examples/basics/hello.kode", "--backend=wat"])
        .current_dir(root())
        .output()
        .expect("run kode");
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("LLVM is the only backend"),
        "expected the unknown-backend message"
    );
}

/// Without clang the compiler must stop with an actionable message, leave no
/// output behind, and still say which program is missing.
#[test]
fn a_missing_clang_is_actionable_and_leaves_no_artifact() {
    let exe = std::env::temp_dir().join(format!("kode-cli-clang-{}.exe", std::process::id()));
    let missing = "/nonexistent/kode-cli-test-clang";
    let out = Command::new(bin())
        .args([
            "build",
            "examples/basics/hello.kode",
            "-o",
            &exe.display().to_string(),
        ])
        .env("KODE_CLANG", missing)
        .current_dir(root())
        .output()
        .expect("run kode");
    assert_eq!(out.status.code(), Some(1));
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(
        text.contains("the LLVM backend needs") && text.contains(missing),
        "got:\n{text}"
    );
    assert!(!exe.exists(), "a failed build must not leave an output");
}

/// Build `src` with extra environment variables, without asserting success.
fn build_env(src: &Path, exe: &Path, envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(bin());
    cmd.arg("build")
        .arg(src)
        .arg("-o")
        .arg(exe)
        .current_dir(root());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("run kode")
}

/// A clang that exists but is not executable is a start failure, not bad IR.
#[cfg(unix)]
#[test]
fn a_clang_that_cannot_be_executed_is_actionable() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("kode-cli-noexec-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let program = dir.join("clang");
    std::fs::write(&program, "#!/bin/sh\nexit 0\n").expect("write clang");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o644))
        .expect("chmod clang");
    let exe = dir.join("hello");
    let out = build_env(
        &root().join("examples/basics/hello.kode"),
        &exe,
        &[("KODE_CLANG", &program.display().to_string())],
    );
    let text = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "got:\n{text}");
    assert!(
        text.contains("the LLVM backend needs") && text.contains("could not be run"),
        "expected a start failure, got:\n{text}"
    );
    assert!(!exe.exists(), "a failed build must not leave an output");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A missing linker driver is reported as missing, with the install hint.
#[test]
fn a_missing_linker_is_actionable() {
    let exe = std::env::temp_dir().join(format!("kode-cli-nolink-{}.exe", std::process::id()));
    let missing = "/nonexistent/kode-cli-test-linker";
    let out = build_env(
        &root().join("examples/basics/hello.kode"),
        &exe,
        &[("KODE_CC", missing)],
    );
    let text = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "got:\n{text}");
    assert!(
        text.contains("could not start the linker") && text.contains(missing),
        "expected a start failure, got:\n{text}"
    );
    assert!(!exe.exists(), "a failed build must not leave an output");
}

/// A linker that runs and fails is reported with its exit status.
#[cfg(unix)]
#[test]
fn a_failing_linker_is_reported() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("kode-cli-badlink-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let linker = dir.join("failing-linker");
    std::fs::write(&linker, "#!/bin/sh\nexit 7\n").expect("write linker");
    std::fs::set_permissions(&linker, std::fs::Permissions::from_mode(0o755))
        .expect("chmod linker");
    let exe = dir.join("hello");
    let out = build_env(
        &root().join("examples/basics/hello.kode"),
        &exe,
        &[("KODE_CC", &linker.display().to_string())],
    );
    let text = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "got:\n{text}");
    assert!(
        text.contains(&format!("the linker `{}` failed with", linker.display())),
        "expected the linker's exit status, got:\n{text}"
    );
    assert!(text.contains("exit status: 7"), "got:\n{text}");
    assert!(!exe.exists(), "a failed build must not leave an output");
    let _ = std::fs::remove_dir_all(&dir);
}
