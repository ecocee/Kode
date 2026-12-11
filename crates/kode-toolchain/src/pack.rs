//! Runtime packs: the archives and linker resources for a non-native target.
//!
//! A pack is a directory with a `pack.toml` describing what it is, and the files
//! it needs. Installing one is a copy into the installation's `lib/kode/runtimes`
//! with a manifest check before and a digest check after, so a build never links
//! a pack that was edited by hand or fetched from the wrong place.
//!
//! The manifest is a flat `key = value` file on purpose: a build tool that runs
//! before anything is installed should not need a document parser, and every
//! field here is a single line.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::{runtimes_dir, sha256};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pack {
    /// Canonical target name, e.g. `linux-x64`.
    pub name: String,
    /// The triple this pack's code and archives were built for.
    pub triple: String,
    /// Runtime ABI version the archives were built with.
    pub abi: String,
    /// The full layout record, so a pack cannot be silently mismatched with the
    /// compiler that would emit another record.
    pub layout: String,
    /// Minimum system version the target supports, free text for the report.
    pub min_os: String,
    /// Oldest Kode compiler that can use this pack.
    pub kode_min: String,
    /// `verified` when the pack's target links and has been exercised, or the
    /// reason it is not usable yet. A pack that is not `verified` cannot be
    /// installed: shipping one as a target would promise support that no test
    /// backs.
    pub status: String,
    /// Archives to link, in order.
    pub archives: Vec<String>,
    /// Optional directory of startup objects and system libraries.
    pub sysroot: Option<String>,
    /// Digest per file, keyed by relative path.
    pub digests: BTreeMap<String, String>,
}

impl Pack {
    /// Read and validate `dir/pack.toml`, and check every digest it claims.
    pub fn read(dir: &Path) -> Result<Pack, String> {
        let manifest = dir.join("pack.toml");
        let text = std::fs::read_to_string(&manifest)
            .map_err(|e| format!("cannot read {}: {e}", manifest.display()))?;
        let pack = Pack::parse(&text)?;
        if pack.status != "verified" {
            return Err(format!(
                "pack `{}` is marked `{}`, so it is not a target this build can use",
                pack.name, pack.status
            ));
        }
        pack.verify(dir)?;
        Ok(pack)
    }

