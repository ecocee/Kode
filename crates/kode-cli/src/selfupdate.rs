use std::process::Command;

use crate::args::Options;
use crate::style;

const REPO: &str = "ecocee/Kode";

pub fn run(opts: &Options) -> Result<u8, String> {
    let on = style::on_stdout();
    let current = crate::VERSION;
    println!("kode {current}");
    let latest = latest_tag().map_err(|e| format!("cannot reach GitHub: {e}"))?;
    let latest_norm = latest.trim_start_matches('v');
    if !newer(latest_norm, current) {
        println!("{}", style::green(on, "already up to date"));
        return Ok(0);
    }
    println!(
        "{} a newer release is available: {latest} (you have {current})",
        style::bold(on, "note:")
    );
    println!("  https://github.com/{REPO}/releases/tag/{latest}");
    if !opts.apply {
        println!(
            "{}",
            style::dim(
                on,
                "run `kode self-update --apply` to install it, or re-run the one-line installer"
            )
        );
        return Ok(0);
    }
    // Apply: hand off to the platform installer. We never replace the binary
    // in place; the installer owns that and keeps the previous version.
    #[cfg(unix)]
    {
        let status = Command::new("sh")
            .args([
                "-c",
                "curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/main/install.sh | sh -s -- --update",
            ])
            .status()
            .map_err(|e| format!("cannot run the installer: {e}"))?;
        Ok(if status.success() { 0 } else { 1 })
    }
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| format!("cannot locate kode.exe: {e}"))?;
        let old = old_exe_path(&exe, current);
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&exe, &old)
            .map_err(|e| format!("cannot move running binary to {}: {e}", old.display()))?;
        let ps = "& ([scriptblock]::Create((irm https://kode.ecocee.in/install.ps1))) -Update";
        let status = Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", ps])
            .status();
        let ok = match status {
            Ok(s) if s.success() && exe.is_file() => true,
            Ok(s) => {
                let _ = std::fs::rename(&old, &exe);
                return Err(format!(
                    "installer exited with {s}; restored {}",
                    exe.display()
                ));
            }
            Err(e) => {
                let _ = std::fs::rename(&old, &exe);
                return Err(format!("cannot run powershell installer: {e}"));
            }
        };
        if ok {
            println!(
                "{} previous binary saved as {} (cleaned up on next run)",
                style::dim(on, "note:"),
                old.display()
            );
        }
        Ok(0)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = opts;
        Err("self-update --apply is not supported on this platform".into())
    }
}

fn latest_tag() -> Result<String, String> {
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "10",
            "-H",
            "Accept: application/vnd.github+json",
            &format!("https://api.github.com/repos/{REPO}/releases/latest"),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).to_string());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    // Minimal JSON scrape, no dependency on a JSON crate.
    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix("\"tag_name\"") {
            let rest = rest.trim_start_matches(|c: char| c == ':' || c.is_whitespace());
            let rest = rest.trim_start_matches('"');
            if let Some(end) = rest.find('"') {
                return Ok(rest[..end].to_string());
            }
        }
    }
    Err("no tag_name in response".into())
}

fn newer(latest: &str, current: &str) -> bool {
    // Compare dotted numeric versions; prerelease suffixes sort lower.
    let parse = |v: &str| -> (Vec<u64>, String) {
        let (num, suf) = match v.split_once('-') {
            Some((n, s)) => (n, s.to_string()),
            None => (v, String::new()),
        };
        let parts = num
            .split('.')
            .filter_map(|p| p.parse::<u64>().ok())
            .collect();
        (parts, suf)
    };
    let (a, sa) = parse(latest);
    let (b, sb) = parse(current);
    if a != b {
        return a > b;
    }
    // A release (no suffix) is newer than any prerelease of the same numbers.
    sa.is_empty() && !sb.is_empty()
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn old_exe_path(exe: &std::path::Path, version: &str) -> std::path::PathBuf {
    exe.with_file_name(format!("kode.exe.{version}.old"))
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn cleanup_old_exes_in(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with("kode.exe.") && name.ends_with(".old") {
            let _ = std::fs::remove_file(&path);
        }
    }
}

pub(crate) fn cleanup_old_exes() {
    #[cfg(windows)]
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
    {
        cleanup_old_exes_in(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::{cleanup_old_exes_in, old_exe_path};

    #[test]
    fn old_exe_path_embeds_version() {
        let exe = std::path::Path::new("C:\\Program Files\\Kode\\kode.exe");
        let old = old_exe_path(exe, "0.3.17");
        assert_eq!(
            old.file_name().and_then(|n| n.to_str()),
            Some("kode.exe.0.3.17.old")
        );
    }

    #[test]
    fn cleanup_old_exes_removes_only_matching_backups() {
        let dir = std::env::temp_dir().join(format!("kode-selfupdate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("kode.exe"), b"new").unwrap();
        std::fs::write(dir.join("kode.exe.0.3.16.old"), b"old16").unwrap();
        std::fs::write(dir.join("kode.exe.0.3.17.old"), b"old17").unwrap();
        std::fs::write(dir.join("notes.txt"), b"keep").unwrap();

        cleanup_old_exes_in(&dir);

        assert!(dir.join("kode.exe").is_file());
        assert!(dir.join("notes.txt").is_file());
        assert!(!dir.join("kode.exe.0.3.16.old").exists());
        assert!(!dir.join("kode.exe.0.3.17.old").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
