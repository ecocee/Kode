//! Git package dependencies.
//!
//! A Git dependency is pinned to one commit in `kode.toml`. The compiler shells
//! out to `git` (never links a Git library), checks the commit out into a cache
//! and reuses that checkout when it is still clean at the pinned revision. The
//! cache key is the SHA-256 of the URL, so a URL with credentials is not written
//! into a path. See ADR 0059.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use kode_diagnostics::Diagnostic;
use kode_toolchain::sha256;

static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

/// The folder that holds downloaded Git checkouts.
pub fn cache_dir() -> Result<PathBuf, Diagnostic> {
    if let Some(dir) = std::env::var_os("KODE_PACKAGE_CACHE").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    if let Some(dir) = std::env::var_os("XDG_CACHE_HOME").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir).join("kode/packages"));
    }
    if let Some(dir) = std::env::var_os("LOCALAPPDATA").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir).join("kode/packages"));
    }
    if let Some(home) = std::env::var_os("HOME").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(home).join(".cache/kode/packages"));
    }
    Err(source_error(
        "cannot find a cache folder for Git dependencies",
        "set KODE_PACKAGE_CACHE to a writable folder",
    ))
}

/// A full commit id: 40 hex characters for SHA-1 repositories, 64 for SHA-256.
pub fn valid_rev(rev: &str) -> bool {
    (rev.len() == 40 || rev.len() == 64) && rev.chars().all(|c| c.is_ascii_hexdigit())
}

/// Ensure the package at `url` is checked out at `rev` in the cache.
pub fn checkout(url: &str, rev: &str) -> Result<PathBuf, Diagnostic> {
    if !valid_rev(rev) {
        return Err(source_error(
            format!("Git dependency `{url}` has an invalid revision `{rev}`"),
            "pin a full commit hash (40 hex characters) in `kode.toml`",
        ));
    }
    let rev = rev.to_ascii_lowercase();
    let cache = cache_dir()?;
    let dir = cache
        .join("git")
        .join(sha256::hex(url.as_bytes()))
        .join(&rev);
    if dir.is_dir() {
        verify(&dir, url, &rev)?;
        return Ok(dir);
    }
    let parent = dir
        .parent()
        .ok_or_else(|| source_error("invalid package cache path", "set KODE_PACKAGE_CACHE"))?;
    std::fs::create_dir_all(parent).map_err(|e| {
        source_error(
            format!("cannot create package cache {}: {e}", parent.display()),
            "set KODE_PACKAGE_CACHE to a writable folder",
        )
    })?;
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".tmp-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| {
        source_error(
            format!("cannot create a temporary checkout {}: {e}", tmp.display()),
            "set KODE_PACKAGE_CACHE to a writable folder",
        )
    })?;

    let cloned = run_git(&tmp, &["clone", "--quiet", "--no-checkout", url, "."]);
    if let Err(why) = cloned {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(source_error(
            format!("cannot fetch Git dependency `{url}`: {why}"),
            "check the URL and network access, or use a cached checkout offline",
        ));
    }
    let checked_out = run_git(&tmp, &["checkout", "--quiet", "--detach", &rev]);
    if checked_out.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(source_error(
            format!("Git dependency `{url}` has no revision `{rev}`"),
            "check the commit hash in `kode.toml`; fetch the revision or update the pin",
        ));
    }
    if let Err(err) = verify(&tmp, url, &rev) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(err);
    }
    match std::fs::rename(&tmp, &dir) {
        Ok(()) => Ok(dir),
        Err(_) if dir.is_dir() => {
            let _ = std::fs::remove_dir_all(&tmp);
            verify(&dir, url, &rev)?;
            Ok(dir)
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp);
            Err(source_error(
                format!("cannot store Git dependency in {}: {e}", dir.display()),
                "set KODE_PACKAGE_CACHE to a writable folder",
            ))
        }
    }
}

fn verify(dir: &Path, url: &str, rev: &str) -> Result<(), Diagnostic> {
    let head = run_git(dir, &["rev-parse", "HEAD"]).map_err(|why| {
        source_error(
            format!("cached Git dependency `{url}` is unreadable: {why}"),
            format!("remove {} and run `kode install` again", dir.display()),
        )
    })?;
    if !sha256::equal(&head, rev) {
        return Err(source_error(
            format!(
                "cached Git dependency `{url}` is at {}, not the pinned revision {rev}",
                head.trim()
            ),
            format!("remove {} and run `kode install` again", dir.display()),
        ));
    }
    let dirty = run_git(dir, &["status", "--porcelain"]).map_err(|why| {
        source_error(
            format!("cached Git dependency `{url}` is unreadable: {why}"),
            format!("remove {} and run `kode install` again", dir.display()),
        )
    })?;
    if !dirty.trim().is_empty() {
        return Err(source_error(
            format!("cached Git dependency `{url}` was modified after checkout"),
            format!(
                "remove {} and run `kode install` again; do not edit cached packages",
                dir.display()
            ),
        ));
    }
    Ok(())
}

fn run_git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("git exited with {}", output.status)
        } else {
            stderr
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub(crate) fn source_error(message: impl Into<String>, help: impl Into<String>) -> Diagnostic {
    Diagnostic::error("E0418", message.into(), Default::default()).with_help(help.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revisions_are_full_commit_hashes() {
        assert!(valid_rev(&"a".repeat(40)));
        assert!(valid_rev(&"A".repeat(64)));
        assert!(!valid_rev("main"));
        assert!(!valid_rev(&"a".repeat(39)));
        assert!(!valid_rev(&"g".repeat(40)));
    }
}
