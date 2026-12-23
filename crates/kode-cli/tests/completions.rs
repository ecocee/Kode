//! `kode completions <shell>` prints a script for every supported shell.
//!
//! The scripts are plain strings in the binary, so nothing else would notice a
//! shell that stopped printing, or a subcommand that fell out of one of them.

use std::process::{Command, Output};

/// Subcommands a user reaches for first; each script must offer all of them.
const SUBCOMMANDS: [&str; 6] = ["run", "build", "check", "test", "fmt", "doctor"];

fn completions(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kode"))
        .arg("completions")
        .args(args)
        .output()
        .expect("run kode completions")
}

/// Checks one shell's script: exit 0, the line that registers the completion,
/// and every key subcommand as a whole word.
fn assert_script(shell: &str, registration: &str) {
    let out = completions(&[shell]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{shell}: {stderr}");
    assert!(
        stdout.contains(registration),
        "{shell}: no `{registration}` in:\n{stdout}"
    );
    let words: Vec<&str> = stdout
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .collect();
    for command in SUBCOMMANDS {
        assert!(
            words.contains(&command),
            "{shell}: `{command}` is missing from:\n{stdout}"
        );
    }
}

#[test]
fn bash_script_lists_the_subcommands() {
    assert_script("bash", "complete -F _kode kode");
}

#[test]
fn zsh_script_lists_the_subcommands() {
    assert_script("zsh", "#compdef kode");
}

#[test]
fn fish_script_lists_the_subcommands() {
    assert_script("fish", "complete -c kode");
}

#[test]
fn powershell_script_lists_the_subcommands() {
    assert_script("powershell", "Register-ArgumentCompleter");
}

/// An unknown or missing shell fails, prints no script, and names the choices.
#[test]
fn a_bad_shell_is_refused_with_the_supported_names() {
    for args in [&["unknown"][..], &[][..]] {
        let out = completions(args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{args:?} succeeded");
        assert!(out.stdout.is_empty(), "{args:?} printed a script");
        for shell in ["bash", "zsh", "fish", "powershell"] {
            assert!(stderr.contains(shell), "{args:?}: no `{shell}` in {stderr}");
        }
    }
}
