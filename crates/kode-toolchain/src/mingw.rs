//! A workaround for MinGW-w64 installed under a path that contains a space.
//!
//! GCC adds `default-manifest.o` to every link through a spec that does not
//! quote the path it finds. Under `C:\Users\First Last\...`, where winget puts
//! WinLibs, `ld` receives two halves of one path and the link fails with
//! `cannot find C:/Users/First`. GCC resolves its own location to the long path,
//! so starting it by its short (8.3) name does not help. A `-B` directory is
//! searched first and used as written, so the same folder in its short form
//! gives the spec a path without a space.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;

const MANIFEST: &str = "default-manifest.o";

/// `-B<short folder>` when `gcc` would pass a manifest path with a space in it,
/// and nothing otherwise. Nothing is also the answer when the volume has no
/// short names: the link then reports GCC's own error, as it did before.
pub(crate) fn spaced_path_args(gcc: &Path) -> Option<OsString> {
    let out = Command::new(gcc)
        .arg(format!("-print-file-name={MANIFEST}"))
        .output()
        .ok()?;
    let found = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
    // GCC echoes the bare name back when it has no such file.
    if !has_space(&found) || !found.is_file() {
        return None;
    }
    let dir = short_path(found.parent()?).filter(|dir| !has_space(dir))?;
    let mut arg = OsString::from("-B");
    arg.push(dir);
    Some(arg)
}

fn has_space(path: &Path) -> bool {
    path.as_os_str().encode_wide().any(|unit| unit == 0x20)
}

/// The 8.3 form of an existing path.
fn short_path(path: &Path) -> Option<PathBuf> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetShortPathNameW(long: *const u16, short: *mut u16, len: u32) -> u32;
    }
    let long: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut short = vec![0u16; 1024];
    // SAFETY: `long` is NUL-terminated, and `short` is writable for the length
    // passed. The call writes at most that many units.
    let len = unsafe { GetShortPathNameW(long.as_ptr(), short.as_mut_ptr(), short.len() as u32) };
    let len = len as usize;
    // Zero is an error; a value past the buffer is the size it would have needed.
    if len == 0 || len >= short.len() {
        return None;
    }
    short.truncate(len);
    Some(OsString::from_wide(&short).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_path_names_the_same_folder_without_a_space() {
        let dir = std::env::temp_dir().join(format!("kode short path {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("marker"), b"").unwrap();
        let short = short_path(&dir);
        let same = short.as_ref().map(|s| s.join("marker").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(same, Some(true), "{short:?}");
        // A volume with 8.3 names turned off returns the long path unchanged,
        // which `spaced_path_args` refuses.
        let name = short.unwrap().file_name().unwrap().to_os_string();
        assert!(!has_space(Path::new(&name)) || name == dir.file_name().unwrap());
    }

    #[test]
    fn a_missing_driver_adds_nothing() {
        assert_eq!(spaced_path_args(Path::new("no-such-gcc-anywhere")), None);
    }
}