    pub fn parse(text: &str) -> Result<Pack, String> {
        let mut fields: BTreeMap<String, String> = BTreeMap::new();
        let mut digests: BTreeMap<String, String> = BTreeMap::new();
        for (number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line.split_once('=').ok_or_else(|| {
                format!("pack.toml line {} is not `key = value`: {line}", number + 1)
            })?;
            let key = key.trim().to_string();
            let value = value.trim().trim_matches('"').to_string();
            if let Some(file) = key.strip_prefix("sha256.") {
                digests.insert(file.to_string(), value);
            } else {
                fields.insert(key, value);
            }
        }
        let get = |name: &str| -> Result<String, String> {
            fields
                .get(name)
                .cloned()
                .ok_or_else(|| format!("pack.toml has no `{name}`"))
        };
        let archives: Vec<String> = get("archives")?
            .split(',')
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty())
            .collect();
        if archives.is_empty() {
            return Err("pack.toml lists no archives".to_string());
        }
        let pack = Pack {
            name: get("name")?,
            triple: get("triple")?,
            abi: get("abi")?,
            layout: get("layout")?,
            min_os: fields.get("min_os").cloned().unwrap_or_default(),
            kode_min: fields
                .get("kode_min")
                .cloned()
                .unwrap_or_else(|| "0.0.0".to_string()),
            status: fields
                .get("status")
                .cloned()
                .unwrap_or_else(|| "verified".to_string()),
            archives,
            sysroot: fields.get("sysroot").cloned().filter(|s| !s.is_empty()),
            digests,
        };
        pack.check_shape()?;
        Ok(pack)
    }

    /// Paths in a pack are relative and stay inside it. This is the check that
    /// makes a hand-edited or hostile manifest harmless: no `..`, no absolute
    /// path, no drive letter.
    fn check_shape(&self) -> Result<(), String> {
        let paths = self
            .archives
            .iter()
            .chain(self.sysroot.iter())
            .chain(self.digests.keys());
        for path in paths {
            let looks_absolute = path.starts_with('/')
                || path.starts_with('\\')
                || path.contains(':')
                || Path::new(path).is_absolute();
            if looks_absolute {
                return Err(format!("pack.toml names an absolute path: {path}"));
            }
            for part in Path::new(path).components() {
                if !matches!(part, std::path::Component::Normal(_)) {
                    return Err(format!(
                        "pack.toml names a path that leaves the pack: {path}"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Every file the manifest promises is present and has the digest it claims.
    pub fn verify(&self, dir: &Path) -> Result<(), String> {
        for archive in &self.archives {
            let path = dir.join(archive);
            let bytes =
                std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            let claimed = self.digests.get(archive).ok_or_else(|| {
                format!("pack.toml has no `sha256.{archive}`, so the pack cannot be trusted")
            })?;
            let actual = sha256::hex(&bytes);
            if !sha256::equal(claimed, &actual) {
                return Err(format!(
                    "{} does not match its digest: pack.toml says {claimed}, the file is {actual}",
                    path.display()
                ));
            }
        }
        if let Some(sysroot) = &self.sysroot {
            let path = dir.join(sysroot);
            if !path.is_dir() {
                return Err(format!(
                    "pack.toml names a sysroot at {sysroot} but there is no directory there"
                ));
            }
        }
        Ok(())
    }

    /// Does this pack fit the compiler that is asking?
    ///
    /// Checked before code generation, not after: a pack built for another ABI
    /// would produce a binary whose lists are indexed with the wrong offsets.
    pub fn compatible(&self, compiler: &str, abi: &str, layout: &str) -> Result<(), String> {
        if self.abi != abi {
            return Err(format!(
                "pack `{}` is for runtime ABI {} and this compiler emits ABI {abi}",
                self.name, self.abi
            ));
        }
        if self.layout != layout {
            return Err(format!(
                "pack `{}` was built with layout `{}` but this compiler emits `{layout}`",
                self.name, self.layout
            ));
        }
        if version_less(compiler, &self.kode_min) {
            return Err(format!(
                "pack `{}` needs Kode {} or newer and this is {compiler}",
                self.name, self.kode_min
            ));
        }
        Ok(())
    }

    /// Write the manifest for `dir`, with digests taken from the files present.
    /// Used by the release job, and by `kode target add --from`.
    pub fn write(dir: &Path, mut pack: Pack) -> Result<(), String> {
        pack.digests.clear();
        for archive in &pack.archives {
            let bytes = std::fs::read(dir.join(archive))
                .map_err(|e| format!("cannot read {}: {e}", archive))?;
            pack.digests.insert(archive.clone(), sha256::hex(&bytes));
        }
        let mut text = String::new();
        for (key, value) in [
            ("name", &pack.name),
            ("triple", &pack.triple),
            ("abi", &pack.abi),
            ("layout", &pack.layout),
            ("min_os", &pack.min_os),
            ("kode_min", &pack.kode_min),
            ("status", &pack.status),
        ] {
            if !value.is_empty() {
                text.push_str(&format!("{key} = {value}\n"));
            }
        }
        text.push_str(&format!("archives = {}\n", pack.archives.join(", ")));
        if let Some(sysroot) = &pack.sysroot {
            text.push_str(&format!("sysroot = {sysroot}\n"));
        }
        for (file, digest) in &pack.digests {
            text.push_str(&format!("sha256.{file} = {digest}\n"));
        }
        std::fs::write(dir.join("pack.toml"), text)
            .map_err(|e| format!("cannot write pack.toml: {e}"))
    }

    /// Install into the managed runtimes directory, atomically.
    ///
    /// The pack is copied to a dot-prefixed sibling first and renamed into place,
    /// so an interrupted install leaves no half-pack that a later build would
    /// find and link.
    pub fn install(&self, source: &Path, force: bool) -> Result<PathBuf, String> {
        let root = runtimes_dir().ok_or_else(|| {
            "this `kode` is not a managed installation (it has no lib/kode directory), \
             so it has nowhere to put a target pack; set KODE_HOME to an installation root"
                .to_string()
        })?;
        std::fs::create_dir_all(&root)
            .map_err(|e| format!("cannot create {}: {e}", root.display()))?;
        let dest = root.join(&self.name);
        if dest.exists() {
            if !force {
                return Err(format!(
                    "the `{}` pack is already installed in {}; remove it first or pass --force",
                    self.name,
                    dest.display()
                ));
            }
            std::fs::remove_dir_all(&dest)
                .map_err(|e| format!("cannot replace {}: {e}", dest.display()))?;
        }
        let staging = root.join(format!(".{}.tmp{}", self.name, std::process::id()));
        if staging.exists() {
            let _ = std::fs::remove_dir_all(&staging);
        }
        copy_tree(source, &staging)?;
        match std::fs::rename(&staging, &dest) {
            Ok(()) => Ok(dest),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&staging);
                Err(format!("cannot install into {}: {e}", dest.display()))
            }
        }
    }

    /// Remove an installed pack, and nothing else.
    pub fn remove(name: &str) -> Result<PathBuf, String> {
        let root = runtimes_dir().ok_or_else(|| "not a managed installation".to_string())?;
        let dest = root.join(name);
        if !dest.starts_with(&root) || !dest.is_dir() {
            return Err(format!("no `{name}` pack is installed"));
        }
        let pack_toml = dest.join("pack.toml");
        if !pack_toml.is_file() {
            return Err(format!(
                "{} has no pack.toml, so it is not a pack this command installed",
                dest.display()
            ));
        }
        std::fs::remove_dir_all(&dest)
            .map_err(|e| format!("cannot remove {}: {e}", dest.display()))?;
        Ok(dest)
    }

    /// Every installed pack, read without failing on one bad directory.
    pub fn installed() -> Vec<(PathBuf, Result<Pack, String>)> {
        let mut out = Vec::new();
        let Some(root) = runtimes_dir() else {
            return out;
        };
        let Ok(entries) = std::fs::read_dir(&root) else {
            return out;
        };
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for dir in dirs {
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.starts_with('.') {
                continue;
            }
            out.push((dir.clone(), Pack::read(&dir)));
        }
        out
    }
}

/// Copy a directory tree, refusing anything that is not a regular file or a
/// directory: a pack with a symlink or a device node in it is not a pack.
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("cannot create {}: {e}", to.display()))?;
    let entries =
        std::fs::read_dir(from).map_err(|e| format!("cannot read {}: {e}", from.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = match path.file_name() {
            Some(n) => n.to_owned(),
            None => continue,
        };
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let dest = to.join(&name);
        if meta.is_symlink() {
            return Err(format!(
                "{} is a symlink; packs contain regular files only",
                path.display()
            ));
        }
        if meta.is_dir() {
            copy_tree(&path, &dest)?;
        } else if meta.is_file() {
            std::fs::copy(&path, &dest)
                .map_err(|e| format!("cannot copy {}: {e}", path.display()))?;
        } else {
            return Err(format!("{} is not a regular file", path.display()));
        }
    }
    Ok(())
}

/// `a < b`, for dotted versions with an optional leading `>=`. Missing parts are
/// zeros, so `0.4` and `0.4.0` compare equal.
fn version_less(a: &str, b: &str) -> bool {
    let parse = |text: &str| -> Vec<u64> {
        text.trim_start_matches(['>', '=', ' '])
            .split('.')
            .map(|part| {
                part.chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse()
                    .unwrap_or(0)
            })
            .collect()
    };
    let (a, b) = (parse(a), parse(b));
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x < y;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
name = linux-x64
triple = x86_64-unknown-linux-gnu
abi = 0006
layout = kode-layout/abi=0006/layout=3/hdr=16/rc=0/kind=8/refmask=16/weakmask=24/weakrc=32/field=40/mask=bitset64/ext=16/list=list-v1/len=16/cap=24/data=32/map=map-v1/mapptr=16
min_os = glibc-2.17
kode_min = 0.3.6
archives = libkode_rt.a
sysroot = sysroot
sha256.libkode_rt.a = 00
";

    #[test]
    fn a_manifest_reads_back_field_by_field() {
        let pack = Pack::parse(SAMPLE).unwrap();
        assert_eq!(pack.name, "linux-x64");
        assert_eq!(pack.triple, "x86_64-unknown-linux-gnu");
        assert_eq!(pack.archives, ["libkode_rt.a"]);
        assert_eq!(pack.sysroot.as_deref(), Some("sysroot"));
        assert_eq!(pack.digests["libkode_rt.a"], "00");
    }

    #[test]
    fn a_path_that_leaves_the_pack_is_refused() {
        let text = SAMPLE.replace("archives = libkode_rt.a", "archives = ../../etc/passwd");
        let err = Pack::parse(&text).unwrap_err();
        assert!(err.contains("leaves the pack"), "{err}");
    }

    #[test]
    fn an_absolute_path_is_refused() {
        let text = SAMPLE.replace("archives = libkode_rt.a", "archives = /usr/lib/libc.a");
        let err = Pack::parse(&text).unwrap_err();
        assert!(err.contains("absolute"), "{err}");
    }

    #[test]
    fn a_pack_for_another_abi_is_refused_before_code_generation() {
        let pack = Pack::parse(SAMPLE).unwrap();
        assert!(pack
            .compatible("0.3.6", "0006", kode_target::LAYOUT_TAG)
            .is_ok());
        let err = pack.compatible("0.3.6", "0007", kode_target::LAYOUT_TAG);
        assert!(err.unwrap_err().contains("ABI 0007"));
        let err = pack.compatible("0.3.6", "0006", "kode-layout/abi=0006/list=list-v2");
        assert!(err.unwrap_err().contains("layout"));
    }

    #[test]
    fn a_pack_that_needs_a_newer_compiler_is_refused() {
        let pack = Pack::parse(SAMPLE).unwrap();
        let err = pack.compatible("0.3.5", "0006", kode_target::LAYOUT_TAG);
        assert!(err.unwrap_err().contains("needs Kode 0.3.6"), "ok");
        assert!(!version_less("0.3.6", "0.3.6"));
        assert!(version_less("0.3.6", "0.4"));
        assert!(version_less("0.3.6", "0.10.0"));
    }

    #[test]
    fn a_pack_marked_unverified_cannot_be_read_or_installed() {
        let dir = std::env::temp_dir().join(format!("kode-pack-status-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("libkode_rt.a"), b"archive bytes").unwrap();
        let digest = sha256::hex(b"archive bytes");
        let text = SAMPLE.replace(
            "sha256.libkode_rt.a = 00",
            &format!("status = unverified\nsha256.libkode_rt.a = {digest}"),
        );
        std::fs::write(dir.join("pack.toml"), text).unwrap();
        let err = Pack::read(&dir).unwrap_err();
        assert!(err.contains("unverified"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_manifest_without_a_status_counts_as_verified() {
        let pack = Pack::parse(SAMPLE).unwrap();
        assert_eq!(pack.status, "verified");
    }

    #[test]
    fn a_digest_that_does_not_match_fails_verification() {
        let dir = std::env::temp_dir().join(format!("kode-pack-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("libkode_rt.a"), b"not the archive").unwrap();
        let pack = Pack::parse(SAMPLE).unwrap();
        let err = pack.verify(&dir).unwrap_err();
        assert!(err.contains("does not match its digest"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writing_a_manifest_records_the_digest_it_computed() {
        let dir = std::env::temp_dir().join(format!("kode-pack-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("libkode_rt.a"), b"archive bytes").unwrap();
        let mut pack = Pack::parse(SAMPLE).unwrap();
        pack.sysroot = None;
        Pack::write(&dir, pack).unwrap();
        let reread = Pack::read(&dir).unwrap();
        assert_eq!(
            reread.digests["libkode_rt.a"],
            sha256::hex(b"archive bytes")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
