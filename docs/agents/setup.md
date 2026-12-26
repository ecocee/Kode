# Set up Kode for a coding agent

This page is the setup path for coding agents. It installs the Kode compiler
and checks that the machine can build and run Kode programs. Commands are plain
shell on macOS and Linux; Windows commands use PowerShell.

Note: the repository copy of this page is the source. The published plain
Markdown page is https://kode.ecocee.in/setup.md.

## 1. Install Kode

macOS or Linux:

```sh
curl -fsSL https://kode.ecocee.in/setup.sh | sh
```

Windows (Preview, PowerShell):

```powershell
irm https://kode.ecocee.in/setup.ps1 | iex
```

`setup.sh` / `setup.ps1` installs the `kode` compiler, installs `clang` and a C
linker when they are missing (Xcode Command Line Tools on macOS, `clang`/`gcc`
on Linux, LLVM/MinGW-w64 through winget on Windows), and runs `kode doctor`.
You do not need Rust or a compiler pre-installed for this installer.

If `clang` and a C linker are already installed and you only want the compiler:

```sh
curl -fsSL https://kode.ecocee.in/install.sh | sh
```

```powershell
& ([scriptblock]::Create((irm https://kode.ecocee.in/install.ps1)))
```

Installer options (check `sh setup.sh --help`, `sh install.sh --help`, or the
script's own comment header for the current list):

- `setup.sh --version <version>` / `setup.ps1 -Version <version>`: install a
  specific release.
- `setup.sh --skip-toolchain` / `setup.ps1 -SkipToolchain`: install only Kode.
- `install.sh --version <version>`, `--update`, `--uninstall`, `--from
  <archive>`, `--dry-run`, `--sums <file>`, `--prefix <dir>`, `--bin-dir
  <dir>`, `--print-platform`.
- `install.ps1` has the matching PowerShell switches: `-Version`, `-Update`,
  `-Uninstall`, `-InstallDir`, `-BinDir`, `-NoPath`, `-From`, `-Sums`,
  `-DryRun`.

A new terminal may be needed after install so `PATH` includes the new `kode`
command. Building Kode from source is different: it needs Rust 1.91+ and
`clang` 15+; see the [install guide][install].

## 2. Verify the toolchain

```sh
kode --version
kode doctor
```

`kode doctor` prints the compiler, target, backend, linker, runtime ABI and
package state. It also compiles and links a test program. It exits non-zero
when a required piece is missing, so treat a failed check as the first thing to
fix. If it reports a missing backend or linker, re-run the full
`setup.sh` / `setup.ps1` installer.

## 3. Write and run a small program

```sh
mkdir -p kode-check
cd kode-check
cat > hello.kode <<'EOF'
fn greet(name: string) {
    print("hello, ${name}!")
}

greet("agent")
EOF
kode run hello.kode
```

Expected output:

```text
hello, agent!
```

`kode run` compiles and runs the file. Use `kode check` for a fast check with
no binary, and `kode build` to write a binary:

```sh
kode check hello.kode
kode check hello.kode --format=json
kode build hello.kode -o hello
./hello
```

`--format=json` prints structured JSON diagnostics on stdout for tools; a clean
file prints nothing and exits 0. `kode build hello.kode --release -o hello`
produces a stripped release binary.

## 4. Add a test block

Kode test blocks live in the same file and run with `kode test`:

```sh
cat > math.kode <<'EOF'
fn add(a: int, b: int) -> int {
    return a + b
}

test "add" {
    assert(add(2, 3) == 5)
}
EOF
kode test math.kode
kode test .
```

`kode test` with no path runs test blocks in the current folder. `kode test
<file-or-folder>` runs one file or folder.

## 5. Useful commands

```sh
kode --help                 # command list and flags
kode doctor                 # toolchain check
kode fmt <paths>            # format source
kode fmt --check <paths>    # check formatting without writing
kode explain E0201          # explain an error code
kode lsp                    # language server on stdio
```

For `kode run` program arguments, put them after `--`:

```sh
kode run app.kode -- a b
```

Inside the program, `args()` returns `["a", "b"]`.

## 6. Agent Skill

To install the official Kode Agent Skill (for Claude Code, Codex, Cursor, Gemini CLI, OpenCode, and `skills`-compatible agents):

```sh
npx skills add ecocee/kode-language-skill
```

When working from a local checkout that includes `kode-language-skill/`, install from `./kode-language-skill`.

## 7. Read next

- [Repository instructions (AGENTS.md)][agents]
- [Cheat sheet][cheat]
- [Language spec][spec]
- [Examples][examples]
- [Error index][errors]
- [Status][status]
- [Install guide][install]
- [llms.txt][llms] (this list for agents)

[agents]: https://github.com/ecocee/Kode/blob/main/AGENTS.md
[cheat]: https://github.com/ecocee/Kode/blob/main/docs/reference/cheatsheet.md
[spec]: https://github.com/ecocee/Kode/tree/main/docs/reference/spec
[examples]: https://github.com/ecocee/Kode/tree/main/examples
[errors]: https://github.com/ecocee/Kode/blob/main/docs/reference/errors/index.md
[status]: https://github.com/ecocee/Kode/blob/main/docs/STATUS.md
[install]: https://github.com/ecocee/Kode/blob/main/docs/guides/install.md
[llms]: https://kode.ecocee.in/llms.txt
