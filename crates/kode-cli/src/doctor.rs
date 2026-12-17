use crate::style;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::vec;

/// Oldest clang whose IR this backend accepts. Below this, opaque pointers (17)
/// and the `getelementptr i8, ptr` indexing the emitter relies on (15) are not
/// both certain, so a build would fail with an LLVM parse error instead of a
/// diagnostic that names the problem.
const MIN_CLANG_MAJOR: u32 = 15;

/// The LLVM backend Kode's LLVM toolchain was built against. Same value in
/// `tools/llvm/pins.env` and the SDK's `VERSION` file.
pub const LLVM_BACKEND_MAJOR: u32 = 21;

pub fn run() -> Result<u8, String> {
    let on = style::on_stdout();
    println!(
        "{}",
        style::bold(on, &format!("kode {} — toolchain check", crate::VERSION))
    );

    let target = kode_target::TargetSpec::host();
    let codegen = kode_toolchain::Codegen::resolve();
    let (clang_ok, clang_text) = describe_clang(&codegen);
    let linker = kode_toolchain::Linker::resolve();
    let (cc_ok, cc_text) = describe_cc(&linker);
    let (build_ok, build_text) = compile_capability();
    let (pkg_ok, pkg_text) = package_state();

    let (runtime_ok, runtime_text) = runtime_state();
    let (install_ok, install_text) = install_state();
    let (path_ok, path_text) = path_state();

    let rows: Vec<(bool, &str, String)> = vec![
        (true, "compiler", format!("kode {}", crate::VERSION)),
        (
            true,
            "target",
            format!("{} ({})", target.name, target.triple),
        ),
        (clang_ok, "backend", clang_text),
        (cc_ok, "linker", cc_text),
        (runtime_ok, "runtime", runtime_text),
        (build_ok, "compile", build_text),
        (pkg_ok, "package", pkg_text),
        (install_ok, "install", install_text),
        (path_ok, "path", path_text),
    ];
    for (ok, label, value) in &rows {
        let mark = if *ok {
            style::green(on, "ok")
        } else {
            style::red(on, "no")
        };
        println!("{mark} {label:>9}  {value}");
    }

    if !clang_ok {
        println!(
            "{}",
            style::dim(
                on,
                &format!(
                    "the backend needs clang {MIN_CLANG_MAJOR} or newer: `xcode-select --install` \
                     (macOS), `apt install clang` (Debian/Ubuntu), or point `KODE_CLANG` at it"
                )
            )
        );
    }
    if !cc_ok {
        println!(
            "{}",
            style::dim(
                on,
                "install a C compiler: `xcode-select --install` (macOS), `apt install build-essential`\n\
                 (Debian/Ubuntu), `dnf groupinstall \"Development Tools\"` (Fedora) or MinGW-w64 (Windows)"
            )
        );
    }
    if build_ok {
        let others: Vec<&str> = kode_target::TargetSpec::all()
            .iter()
            .filter(|t| t.name != target.name)
            .map(|t| t.name)
            .collect();
        println!(
            "{}",
            style::dim(
                on,
                &format!(
                    "cross targets this compiler knows: {} (each needs a runtime archive or, \
                     for wasm32-wasi, clang + wasm-ld/rust-lld; `--target` refuses the ones \
                     it cannot build)",
                    others.join(", ")
                )
            )
        );
    }

    // Non-intrusive update notice: never blocks, never errors.
    if let Some(latest) = latest_release_tag() {
        let latest = latest.trim_start_matches('v');
        if newer_release(latest, crate::VERSION) {
            println!(
                "{}",
                style::dim(
                    on,
                    &format!(
                        "a newer Kode release is available ({latest}); run `kode self-update` to upgrade"
                    )
                )
            );
        }
    }

    if rows.iter().any(|(ok, _, _)| !ok) {
        return Ok(1);
    }
    Ok(0)
}

