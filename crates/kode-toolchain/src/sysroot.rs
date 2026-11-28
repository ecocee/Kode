//! System library interfaces for Mach-O linking, taken from the machine's SDK.
//!
//! LLD cannot link a macOS executable against a `.dylib`, because macOS has not
//! shipped those files since the dyld shared cache: it links against text stubs
//! (`.tbd`) that the SDK provides, and Apple's licence forbids redistributing
//! them. So they are read from the SDK the machine already has, never shipped.
//!
//! LLVM's TAPI parser is older than the SDK on many machines: macOS 26 lists
//! `arm64e.x1-macos` among the architectures of every stub, and LLVM 21 rejects
//! the whole file as malformed because it has never heard of that spelling. The
//! fix is not to drop link-time checking (`-undefined dynamic_lookup`) but to
//! leave that one architecture out of a private copy: the copy is derived from
//! the user's own SDK, on their machine, and nothing is redistributed.
//!
//! The copy lives in a managed cache keyed by the SDK it came from, so a second
//! build reuses it and a system update produces exactly one new directory.

use std::path::{Path, PathBuf};

/// Architectures LLVM's TAPI reader does not know, and can therefore not parse.
/// They are dropped from the copies; the architecture Kode targets is unaffected.
const UNPARSED_ARCH_PREFIXES: &[&str] = &["arm64e.x1-"];

/// The directory to pass to `-syslibroot`, holding a filtered copy of the SDK.
pub fn system_interface(target: &kode_target::TargetSpec) -> Result<PathBuf, String> {
    if target.exe_format != kode_target::ExeFormat::MachO {
        return Err(format!(
            "{} is not a Mach-O target; its system libraries come from its pack",
            target.name
        ));
    }
    let sdk = find_sdk()?;
    let stamp = stamp_of(&sdk)?;
    let dir = cache_dir(&stamp);
    if dir.join("MacOSX.sdk/usr/lib/libSystem.tbd").is_file() {
        return Ok(dir.join("MacOSX.sdk"));
    }
    write_interface(&sdk, &dir)?;
    Ok(dir.join("MacOSX.sdk"))
}

