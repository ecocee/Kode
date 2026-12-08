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
        let _ = opts;
        Err("self-update --apply is not yet supported on Windows; run install.ps1 -Update".into())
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
