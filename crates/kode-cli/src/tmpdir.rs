//! Temporary folders that only this process can read.
//!
//! A build writes an object file, a runtime archive and an executable. Those
//! paths used to be `kode-<tag>-<pid>` under the shared temp directory, which a
//! second process (or another user on a multi-user machine) can predict and
//! pre-create: `create_dir_all` then succeeds on the attacker's directory and the
//! build writes into it, following any symlink already there.
//!
//! So: create the folder ourselves with `create_dir`, which fails if anything
//! exists, add a random suffix so the name cannot be guessed, and make it
//! owner-only. Every caller removes it when it is done.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Make a temporary folder that no other process can get into.
pub fn private_dir(tag: &str) -> Result<PathBuf, String> {
    let base = std::env::temp_dir();
    let mut last = String::new();
    for attempt in 0..32u32 {
        let name = format!("kode-{tag}-{}-{}", std::process::id(), entropy(attempt));
        let dir = base.join(name);
        match std::fs::create_dir(&dir) {
            Ok(()) => {
                restrict(&dir)?;
                return Ok(dir);
            }
            // Somebody already owns that name: try another, never reuse it.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                last = e.to_string();
                continue;
            }
            Err(e) => return Err(format!("cannot make a temporary folder: {e}")),
        }
    }
    Err(format!("cannot make a temporary folder: {last}"))
}

#[cfg(unix)]
fn restrict(dir: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("cannot secure the temporary folder {}: {e}", dir.display()))
}

#[cfg(not(unix))]
fn restrict(_dir: &std::path::Path) -> Result<(), String> {
    // A private directory under the per-user temp folder is what Windows gives
    // us; an explicit ACL would need a crate for no additional protection here.
    Ok(())
}

/// Clock nanoseconds, mixed with a counter and the pid, so two builds starting in
/// the same nanosecond still pick different names.
fn entropy(attempt: u32) -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let pid = std::process::id() as u64;
    // splitmix64 finalizer: cheap, no dependency, and spreads the low bits of a
    // clock that often advances in coarse steps.
    let mut z = nanos ^ (pid << 32) ^ attempt as u64;
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_folder_is_created_and_is_not_reused() {
        let a = private_dir("test").unwrap();
        let b = private_dir("test").unwrap();
        assert!(a.is_dir());
        assert_ne!(a, b, "two builds must never share a folder");
        std::fs::remove_dir_all(&a).unwrap();
        std::fs::remove_dir_all(&b).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = private_dir("perm").unwrap();
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "mode was {:o}", mode & 0o777);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
