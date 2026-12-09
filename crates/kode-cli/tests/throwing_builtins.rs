//! Every builtin that can raise must raise into a `catch`.
//!
//! A throwing runtime function whose row in `kode_sema::std_fns` does not say
//! `throws` has no landing pad at the call site: the error unwinds into a frame
//! that is already gone and the program dies with SIGSEGV instead of reporting.
//! That is how `chr` behaved before ADR 0048. This test walks the table, calls
//! every throwing builtin with arguments that must fail, and requires the error
//! to be caught. A row that starts throwing without a case here fails the
//! accounting test, and so does a case whose row no longer throws, so the table
//! cannot drift away from the compiler.

use kode_sema::std_fns::STD;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(30);

/// One call that must raise: `setup` binds whatever `call` needs.
struct Case {
    /// The row in `STD` this proves.
    builtin: &'static str,
    /// Statements before the `try`, or an empty string.
    setup: &'static str,
    /// The call whose error must be caught.
    call: &'static str,
}

/// Builtins that can only fail on a live server or on a `Json` value deeper than
/// `json_parse` will build. Each carries the reason it cannot be provoked here;
/// the accounting test requires every throwing row to be either a case or a
/// reasoned entry in this list.
const NOT_PROBED: &[(&str, &str)] = &[
    (
        "encode",
        "only fails when encoding a Json value nested past the depth limit, which json_parse will not build",
    ),
    (
        "json_encode",
        "same depth limit as `encode`: a Json value from json_parse cannot trigger it",
    ),
    (
        "json",
        "a method on Request, which only exists inside a handler; there is no constructor to call with a bad body",
    ),
    (
        "response_json",
        "encodes its argument, so it carries the same depth limit as `encode`",
    ),
];

const CASES: &[Case] = &[
    Case {
        builtin: "read_file",
        setup: "",
        call: r#"read_file("/kode-no-such-file")"#,
    },
    Case {
        builtin: "write_file",
        setup: "",
        call: r#"write_file("/kode-no-such-dir/x", "y")"#,
    },
    Case {
        builtin: "read_dir",
        setup: "",
        call: r#"read_dir("/kode-no-such-dir")"#,
    },
    Case {
        builtin: "chr",
        setup: "",
        call: "chr(-1)",
    },
    Case {
        builtin: "exec",
        setup: "",
        call: r#"exec("/kode-no-such-program", [], "")"#,
    },
    Case {
        builtin: "slice",
        setup: "",
        call: r#""abc".slice(1, 99)"#,
    },
    Case {
        builtin: "to_int",
        setup: "",
        call: r#""x".to_int()"#,
    },
    Case {
        builtin: "to_float",
        setup: "",
        call: r#""x".to_float()"#,
    },
    Case {
        builtin: "char_at",
        setup: "",
        call: r#""abc".char_at(99)"#,
    },
    Case {
        builtin: "insert",
        setup: "xs: [int] = [1]",
        call: "xs.insert(5, 2)",
    },
    Case {
        builtin: "remove_at",
        setup: "xs: [int] = [1]",
        call: "xs.remove_at(5)",
    },
    Case {
        builtin: "first",
        setup: "xs: [int] = []",
        call: "xs.first()",
    },
    Case {
        builtin: "last",
        setup: "xs: [int] = []",
        call: "xs.last()",
    },
    Case {
        builtin: "json_parse",
        setup: "",
        call: r#"json_parse("{")"#,
    },
    Case {
        builtin: "as_bool",
        setup: r#"j = json_parse("1")"#,
        call: "j.as_bool()",
    },
    Case {
        builtin: "as_int",
        setup: r#"j = json_parse("true")"#,
        call: "j.as_int()",
    },
    Case {
        builtin: "as_float",
        setup: r#"j = json_parse("true")"#,
        call: "j.as_float()",
    },
    Case {
        builtin: "as_string",
        setup: r#"j = json_parse("1")"#,
        call: "j.as_string()",
    },
    Case {
        builtin: "as_list",
        setup: r#"j = json_parse("1")"#,
        call: "j.as_list()",
    },
    Case {
        builtin: "as_map",
        setup: r#"j = json_parse("1")"#,
        call: "j.as_map()",
    },
    Case {
        builtin: "len",
        setup: r#"j = json_parse("true")"#,
        call: "j.len()",
    },
    Case {
        builtin: "has",
        setup: r#"j = json_parse("1")"#,
        call: r#"j.has("k")"#,
    },
    // The three network entry points point at closed loopback, so they fail fast
    // with a refused connection instead of reaching a network.
    Case {
        builtin: "http_get",
        setup: "",
        call: r#"http_get("http://127.0.0.1:1/")"#,
    },
    Case {
        builtin: "http_post",
        setup: "",
        call: r#"http_post("http://127.0.0.1:1/", "body", "text/plain")"#,
    },
    Case {
        builtin: "http_request",
        setup: "",
        call: r#"http_request("GET", "http://127.0.0.1:1/", {}, "")"#,
    },
    // The Postgres entry points need no server: a closed port refuses the
    // connection, and handle 0 is never a live connection.
    Case {
        builtin: "pg_connect",
        setup: "",
        call: r#"pg_connect("postgres://127.0.0.1:1/x")"#,
    },
    Case {
        builtin: "pg_exec",
        setup: "",
        call: r#"pg_exec(0, "select 1")"#,
    },
    Case {
        builtin: "pg_query",
        setup: "",
        call: r#"pg_query(0, "select 1", [])"#,
    },
    Case {
        builtin: "pg_pool",
        setup: "",
        call: r#"pg_pool("postgres://127.0.0.1:1/x", 1, 1, 1)"#,
    },
    Case {
        builtin: "pg_pool_connect",
        setup: "",
        call: "pg_pool_connect(0)",
    },
    Case {
        builtin: "pg_pool_exec",
        setup: "",
        call: r#"pg_pool_exec(0, "select 1")"#,
    },
    Case {
        builtin: "pg_pool_query",
        setup: "",
        call: r#"pg_pool_query(0, "select 1", [])"#,
    },
];

