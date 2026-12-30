//! Incremental cache correctness and invalidation tests.
//!
//! Each test uses its own cache folder and workspace, runs the real `kode`
//! binary, and checks both cold and warm paths. Timings are not asserted here;
//! the benchmark script measures those separately.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

fn workspace(tag: &str) -> (PathBuf, PathBuf) {
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let root =
        std::env::temp_dir().join(format!("kode-incremental-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("workspace");
    let cache = root.join(".cache");
    (root, cache)
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(path, text).expect("write");
}

fn kode(dir: &Path, cache: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kode"))
        .args(args)
        .current_dir(dir)
        .env("KODE_INCREMENTAL_CACHE", cache)
        .env_remove("KODE_INCREMENTAL_DEBUG")
        .env_remove("KODE_LLVM_KEEP_IR")
        .env_remove("KODE_LINK_MAP")
        .env_remove("KODE_SANITIZE")
        .env_remove("KODE_RT_LIB")
        .output()
        .expect("run kode")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn count_files(dir: &Path, ext: &str) -> usize {
    fn walk(d: &Path, ext: &str, n: &mut usize) {
        let Ok(rd) = std::fs::read_dir(d) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, ext, n);
            } else if p.extension().map(|e| e == ext).unwrap_or(false) {
                *n += 1;
            }
        }
    }
    let mut n = 0;
    walk(dir, ext, &mut n);
    n
}

