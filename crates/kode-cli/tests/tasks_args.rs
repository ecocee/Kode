//! What `spawn` accepts, checked at run time.
//!
//! A task has its own stack and shares nothing: it takes plain values and
//! channels (E0230 is the compile error for anything else). These tests run real
//! programs, so they show the values arrive and the channel carries data back.

use std::process::Command;

fn kode(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kode"))
        .args(args)
        .output()
        .expect("run kode")
}

fn run(tag: &str, source: &str) -> (String, String) {
    let path = std::env::temp_dir().join(format!("kode-task-{}-{tag}.kode", std::process::id()));
    std::fs::write(&path, source).unwrap();
    let out = kode(&["run", path.to_str().unwrap()]);
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn plain_values_are_copied_into_the_task() {
    let (out, err) = run(
        "plain",
        "fn add(a: int, b: float, flag: bool, word: string) -> string {\n\
         \x20   return \"${a} ${b} ${flag} ${word}\"\n\
         }\n\
         n = 7\n\
         f = 2.5\n\
         t = spawn add(n, f, true, \"job\")\n\
         n = 99\n\
         print(await t)\n",
    );
    assert_eq!(err, "");
    assert_eq!(out.trim(), "7 2.5 true job");
}

#[test]
fn a_channel_carries_work_back_from_two_producers() {
    let source = "fn build(ch: Channel<string>, tag: string) {\n\
                  \x20   for i in 0..3 {\n\
                  \x20       send(ch, tag + \"-${i}\")\n\
                  \x20   }\n\
                  }\n\
                  ch: Channel<string> = channel()\n\
                  a = spawn build(ch, \"a\")\n\
                  b = spawn build(ch, \"b\")\n\
                  got: [string] = []\n\
                  for i in 0..6 {\n\
                  \x20   got.add(recv(ch))\n\
                  }\n\
                  await a\n\
                  await b\n\
                  got.sort()\n\
                  close(ch)\n\
                  print(\"${got}\")\n";
    let (out, err) = run("channel", source);
    assert_eq!(err, "");
    assert_eq!(
        out.trim(),
        "[\"a-0\", \"a-1\", \"a-2\", \"b-0\", \"b-1\", \"b-2\"]",
        "every value from both producers arrives"
    );
}

#[test]
fn an_error_in_a_task_reaches_the_await() {
    let (out, err) = run(
        "fail",
        "fn fail(why: string) -> int {\n\
         \x20   throw Error(message: \"${why} broke\", code: 500)\n\
         }\n\
         t = spawn fail(\"job\")\n\
         v = await t catch e {\n\
         \x20   print(\"caught:\", e.message, e.code)\n\
         \x20   -1\n\
         }\n\
         print(v)\n",
    );
    assert_eq!(err, "");
    assert_eq!(out, "caught: job broke 500\n-1\n");
}

fn rejected(tag: &str, source: &str, want: &str) -> String {
    let path =
        std::env::temp_dir().join(format!("kode-task-bad-{}-{tag}.kode", std::process::id()));
    std::fs::write(&path, source).unwrap();
    let out = kode(&["check", path.to_str().unwrap(), "--format=json"]);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.code() == Some(1), "{stdout}");
    assert!(stdout.contains(want), "{stdout}");
    stdout
}

#[test]
fn a_list_argument_is_rejected_with_a_json_hint() {
    rejected(
        "list",
        "fn work(xs: [int]) { print(len(xs)) }\nt = spawn work([1, 2])\nawait t\n",
        "a task can only receive ints, floats, bools, strings and channels",
    );
    // And the message names the parameter and its type, with a way forward.
    let json = rejected(
        "list-help",
        "fn work(xs: [int]) { print(len(xs)) }\nt = spawn work([1, 2])\nawait t\n",
        "`xs` is `[int]`",
    );
    assert!(
        json.contains("encode a class, list or map as a string with JSON"),
        "{json}"
    );
}

#[test]
fn a_class_argument_is_rejected() {
    rejected(
        "class",
        "class Job {\n    name: string = \"x\"\n}\nfn work(j: Job) { print(j.name) }\nt = spawn work(Job())\nawait t\n",
        "`j` is `Job`",
    );
}

#[test]
fn a_map_argument_is_rejected() {
    rejected(
        "map",
        "fn work(m: {string: int}) { print(m) }\nt = spawn work({\"a\": 1})\nawait t\n",
        "a task can only receive ints, floats, bools, strings and channels",
    );
}