fn install_state() -> (bool, String) {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_default();
    let root =
        std::env::var("KODE_INSTALL_DIR").unwrap_or_else(|_| format!("{home}/.local/share/kode"));
    let current = std::path::Path::new(&root).join("current");
    match std::fs::read_to_string(&current) {
        Ok(tag) => {
            let tag = tag.trim();
            let link = std::path::Path::new(
                &std::env::var("KODE_BIN_DIR").unwrap_or_else(|_| format!("{home}/.local/bin")),
            )
            .join("kode");
            let resolved = link.exists() || link.is_symlink();
            (
                resolved,
                format!(
                    "root {root}, current {tag}, link {}",
                    if resolved { "present" } else { "missing" }
                ),
            )
        }
        Err(_) => (
            true,
            format!("no installation recorded at {root} (fine for a source build)"),
        ),
    }
}

fn path_state() -> (bool, String) {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_default();
    let bin = std::env::var("KODE_BIN_DIR").unwrap_or_else(|_| format!("{home}/.local/bin"));
    let on_path = std::env::var("PATH")
        .unwrap_or_default()
        .split(':')
        .any(|p| p == bin);
    if on_path {
        (true, format!("{bin} is on PATH"))
    } else {
        (
            true,
            format!("{bin} is not on PATH (add it to your shell profile)"),
        )
    }
}

fn latest_release_tag() -> Option<String> {
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "3",
            "-H",
            "Accept: application/vnd.github+json",
            "https://api.github.com/repos/ecocee/Kode/releases/latest",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("\"tag_name\"") {
            let rest = rest.trim_start_matches(|c: char| c == ':' || c.is_whitespace());
            let rest = rest.trim_start_matches('"');
            if let Some(end) = rest.find('"') {
                return Some(rest[..end].to_string());
            }
        }
    }
    None
}

fn newer_release(latest: &str, current: &str) -> bool {
    let norm = |v: &str| -> Vec<u64> {
        v.trim_start_matches('v')
            .split('-')
            .next()
            .unwrap_or("")
            .split('.')
            .filter_map(|p| p.parse().ok())
            .collect()
    };
    norm(latest) > norm(current)
}

fn describe_clang(tool: &kode_toolchain::Codegen) -> (bool, String) {
    let program = tool.program.display().to_string();
    let origin = tool.origin.label();
    let (ran, text) = run_version(&program);
    if !ran {
        return (false, format!("{program} ({origin}): {text}"));
    }
    match major_version(&text) {
        Some(v) if v >= MIN_CLANG_MAJOR => {
            let llvm_row = if v < LLVM_BACKEND_MAJOR && origin.starts_with("bundled") {
                (
                    false,
                    format!(
                        "{program} ({origin}): {text} — version {v} is older than the {LLVM_BACKEND_MAJOR} LLVM this backend was built against"
                    ),
                )
            } else {
                (true, format!("{program} ({origin}): {text}"))
            };
            llvm_row
        }
        Some(v) => (
            false,
            format!(
                "{program} ({origin}): {text} — version {v} is too old, \
                 {MIN_CLANG_MAJOR} or newer is needed"
            ),
        ),
        None => (
            false,
            format!("{program} ({origin}): {text} — cannot read a version number"),
        ),
    }
}

fn describe_cc(tool: &kode_toolchain::Linker) -> (bool, String) {
    let program = tool.program.display().to_string();
    let (ran, text) = run_version(&program);
    (ran, format!("{program} ({}): {text}", tool.origin.label()))
}

fn run_version(program: &str) -> (bool, String) {
    let mut cmd = Command::new(program);
    cmd.arg("--version");
    kode_link::force_fork_exec(&mut cmd);
    match cmd.output() {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            let first = text.lines().next().unwrap_or("").trim();
            let first = if first.is_empty() {
                String::from_utf8_lossy(&out.stderr)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string()
            } else {
                first.to_string()
            };
            (true, first)
        }
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stderr);
            (
                false,
                text.lines()
                    .next()
                    .unwrap_or("it did not run")
                    .trim()
                    .to_string(),
            )
        }
        Err(e) => (false, format!("not found ({e})")),
    }
}

fn major_version(line: &str) -> Option<u32> {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut first = None;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let run: String = line[start..i].to_string();
        let value: Option<u32> = run.parse().ok();
        if value.is_some() && bytes.get(i) == Some(&b'.') {
            return value;
        }
        first = first.or(value);
    }
    first
}

