//! What a link through MinGW-w64 GCC needs on Windows beyond the usual flags.
//!
//! **LLD instead of GNU ld.** GNU ld's PE script keeps all unwind data, and that
//! data refers to every function, so `--gc-sections` removes almost nothing. LLD
//! drops the unwind data of a function with the function. It ships in the LLVM
//! package that already provides clang (ADR 0068).
//!
//! **MinGW-w64 under a path that contains a space.**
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

const LLD: &str = "ld.lld.exe";

/// The options that make GCC link with LLD, when there is one: beside clang
/// first, since winget does not put LLVM on PATH, then on PATH. Without it GCC
/// uses its own linker and the program is only larger.
pub(crate) fn lld_args() -> Vec<OsString> {
    let clang = crate::Codegen::resolve().program;
    let beside = clang.parent().map(Path::to_path_buf);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some(dir) = find_lld(beside.into_iter().chain(std::env::split_paths(&path))) else {
        return Vec::new();
    };
    let mut search = OsString::from("-B");
    search.push(dir);
    vec!["-fuse-ld=lld".into(), search]
}

fn find_lld(mut dirs: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    // A bare `clang` has an empty parent, which would mean the current folder.
    dirs.find(|dir| dir.is_absolute() && dir.join(LLD).is_file())
}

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
    fn lld_is_found_in_the_first_absolute_folder_that_has_it() {
        let dir = std::env::temp_dir().join(format!("kode lld {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(LLD), b"").unwrap();
        let dirs = [PathBuf::new(), dir.join("missing"), dir.clone()];
        let found = find_lld(dirs.into_iter());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, Some(dir));
        assert_eq!(find_lld([PathBuf::new()].into_iter()), None);
    }

    #[test]
    fn a_missing_driver_adds_nothing() {
        assert_eq!(spaced_path_args(Path::new("no-such-gcc-anywhere")), None);
    }
}