#[test]
fn check_replays_and_invalidates_changed_bodies_and_interfaces() {
    let (dir, cache) = workspace("check");
    write(
        &dir.join("lib.kode"),
        "pub fn value() -> int {\n    return 1\n}\n",
    );
    write(
        &dir.join("main.kode"),
        "import \"./lib.kode\"\nprint(value())\n",
    );

    let o = kode(&dir, &cache, &["check", "--format=json", "main.kode"]);
    assert!(o.status.success(), "{}", stderr(&o));

    // Warm replay must produce the exact same empty JSON output.
    let warm = kode(&dir, &cache, &["check", "--format=json", "main.kode"]);
    assert!(warm.status.success(), "{}", stderr(&warm));
    assert_eq!(stdout(&warm), "");

    // A body error in an imported file invalidates only that file (the cached
    // diagnostic is replayed identically on the second run).
    write(
        &dir.join("lib.kode"),
        "pub fn value() -> int {\n    return \"bad\"\n}\n",
    );
    let bad = kode(&dir, &cache, &["check", "--format=json", "main.kode"]);
    assert!(!bad.status.success());
    let bad_json = stdout(&bad);
    assert!(bad_json.contains("E0310"), "{bad_json}");
    assert!(bad_json.contains("lib.kode"), "{bad_json}");
    let bad_warm = kode(&dir, &cache, &["check", "--format=json", "main.kode"]);
    assert!(!bad_warm.status.success());
    assert_eq!(stdout(&bad_warm), bad_json);

    // Fixing the body clears the cached error.
    write(
        &dir.join("lib.kode"),
        "pub fn value() -> int {\n    return 2\n}\n",
    );
    let fixed = kode(&dir, &cache, &["check", "--format=json", "main.kode"]);
    assert!(fixed.status.success(), "{}", stdout(&fixed));

    // A signature change changes the interface hash and must recheck the
    // unchanged caller so its type error appears.
    write(
        &dir.join("main.kode"),
        "import \"./lib.kode\"\nx: int = value()\nprint(x)\n",
    );
    let o = kode(&dir, &cache, &["check", "--format=json", "main.kode"]);
    assert!(o.status.success(), "{}", stdout(&o));
    write(
        &dir.join("lib.kode"),
        "pub fn value() -> string {\n    return \"two\"\n}\n",
    );
    let sig = kode(&dir, &cache, &["check", "--format=json", "main.kode"]);
    assert!(!sig.status.success());
    let sig_json = stdout(&sig);
    assert!(sig_json.contains("main.kode"), "{sig_json}");
    assert!(sig_json.contains("E0202"), "{sig_json}");
    let sig_warm = kode(&dir, &cache, &["check", "--format=json", "main.kode"]);
    assert!(!sig_warm.status.success());
    assert_eq!(stdout(&sig_warm), sig_json);

    // Restoring the interface and body returns to a clean cache state.
    write(
        &dir.join("lib.kode"),
        "pub fn value() -> int {\n    return 3\n}\n",
    );
    let clean = kode(&dir, &cache, &["check", "--format=json", "main.kode"]);
    assert!(clean.status.success(), "{}", stdout(&clean));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn build_reuses_function_objects_and_invalidates_on_clean_config_and_branches() {
    let (dir, cache) = workspace("build");
    write(
        &dir.join("lib.kode"),
        "pub fn one() -> int {\n    return 1\n}\n\npub fn two() -> int {\n    return 2\n}\n",
    );
    write(
        &dir.join("main.kode"),
        "import \"./lib.kode\"\nfn add(a: int, b: int) -> int => a + b\nf = |x: int| x * 2\nprint(one() + two())\nprint(add(f(3), 4))\n",
    );

    let o = kode(&dir, &cache, &["build", "main.kode", "-o", "prog"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let run = Command::new(dir.join("prog")).output().expect("run prog");
    assert_eq!(stdout(&run), "3\n10\n");

    let objects_cold = count_files(&cache.join("functions"), "o");
    assert!(
        objects_cold >= 1,
        "expected partial function objects, got {objects_cold}"
    );

    // Warm executable replay.
    let o = kode(&dir, &cache, &["build", "main.kode", "-o", "prog"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let run = Command::new(dir.join("prog")).output().expect("run prog");
    assert_eq!(stdout(&run), "3\n10\n");
    assert_eq!(count_files(&cache.join("functions"), "o"), objects_cold);

    // Change one body: only affected function objects are added and the built
    // executable shows the new value.
    write(
        &dir.join("lib.kode"),
        "pub fn one() -> int {\n    return 10\n}\n\npub fn two() -> int {\n    return 2\n}\n",
    );
    let o = kode(&dir, &cache, &["build", "main.kode", "-o", "prog"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let run = Command::new(dir.join("prog")).output().expect("run prog");
    assert_eq!(stdout(&run), "12\n10\n");
    let objects_after = count_files(&cache.join("functions"), "o");
    assert!(
        objects_after > objects_cold && objects_after <= objects_cold + 4,
        "expected only a few new objects: {objects_cold} -> {objects_after}"
    );

    // Configuration changes get different cache keys and still build correctly.
    let exes_before = count_files(&cache.join("exes"), "bin");
    let o = kode(
        &dir,
        &cache,
        &["build", "--opt=none", "main.kode", "-o", "prog"],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let run = Command::new(dir.join("prog")).output().expect("run prog");
    assert_eq!(stdout(&run), "12\n10\n");
    let o = kode(
        &dir,
        &cache,
        &["build", "--release", "main.kode", "-o", "prog"],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let run = Command::new(dir.join("prog")).output().expect("run prog");
    assert_eq!(stdout(&run), "12\n10\n");
    assert!(count_files(&cache.join("exes"), "bin") >= exes_before + 2);

    // Clean build: deleting the cache must rebuild from scratch.
    let _ = std::fs::remove_dir_all(&cache);
    let o = kode(&dir, &cache, &["build", "main.kode", "-o", "prog"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let run = Command::new(dir.join("prog")).output().expect("run prog");
    assert_eq!(stdout(&run), "12\n10\n");
    assert!(count_files(&cache.join("functions"), "o") > 0);

    // --no-cache builds correctly and does not create the cache folder.
    let nocache_dir = dir.join("nocache-cache");
    let o = kode(
        &dir,
        &nocache_dir,
        &["--no-cache", "build", "main.kode", "-o", "prog-nc"],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(!nocache_dir.exists());
    let run = Command::new(dir.join("prog-nc"))
        .output()
        .expect("run prog-nc");
    assert_eq!(stdout(&run), "12\n10\n");
    let _ = std::fs::remove_dir_all(&dir);

    // Branch changes: switching back and forth must show that branch's output.
    let (bdir, bcache) = workspace("branches");
    write(&bdir.join("main.kode"), "print(1)\n");
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&bdir)
            .output()
            .expect("run git");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Kode Test"]);
    git(&["add", "main.kode"]);
    git(&["commit", "-q", "-m", "one"]);
    git(&["branch", "-M", "main"]);

    let build_and_run = |cache: &Path| {
        let o = kode(&bdir, cache, &["build", "main.kode", "-o", "prog"]);
        assert!(o.status.success(), "{}", stderr(&o));
        stdout(&Command::new(bdir.join("prog")).output().expect("run prog"))
    };
    assert_eq!(build_and_run(&bcache), "1\n");
    git(&["checkout", "-q", "-b", "other"]);
    write(&bdir.join("main.kode"), "print(2)\n");
    git(&["add", "main.kode"]);
    git(&["commit", "-q", "-m", "two"]);
    assert_eq!(build_and_run(&bcache), "2\n");
    git(&["checkout", "-q", "main"]);
    assert_eq!(build_and_run(&bcache), "1\n");
    git(&["checkout", "-q", "other"]);
    assert_eq!(build_and_run(&bcache), "2\n");
    let _ = std::fs::remove_dir_all(&bdir);
}

#[test]
fn selective_test_cache_replays_only_passing_graphs() {
    let (dir, cache) = workspace("tests");
    write(
        &dir.join("lib.kode"),
        "pub fn value() -> int {\n    return 1\n}\n",
    );
    write(
        &dir.join("a_test.kode"),
        "import \"./lib.kode\"\ntest \"a\" {\n    print(\"A${value()}\")\n    assert(value() > 0)\n}\n",
    );
    write(
        &dir.join("b_test.kode"),
        "test \"b\" {\n    print(\"B\")\n    assert(1 == 1)\n}\n",
    );

    let o = kode(&dir, &cache, &["test", "."]);
    assert!(o.status.success(), "{}", stderr(&o));
    let cold = stdout(&o);
    assert!(cold.contains("A1"), "{cold}");
    assert!(cold.contains("B"), "{cold}");
    assert_eq!(count_files(&cache.join("tests"), "res"), 2);

    let warm = kode(&dir, &cache, &["test", "."]);
    assert!(warm.status.success(), "{}", stderr(&warm));
    assert_eq!(stdout(&warm), cold);

    // A library change invalidates only the test graph that imports it.
    write(
        &dir.join("lib.kode"),
        "pub fn value() -> int {\n    return 2\n}\n",
    );
    let changed = kode(&dir, &cache, &["test", "."]);
    assert!(changed.status.success(), "{}", stderr(&changed));
    let changed_out = stdout(&changed);
    assert!(changed_out.contains("A2"), "{changed_out}");
    assert!(changed_out.contains("B"), "{changed_out}");
    assert_ne!(changed_out, cold);

    // Failing runs are never cached, so a failing test stays failing.
    write(
        &dir.join("b_test.kode"),
        "test \"b\" {\n    print(\"Bbad\")\n    assert(1 == 2)\n}\n",
    );
    let failed = kode(&dir, &cache, &["test", "."]);
    assert!(!failed.status.success());
    assert!(stdout(&failed).contains("Bbad"), "{}", stdout(&failed));
    let failed_again = kode(&dir, &cache, &["test", "."]);
    assert!(!failed_again.status.success());
    assert!(
        stdout(&failed_again).contains("Bbad"),
        "{}",
        stdout(&failed_again)
    );

    // Fixing it makes the next run pass and caches the pass.
    write(
        &dir.join("b_test.kode"),
        "test \"b\" {\n    print(\"B\")\n    assert(1 == 1)\n}\n",
    );
    let fixed = kode(&dir, &cache, &["test", "."]);
    assert!(fixed.status.success(), "{}", stderr(&fixed));
    let fixed_warm = kode(&dir, &cache, &["test", "."]);
    assert!(fixed_warm.status.success(), "{}", stderr(&fixed_warm));
    assert_eq!(stdout(&fixed_warm), stdout(&fixed));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manifest_changes_invalidate_check_state() {
    let (dir, cache) = workspace("manifest");
    write(
        &dir.join("kode.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nroot = \"src\"\n",
    );
    write(&dir.join("src/main.kode"), "print(1)\n");
    let o = kode(&dir, &cache, &["check", "--format=json", "src/main.kode"]);
    assert!(o.status.success(), "{}", stderr(&o));
    write(
        &dir.join("kode.toml"),
        "[package]\nname = \"app\"\nversion = \"0.2.0\"\nroot = \"src\"\n",
    );
    let o = kode(&dir, &cache, &["check", "--format=json", "src/main.kode"]);
    assert!(o.status.success(), "{}", stderr(&o));
    write(&dir.join("src/main.kode"), "x: int = \"bad\"\nprint(x)\n");
    let bad = kode(&dir, &cache, &["check", "--format=json", "src/main.kode"]);
    assert!(!bad.status.success());
    assert!(stdout(&bad).contains("E0202"), "{}", stdout(&bad));
    let bad_warm = kode(&dir, &cache, &["check", "--format=json", "src/main.kode"]);
    assert!(!bad_warm.status.success());
    assert_eq!(stdout(&bad_warm), stdout(&bad));
    let _ = std::fs::remove_dir_all(&dir);
}
