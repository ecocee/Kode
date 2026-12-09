//! Directory traversal: `read_dir`, `is_file` and `is_dir` at runtime.
//!
//! The program prints one line per entry, so the output also shows the order
//! (`read_dir` sorts) and the full paths it builds from the directory it is given.
//! Each test gets its own directory, because the tests run in parallel.

use std::path::{Path, PathBuf};
use std::process::Command;

/// `temp/kode-fs-dir-<pid>-<tag>`, with the tree in `tree/` and the program
/// beside it so that the program never shows up in its own listing.
fn root(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("kode-fs-dir-{}-{tag}", std::process::id()))
}

/// A tree with files, a file with spaces, an empty directory, a nested
/// directory and (on unix) a symbolic link to the nested directory.
fn tree(tag: &str) -> PathBuf {
    let dir = root(tag);
    let _ = std::fs::remove_dir_all(&dir);
    let tree = dir.join("tree");
    std::fs::create_dir_all(tree.join("empty")).unwrap();
    std::fs::create_dir_all(tree.join("sub/deeper")).unwrap();
    std::fs::write(tree.join("a.txt"), "a").unwrap();
    std::fs::write(tree.join("b.kode"), "b").unwrap();
    std::fs::write(tree.join("with space.txt"), "c").unwrap();
    std::fs::write(tree.join("sub/deeper/note.txt"), "d").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(tree.join("sub"), tree.join("link")).unwrap();
    tree
}

fn run(tag: &str, source: &str, args: &[&str]) -> (String, String) {
    let program = root(tag).join("probe.kode");
    std::fs::create_dir_all(root(tag)).unwrap();
    std::fs::write(&program, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_kode"))
        .arg("run")
        .arg(&program)
        .arg("--")
        .args(args)
        .output()
        .expect("run kode");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn text(p: &Path) -> String {
    p.to_str().unwrap().to_string()
}

fn lines(stdout: &str) -> Vec<String> {
    stdout.lines().map(str::to_string).collect()
}

#[test]
fn read_dir_lists_sorted_full_paths() {
    let base = text(&tree("list"));
    let (out, err) = run(
        "list",
        "for p in read_dir(args()[0]) { print(p) }\n",
        &[&base],
    );
    assert_eq!(err, "", "a readable directory must not raise");
    let bp = std::path::Path::new(&base);
    let mut want: Vec<String> = vec![
        bp.join("a.txt").to_string_lossy().into_owned(),
        bp.join("b.kode").to_string_lossy().into_owned(),
        bp.join("empty").to_string_lossy().into_owned(),
        bp.join("sub").to_string_lossy().into_owned(),
        bp.join("with space.txt").to_string_lossy().into_owned(),
    ];
    #[cfg(unix)]
    {
        want.insert(3, bp.join("link").to_string_lossy().into_owned());
    }
    want.sort();
    assert_eq!(lines(&out), want);
}

#[test]
fn an_empty_directory_gives_an_empty_list() {
    let base = format!("{}/empty", text(&tree("empty")));
    let (out, err) = run("empty", "print(len(read_dir(args()[0])))\n", &[&base]);
    assert_eq!(err, "");
    assert_eq!(lines(&out), vec!["0".to_string()]);
}

#[test]
fn files_and_directories_are_told_apart() {
    let base = text(&tree("kind"));
    let source = "d = args()[0]\n\
                  print(is_file(d + \"/a.txt\"), is_dir(d + \"/a.txt\"))\n\
                  print(is_file(d + \"/sub\"), is_dir(d + \"/sub\"))\n\
                  print(is_file(d + \"/with space.txt\"))\n\
                  print(is_file(d + \"/nothing\"))\n";
    let (out, err) = run("kind", source, &[&base]);
    assert_eq!(err, "");
    assert_eq!(
        lines(&out),
        vec!["true false", "false true", "true", "false"]
    );
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_is_neither_a_file_nor_a_directory() {
    let base = text(&tree("link"));
    let (out, err) = run(
        "link",
        "d = args()[0]\nprint(is_file(d + \"/link\"), is_dir(d + \"/link\"))\n",
        &[&base],
    );
    assert_eq!(err, "");
    assert_eq!(lines(&out), vec!["false false"]);
}

#[test]
fn a_missing_directory_raises_a_catchable_error() {
    let base = text(&tree("missing"));
    let source = "fn probe(d: string) {\n\
                  \x20   _xs = read_dir(d + \"/missing\") catch e {\n\
                  \x20       print(\"caught\")\n\
                  \x20       return\n\
                  \x20   }\n\
                  \x20   print(\"not reached\")\n\
                  }\n\
                  probe(args()[0])\n";
    let (out, err) = run("missing", source, &[&base]);
    assert_eq!(err, "");
    assert_eq!(lines(&out), vec!["caught"]);
}

#[test]
fn a_missing_path_is_simply_not_a_file_and_not_a_directory() {
    let base = text(&tree("nopath"));
    let (out, err) = run(
        "nopath",
        "d = args()[0]\nprint(is_file(d + \"/nope\"), is_dir(d + \"/nope\"))\n",
        &[&base],
    );
    assert_eq!(err, "");
    assert_eq!(lines(&out), vec!["false false"]);
}

#[test]
fn recursion_is_left_to_the_program() {
    let base = text(&tree("walk"));
    let source = "fn walk(d: string, depth: int) {\n\
                  \x20   for p in read_dir(d) {\n\
                  \x20       name = p.slice(d.size() + 1, p.size())\n\
                  \x20       if is_dir(p) {\n\
                  \x20           print(\"  \".repeat(depth) + name + \"/\")\n\
                  \x20           walk(p, depth + 1)\n\
                  \x20       } else {\n\
                  \x20           print(\"  \".repeat(depth) + name)\n\
                  \x20       }\n\
                  \x20   }\n\
                  }\n\
                  walk(args()[0], 0)\n";
    let (out, err) = run("walk", source, &[&base]);
    assert_eq!(err, "");
    let got = lines(&out);
    for want in [
        "sub/",
        "  deeper/",
        "    note.txt",
        "a.txt",
        "with space.txt",
    ] {
        assert!(
            got.contains(&want.to_string()),
            "{want:?} missing from {got:?}"
        );
    }
}