fn bin() -> String {
    std::env::var("KODE_TEST_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_kode").to_string())
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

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

fn run_with_timeout(exe: &Path) -> Output {
    let mut child = Command::new(exe)
        .current_dir(root())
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
    child.wait_with_output().expect("collect output")
}

/// The two tables must line up with the compiler's: one case per throwing row,
/// no case for a row that stopped throwing, and no duplicate in either list.
#[test]
fn every_throwing_row_is_accounted_for() {
    let mut throwing: BTreeSet<&str> = BTreeSet::new();
    for row in STD.iter().filter(|r| r.throws) {
        assert!(
            throwing.insert(row.name),
            "two throwing rows are named `{}`; key this table by symbol instead",
            row.name
        );
    }
    let mut accounted: BTreeSet<&str> = BTreeSet::new();
    for case in CASES {
        assert!(
            accounted.insert(case.builtin),
            "`{}` has more than one case",
            case.builtin
        );
    }
    for (name, why) in NOT_PROBED {
        assert!(!why.is_empty(), "`{name}` needs a reason it is not probed");
        assert!(accounted.insert(name), "`{name}` is listed more than once");
    }
    let missing: Vec<&str> = throwing.difference(&accounted).copied().collect();
    assert!(
        missing.is_empty(),
        "these builtins throw but no case calls them: {missing:?}"
    );
    let stale: Vec<&str> = accounted.difference(&throwing).copied().collect();
    assert!(
        stale.is_empty(),
        "these are not throwing builtins any more: {stale:?}"
    );
}

/// Each case is its own program: a missing `throws` flag kills the process with
/// a signal, and a separate run names the builtin that did it.
#[test]
fn every_throwing_builtin_is_caught() {
    if !have_clang() {
        eprintln!("skipping every_throwing_builtin_is_caught: no clang on PATH");
        return;
    }
    for case in CASES {
        let name = case.builtin;
        let dir = std::env::temp_dir().join(format!(
            "kode-throwing-builtin-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let src = dir.join("case.kode");
        let program = format!(
            "{setup}\ntry {{\n    {call}\n    print(\"no error\")\n}} catch e {{\n    print(\"caught\")\n}}\n",
            setup = case.setup,
            call = case.call
        );
        std::fs::write(&src, &program).expect("write the program");
        let exe = dir.join("program");
        let built = Command::new(bin())
            .arg("build")
            .arg(&src)
            .arg("-o")
            .arg(&exe)
            .current_dir(root())
            .output()
            .expect("run kode build");
        assert!(
            built.status.success(),
            "{name}: `{}` does not compile:\n{}{}",
            case.call,
            String::from_utf8_lossy(&built.stdout),
            String::from_utf8_lossy(&built.stderr)
        );
        let ran = run_with_timeout(&exe);
        let _ = std::fs::remove_dir_all(&dir);
        let stdout = String::from_utf8_lossy(&ran.stdout);
        let stderr = String::from_utf8_lossy(&ran.stderr);
        assert_eq!(
            ran.status.code(),
            Some(0),
            "{name}: `{}` was not caught (exit {:?}). A throw from a call site \
             that does not expect one is a segfault, so check the `throws` flag \
             in kode-sema/src/std_fns.rs.\nprogram:\n{program}\nstderr:\n{stderr}",
            case.call,
            ran.status.code()
        );
        assert_eq!(
            stdout.trim(),
            "caught",
            "{name}: `{}` did not raise\nprogram:\n{program}\nstdout:\n{stdout}",
            case.call
        );
        assert!(
            stderr.trim().is_empty(),
            "{name}: the error path reported something on stderr:\n{stderr}"
        );
    }
}
