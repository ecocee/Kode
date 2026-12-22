//! Permanent memory-management regression tests for the existing Kode RC runtime.
//!
//! These tests build and run real Kode programs. They assert KODE_LEAK_CHECK
//! outcomes and object-field diagnostics, rather than relying on RSS alone.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(30);

fn kode() -> String {
    std::env::var("KODE_TEST_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_kode").to_string())
}

fn temp_file(name: &str, source: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "kode-memory-{}-{name}-{}",
        std::process::id(),
        name
    ));
    std::fs::create_dir_all(&dir).expect("create memory test directory");
    let src = dir.join(format!("{name}.kode"));
    let exe = dir.join("program");
    std::fs::write(&src, source).expect("write memory test source");
    (src, exe)
}

fn build(src: &Path, exe: &Path) -> Output {
    Command::new(kode())
        .arg("build")
        .arg(src)
        .arg("-o")
        .arg(exe)
        .output()
        .expect("invoke kode build")
}

fn run_with_timeout(exe: &Path) -> Output {
    run_with_env(exe, &[])
}

/// Run a built program with `KODE_LEAK_CHECK=1` plus extra environment pairs.
fn run_with_env(exe: &Path, extra: &[(&str, &str)]) -> Output {
    let mut command = Command::new(exe);
    command.env("KODE_LEAK_CHECK", "1");
    for (key, value) in extra {
        command.env(key, value);
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn memory test program");
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match child.try_wait().expect("poll memory test program") {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("memory test timed out after {TIMEOUT:?}");
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    child
        .wait_with_output()
        .expect("collect memory test output")
}

fn build_and_run(name: &str, source: &str) -> (Output, Output) {
    let (src, exe) = temp_file(name, source);
    let built = build(&src, &exe);
    assert!(
        built.status.success(),
        "{name}: build failed:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = run_with_timeout(&exe);
    (built, ran)
}

fn wide_class(field_count: usize, dynamic_last: bool) -> String {
    let mut source = String::from("class Wide {\n");
    for i in 0..field_count {
        if i + 1 == field_count && dynamic_last {
            source.push_str(&format!("  f{i}: string\n"));
        } else {
            source.push_str(&format!("  f{i}: string = \"static{i}\"\n"));
        }
    }
    source.push_str("}\n\n");
    if dynamic_last {
        source.push_str(&format!(
            "v = Wide(f{}: \"dynamic{}\")\n",
            field_count - 1,
            field_count - 1
        ));
    } else {
        source.push_str("v = Wide()\n");
    }
    source.push_str(&format!("print(v.f{})\n", field_count - 1));
    source
}

#[test]
fn zero_through_sixty_three_object_fields_are_supported() {
    for count in [0usize, 1, 8, 31, 32, 62, 63] {
        let name = format!("field_count_{count}");
        let source = if count == 0 {
            "class Empty {}\nprint(Empty() == Empty())\n".to_string()
        } else {
            wide_class(count, false)
        };
        let (_, ran) = build_and_run(&name, &source);
        assert!(
            ran.status.success(),
            "{name}: program failed: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
        assert!(
            String::from_utf8_lossy(&ran.stderr).trim().is_empty(),
            "{name}: unexpected stderr: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }
}

#[test]
fn sixty_four_and_larger_field_counts_compile_and_run() {
    for count in [64usize, 65, 127, 128, 1000] {
        let name = format!("field_count_{count}_ok");
        let (src, exe) = temp_file(&name, &wide_class(count, true));
        let built = build(&src, &exe);
        assert!(
            built.status.success(),
            "{name}: {count} fields failed to compile: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let ran = run_with_timeout(&exe);
        assert!(
            ran.status.success(),
            "{name}: program failed: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
        assert!(
            String::from_utf8_lossy(&ran.stderr).trim().is_empty(),
            "{name}: unexpected stderr: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }
}

#[test]
fn optional_scalar_slots_are_supported_beyond_sixty_four() {
    // 40 optional int fields occupy 80 slots, crossing the 64-slot boundary.
    let mut source = String::from("class Wide {\n");
    for i in 0..40usize {
        source.push_str(&format!("  f{i}: int? = none\n"));
    }
    source.push_str("}\n\nv = Wide()\nprint(v.f39)\n");
    let (src, exe) = temp_file("optional_slots", &source);
    let built = build(&src, &exe);
    assert!(
        built.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = run_with_timeout(&exe);
    assert!(
        ran.status.success(),
        "run failed: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert!(String::from_utf8_lossy(&ran.stderr).trim().is_empty());
}

#[test]
fn sixty_fourth_dynamic_field_runs_without_leaks() {
    let (src, exe) = temp_file("field_64", &wide_class(64, true));
    let built = build(&src, &exe);
    assert!(
        built.status.success(),
        "64 fields failed to compile: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = run_with_timeout(&exe);
    assert!(
        ran.status.success(),
        "program failed: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert!(
        String::from_utf8_lossy(&ran.stderr).trim().is_empty(),
        "unexpected leak: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

#[test]
fn strong_two_object_cycle_keeps_the_documented_leak_baseline() {
    let source = r#"
class Node {
    name: string
    next: Node? = none
}

a = Node(name: "a")
b = Node(name: "b")
a.next = b
b.next = a
print(a.name, b.name)
"#;
    let (_, ran) = build_and_run("two_cycle", source);
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "a b");
    assert_eq!(ran.status.code(), Some(3));
    assert!(
        String::from_utf8_lossy(&ran.stderr).contains("memory leak: 2 object(s)"),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

#[test]
fn collections_and_nested_objects_release_without_leaks() {
    let source = r#"
class Box {
    name: string
}

items: [Box] = [Box(name: "a")]
items.add(Box(name: "b"))
items.pop()
print(items[0].name)

m: {string: Box} = {"x": Box(name: "c")}
m["y"] = Box(name: "d")
m.remove("y")
print(m["x"].name)
"#;
    let (_, ran) = build_and_run("collections", source);
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "a\nc");
    assert!(String::from_utf8_lossy(&ran.stderr).trim().is_empty());
}

#[test]
fn early_return_and_error_cleanup_do_not_leave_allocations() {
    let source = r#"
class Node { name: string }

fn build(n: int) -> Node {
    if n <= 0 {
        return Node(name: "empty")
    }
    return Node(name: "root")
}

i = 0
while i < 1000 {
    x = build(i % 3)
    i += 1
}
print(build(0).name)
"#;
    let (_, ran) = build_and_run("early_returns", source);
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "empty");
    assert!(String::from_utf8_lossy(&ran.stderr).trim().is_empty());
}

#[test]
fn closure_capture_lifecycle_is_leak_free() {
    let source = r#"
class Box { name: string }

b = Box(name: "captured")
f = |x: int| x + len(b.name)
print(f(2))
"#;
    let (_, ran) = build_and_run("closure_capture", source);
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "10");
    assert!(String::from_utf8_lossy(&ran.stderr).trim().is_empty());
}

#[test]
fn channel_send_receive_is_leak_free() {
    let source = r#"
ch: Channel<int> = channel()
spawn producer(ch)

fn producer(ch: Channel<int>) {
    send(ch, 42)
    close(ch)
}

print(recv(ch))
"#;
    let (_, ran) = build_and_run("channel", source);
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "42");
    assert!(String::from_utf8_lossy(&ran.stderr).trim().is_empty());
}

#[test]
fn cycle_collector_is_off_by_default_and_reclaims_when_enabled() {
    let source = r#"
class Node {
    name: string
    next: Node? = none
}

a = Node(name: "a")
b = Node(name: "b")
a.next = b
b.next = a
print(a.name, b.name)
"#;
    let (src, exe) = temp_file("cycle_opt_in", source);
    let built = build(&src, &exe);
    assert!(
        built.status.success(),
        "cycle_opt_in: build failed:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );

    // Without the flag: the documented RC behaviour stays exactly the same.
    let without = run_with_env(&exe, &[]);
    assert_eq!(String::from_utf8_lossy(&without.stdout).trim(), "a b");
    assert_eq!(without.status.code(), Some(3));
    assert!(
        String::from_utf8_lossy(&without.stderr).contains("memory leak: 2 object(s)"),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&without.stderr)
    );

    // With the flag: trial deletion frees the cycle, so the leak check passes.
    let with = run_with_env(&exe, &[("KODE_CYCLE_COLLECT", "1")]);
    assert_eq!(String::from_utf8_lossy(&with.stdout).trim(), "a b");
    assert_eq!(
        with.status.code(),
        Some(0),
        "collector left a leak: {}",
        String::from_utf8_lossy(&with.stderr)
    );
    assert!(
        String::from_utf8_lossy(&with.stderr).trim().is_empty(),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&with.stderr)
    );
}

#[test]
fn cycle_collector_reclaims_a_large_ring() {
    let source = r#"
class Node {
    id: int = 0
    next: Node? = none
}

nodes: [Node] = []
i = 0
while i < 10000 {
    nodes.add(Node(id: i))
    i += 1
}
i = 0
while i < 10000 {
    nodes[i].next = nodes[(i + 1) % 10000]
    i += 1
}
print(len(nodes))
"#;
    let (src, exe) = temp_file("ring_opt_in", source);
    let built = build(&src, &exe);
    assert!(
        built.status.success(),
        "ring_opt_in: build failed:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );

    let without = run_with_env(&exe, &[]);
    assert_eq!(String::from_utf8_lossy(&without.stdout).trim(), "10000");
    assert_eq!(without.status.code(), Some(3));

    let with = run_with_env(&exe, &[("KODE_CYCLE_COLLECT", "1")]);
    assert_eq!(String::from_utf8_lossy(&with.stdout).trim(), "10000");
    assert_eq!(
        with.status.code(),
        Some(0),
        "ring collector left a leak: {}",
        String::from_utf8_lossy(&with.stderr)
    );
    assert!(
        String::from_utf8_lossy(&with.stderr).trim().is_empty(),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&with.stderr)
    );
}

#[test]
fn cycle_collector_keeps_reachable_and_acyclic_graphs_intact() {
    // A weak back-edge and an acyclic shared string must both stay leak-free
    // and print the same output with the collector on.
    let source = r#"
class Dir {
    name: string
    parent: weak Dir? = none
    children: [Dir] = []
}

root = Dir(name: "/")
etc = Dir(name: "etc", parent: root)
root.children.add(etc)
print(root.name, etc.name, etc.parent!.name)
"#;
    let (src, exe) = temp_file("weak_tree_opt_in", source);
    let built = build(&src, &exe);
    assert!(
        built.status.success(),
        "weak_tree_opt_in: build failed:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    for env in [&[][..], &[("KODE_CYCLE_COLLECT", "1")][..]] {
        let ran = run_with_env(&exe, env);
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout).trim(),
            "/ etc /",
            "stderr: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
        assert_eq!(ran.status.code(), Some(0));
    }
}