fn runtime_state() -> (bool, String) {
    let kb = (crate::RUNTIME_CORE.len() + crate::RUNTIME_NET.len()) / 1024;
    let mut tag = None;
    for archive in [crate::RUNTIME_CORE, crate::RUNTIME_NET] {
        if let Some(found) = kode_target::scan_layout_tag(archive) {
            tag = Some(found.to_string());
            break;
        }
    }
    match tag {
        Some(found) if found == kode_target::LAYOUT_TAG => (
            true,
            format!(
                "core+net {kb} KB embedded, ABI {} and layout {} verified",
                kode_target::RUNTIME_ABI,
                kode_target::LIST_LAYOUT_REV
            ),
        ),
        Some(found) => (
            false,
            format!(
                "the embedded archive declares `{found}` but this compiler emits `{}`; \
                 rebuild the runtime",
                kode_target::LAYOUT_TAG
            ),
        ),
        None => (
            false,
            "the embedded runtime has no layout tag; rebuild it with this compiler".to_string(),
        ),
    }
}

fn compile_capability() -> (bool, String) {
    let dir = match crate::tmpdir::private_dir("doctor") {
        Ok(d) => d,
        Err(e) => return (false, e),
    };
    let result = crate::compile::smoke(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    match result {
        Ok(()) => (true, "compiled and linked a test program".to_string()),
        Err(e) => (false, e.replace('\n', " ")),
    }
}

fn package_state() -> (bool, String) {
    let Some(manifest_path) = find_up("kode.toml") else {
        return (
            true,
            "no kode.toml here (fine for a single file)".to_string(),
        );
    };
    let manifest = match crate::manifest::read(&manifest_path) {
        Ok(m) => m,
        Err(e) => return (false, format!("{}: {}", manifest_path.display(), e.message)),
    };
    if let Some(required) = manifest.kode.as_deref() {
        if !crate::manifest::version_meets(required, crate::VERSION) {
            return (
                false,
                format!(
                    "{}: needs kode {required} or newer, this is {}; upgrade the compiler",
                    manifest_path.display(),
                    crate::VERSION
                ),
            );
        }
    }
    let lock = manifest_path.with_file_name("kode.lock");
    if !lock.exists() {
        return (
            true,
            format!("{} (no kode.lock yet)", manifest_path.display()),
        );
    }
    let stale = match (modified(&manifest_path), modified(&lock)) {
        (Some(m), Some(l)) => m > l,
        _ => false,
    };
    if stale {
        (
            false,
            format!(
                "{}: kode.lock is older than kode.toml, run `kode install`",
                manifest_path.display()
            ),
        )
    } else {
        (
            true,
            format!("{} with a current kode.lock", manifest_path.display()),
        )
    }
}

fn find_up(name: &str) -> Option<PathBuf> {
    let mut dir: Option<&Path> = Some(Path::new("."));
    for _ in 0..6 {
        let d = dir?;
        let candidate = d.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        dir = d.parent();
    }
    None
}

fn modified(p: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).ok()?.modified().ok()
}

#[cfg(test)]
mod tests {
    use super::major_version;

    #[test]
    fn the_embedded_runtime_carries_the_layout_this_compiler_emits() {
        // Not a print of an expected number: the tag is read out of the archive
        // bytes and compared with the one the emitter uses.
        let (ok, text) = super::runtime_state();
        assert!(ok, "{text}");
        assert!(text.contains("verified"), "{text}");
    }

    #[test]
    fn a_version_line_yields_its_major_number() {
        assert_eq!(
            major_version("Apple clang version 21.0.0 (clang-2100.0.123.102)"),
            Some(21)
        );
        assert_eq!(major_version("clang version 19.1.7"), Some(19));
        assert_eq!(major_version("Ubuntu clang version 15.0.7"), Some(15));
        assert_eq!(major_version("i686-w64-mingw32-gcc (GCC) 13.2.0"), Some(13));
    }

    #[test]
    fn a_line_without_a_number_does_not_claim_a_version() {
        assert_eq!(major_version("clang"), None);
        assert_eq!(major_version(""), None);
    }
}