/// `KODE_SDKROOT`, then the SDK an installed Xcode or the command line tools
/// provide. Absent is an error, not a silent fallback: a macOS build without a
/// system library interface cannot be linked strictly at all.
pub fn find_sdk() -> Result<PathBuf, String> {
    if let Some(value) = std::env::var_os("KODE_SDKROOT") {
        let path = PathBuf::from(value);
        return if path.join("usr/lib/libSystem.tbd").is_file() {
            Ok(path)
        } else {
            Err(format!(
                "KODE_SDKROOT is {} but it has no usr/lib/libSystem.tbd",
                path.display()
            ))
        };
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(out) = std::process::Command::new("xcrun")
        .args(["--show-sdk-path"])
        .output()
    {
        if out.status.success() {
            let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !path.is_empty() {
                candidates.push(PathBuf::from(path));
            }
        }
    }
    candidates.push(PathBuf::from(
        "/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk",
    ));
    candidates.push(PathBuf::from(
        "/Applications/Xcode.app/Contents/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk",
    ));
    for candidate in candidates {
        if candidate.join("usr/lib/libSystem.tbd").is_file() {
            return Ok(candidate);
        }
    }
    Err(
        "linking a macOS program needs the system library interfaces from an SDK, \
         and none was found: install the command line tools (`xcode-select --install`) \
         or set KODE_SDKROOT to an SDK directory"
            .to_string(),
    )
}

/// A fingerprint of the SDK: its path and the timestamp of its linker stubs. A
/// system update changes the stamp and a stale copy is never reused.
fn stamp_of(sdk: &Path) -> Result<String, String> {
    let lib = sdk.join("usr/lib/libSystem.tbd");
    let meta =
        std::fs::metadata(&lib).map_err(|e| format!("cannot read {}: {e}", lib.display()))?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // FNV-1a over the path and the timestamp: eight hex digits, no dependency,
    // and stable across runs on the same machine.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in sdk
        .to_string_lossy()
        .as_bytes()
        .iter()
        .chain(&modified.to_le_bytes())
    {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Ok(format!("{hash:016x}"))
}

fn cache_dir(stamp: &str) -> PathBuf {
    if let Some(dir) = std::env::var_os("KODE_CACHE_DIR") {
        return PathBuf::from(dir).join(format!("sysroot-{stamp}"));
    }
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("kode").join(format!("sysroot-{stamp}"))
}

/// Copy the SDK's stubs into `dir`, leaving out the architectures LLVM cannot
/// parse. Written into a temporary sibling and renamed, so a crashed or
/// concurrent build never leaves a half-copied interface behind.
fn write_interface(sdk: &Path, dir: &Path) -> Result<(), String> {
    let staging = dir.with_extension(format!("tmp{}", std::process::id()));
    let lib = staging.join("MacOSX.sdk/usr/lib");
    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    std::fs::create_dir_all(&lib).map_err(|e| format!("cannot create {}: {e}", lib.display()))?;
    let source = sdk.join("usr/lib");
    let mut copied = 0usize;
    let entries =
        std::fs::read_dir(&source).map_err(|e| format!("cannot read {}: {e}", source.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().map(|e| e != "tbd").unwrap_or(true) {
            continue;
        }
        let name = match path.file_name() {
            Some(n) => n.to_owned(),
            None => continue,
        };
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        std::fs::write(lib.join(name), filter(&text))
            .map_err(|e| format!("cannot write into {}: {e}", lib.display()))?;
        copied += 1;
    }
    if copied == 0 {
        return Err(format!("{} holds no linker stubs", source.display()));
    }
    if let Some(parent) = dir.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::rename(&staging, dir).map_err(|e| format!("cannot install {}: {e}", dir.display()))?;
    Ok(())
}

/// Remove the architecture spellings LLVM's TAPI reader does not know, and repair
/// the list punctuation left behind (`[ a, , b ]`).
fn filter(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut kept = line.to_string();
        for prefix in UNPARSED_ARCH_PREFIXES {
            while let Some(at) = kept.find(prefix) {
                let start = kept[..at].trim_end_matches([' ', ',']).len();
                let end = kept[at..]
                    .find(|c: char| {
                        !(c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
                    })
                    .map(|i| at + i)
                    .unwrap_or(kept.len());
                kept.replace_range(start..end, "");
            }
        }
        kept = tidy_lists(&kept);
        out.push_str(kept.trim_end());
        out.push('\n');
    }
    out
}

/// `[ a, , b ]` → `[ a, b ]`, `[ , b ]` → `[ b ]`, `[ a, ]` → `[ a ]`.
fn tidy_lists(line: &str) -> String {
    let mut text = line.to_string();
    loop {
        let next = text
            .replace(", ,", ",")
            .replace("[,", "[")
            .replace(", ]", "]")
            .replace(",  ,", ",");
        if next == text {
            return text;
        }
        text = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_architecture_llvm_cannot_parse_is_dropped_and_the_list_stays_valid() {
        // The shape of a real stub: the target list wraps, and both lines name the
        // architecture LLVM's TAPI reader does not know.
        let input = "targets:         [ x86_64-macos, x86_64-maccatalyst, arm64e-macos, \n                   arm64e.x1-macos, arm64e.x1-maccatalyst ]\ninstall-name:    '/usr/lib/libSystem.B.dylib'\n";
        let out = filter(input);
        assert!(!out.contains("arm64e.x1"), "{out}");
        assert!(out.contains("x86_64-macos"), "{out}");
        assert!(out.contains("arm64e-macos"), "{out}");
        assert!(!out.contains(", ]"), "{out}");
        assert!(!out.contains(", ,"), "{out}");
        assert_eq!(out.matches(']').count(), 1, "{out}");
        assert!(out.ends_with("dylib'\n"), "{out}");
    }

    #[test]
    fn a_stub_without_that_architecture_is_unchanged_apart_from_whitespace() {
        let input = "targets: [ arm64-macos ]\n";
        assert_eq!(filter(input), "targets: [ arm64-macos ]\n");
    }

    #[test]
    fn a_non_macho_target_is_refused_rather_than_guessed() {
        let linux = *kode_target::TargetSpec::by_name("linux-x64").unwrap();
        let err = system_interface(&linux).unwrap_err();
        assert!(err.contains("not a Mach-O target"), "{err}");
    }
}
