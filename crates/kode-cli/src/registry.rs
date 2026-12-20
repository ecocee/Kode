//! Registry package sources.
//!
//! A registry dependency names a base URL and an exact version. The compiler
//! fetches `<base>/<name>/<version>.toml`, reads the archive name and SHA-256,
//! downloads the archive with `curl`, verifies it, extracts it with `tar` and
//! keeps the result in the package cache. See ADR 0060.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use kode_diagnostics::Diagnostic;
use kode_toolchain::sha256;

use crate::git_dep::source_error;

static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

struct Metadata {
    archive: String,
    sha256: String,
}

/// Fetch a registry package, or reuse a verified cached checkout.
pub fn fetch(url: &str, name: &str, version: &str) -> Result<(PathBuf, String), Diagnostic> {
    let base = url.trim_end_matches('/');
    let cache = crate::git_dep::cache_dir()?;
    let key = sha256::hex(base.as_bytes());
    let root = cache.join("registry").join(key).join(name).join(version);
    let meta_file = root.join("metadata.toml");
    let meta = if meta_file.is_file() {
        let text = std::fs::read_to_string(&meta_file).map_err(|e| {
            source_error(
                format!(
                    "cannot read cached registry metadata {}: {e}",
                    meta_file.display()
                ),
                format!("remove {} and run `kode install` again", root.display()),
            )
        })?;
        parse_metadata(&text, name, version)?
    } else {
        std::fs::create_dir_all(&root).map_err(|e| {
            source_error(
                format!("cannot create package cache {}: {e}", root.display()),
                "set KODE_PACKAGE_CACHE to a writable folder",
            )
        })?;
        let meta_url = format!("{base}/{name}/{version}.toml");
        let tmp = root.join(format!(".meta-{}-{}.toml", std::process::id(), next_seq()));
        fetch_url(&meta_url, &tmp)?;
        let text = std::fs::read_to_string(&tmp).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            source_error(
                format!("cannot read registry metadata from {meta_url}: {e}"),
                "check the registry URL and package version",
            )
        })?;
        let parsed = parse_metadata(&text, name, version);
        let _ = std::fs::remove_file(&tmp);
        let parsed = parsed?;
        std::fs::write(&meta_file, &text).map_err(|e| {
            source_error(
                format!(
                    "cannot cache registry metadata {}: {e}",
                    meta_file.display()
                ),
                "set KODE_PACKAGE_CACHE to a writable folder",
            )
        })?;
        parsed
    };

    let pkg_dir = root.join(&meta.sha256);
    let marker = root.join(format!("{}.tree", meta.sha256));
    if pkg_dir.is_dir() {
        verify_cache(&pkg_dir, &marker, base, name, version)?;
        return Ok((pkg_dir, meta.sha256));
    }

    let archive_url = format!("{base}/{name}/{}", meta.archive);
    let tmp_archive = root.join(format!(
        ".archive-{}-{}.tar.gz",
        std::process::id(),
        next_seq()
    ));
    fetch_url(&archive_url, &tmp_archive)?;
    let bytes = std::fs::read(&tmp_archive).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_archive);
        source_error(
            format!("cannot read downloaded archive {archive_url}: {e}"),
            "check the registry archive",
        )
    })?;
    let actual = sha256::hex(&bytes);
    if !sha256::equal(&actual, &meta.sha256) {
        let _ = std::fs::remove_file(&tmp_archive);
        return Err(source_error(
            format!(
                "registry package `{name}` {version} has checksum {actual}, expected {}",
                meta.sha256
            ),
            "the registry metadata and archive do not match; do not use this package",
        ));
    }

    let tmp_dir = root.join(format!(".extract-{}-{}", std::process::id(), next_seq()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_archive);
        source_error(
            format!("cannot create temporary folder {}: {e}", tmp_dir.display()),
            "set KODE_PACKAGE_CACHE to a writable folder",
        )
    })?;
    let extracted = extract_archive(&tmp_archive, &tmp_dir);
    let _ = std::fs::remove_file(&tmp_archive);
    if let Err(err) = extracted {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err(err);
    }
    if has_symlink(&tmp_dir) {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err(source_error(
            format!("registry package `{name}` {version} contains a symbolic link"),
            "registry archives must contain plain files and folders",
        ));
    }
    let digest = tree_digest(&tmp_dir).map_err(|e| {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        source_error(
            format!("cannot read extracted package `{name}` {version}: {e}"),
            "check the registry archive",
        )
    })?;
    match std::fs::rename(&tmp_dir, &pkg_dir) {
        Ok(()) => {}
        Err(_) if pkg_dir.is_dir() => {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            verify_cache(&pkg_dir, &marker, base, name, version)?;
            return Ok((pkg_dir, meta.sha256));
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err(source_error(
                format!(
                    "cannot store registry package in {}: {e}",
                    pkg_dir.display()
                ),
                "set KODE_PACKAGE_CACHE to a writable folder",
            ));
        }
    }
    std::fs::write(&marker, &digest).map_err(|e| {
        source_error(
            format!("cannot write cache marker {}: {e}", marker.display()),
            "set KODE_PACKAGE_CACHE to a writable folder",
        )
    })?;
    Ok((pkg_dir, meta.sha256))
}

fn next_seq() -> usize {
    TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
}

fn parse_metadata(text: &str, want_name: &str, want_version: &str) -> Result<Metadata, Diagnostic> {
    let mut name = None;
    let mut version = None;
    let mut archive = None;
    let mut digest = None;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(source_error(
                format!("registry metadata has a bad line: `{line}`"),
                "expected `key = \"value\"`",
            ));
        };
        let value = value.trim().trim_matches('"').to_string();
        match key.trim() {
            "name" => name = Some(value),
            "version" => version = Some(value),
            "archive" => archive = Some(value),
            "sha256" => digest = Some(value.to_ascii_lowercase()),
            _ => {}
        }
    }
    let name = name.ok_or_else(|| {
        source_error(
            "registry metadata has no `name`",
            "the registry must return name, version, archive and sha256",
        )
    })?;
    let version = version.ok_or_else(|| {
        source_error(
            "registry metadata has no `version`",
            "the registry must return name, version, archive and sha256",
        )
    })?;
    let archive = archive.ok_or_else(|| {
        source_error(
            "registry metadata has no `archive`",
            "the registry must return name, version, archive and sha256",
        )
    })?;
    let digest = digest.ok_or_else(|| {
        source_error(
            "registry metadata has no `sha256`",
            "the registry must return name, version, archive and sha256",
        )
    })?;
    if name != want_name || version != want_version {
        return Err(source_error(
            format!(
                "registry metadata is for `{name}` {version}, not `{want_name}` {want_version}"
            ),
            "check the package name and version in `kode.toml`",
        ));
    }
    if !valid_archive_name(&archive) {
        return Err(source_error(
            format!("registry archive name `{archive}` is not a plain file name"),
            "the archive must be a file in the same registry folder",
        ));
    }
    if digest.len() != 64 || !digest.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(source_error(
            format!("registry metadata has an invalid sha256 `{digest}`"),
            "the registry must return a 64-character hex digest",
        ));
    }
    Ok(Metadata {
        archive,
        sha256: digest,
    })
}

fn valid_archive_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
}

fn fetch_url(url: &str, dest: &Path) -> Result<(), Diagnostic> {
    let output = Command::new("curl")
        .args(["-fsSL", "--max-time", "60", "-o"])
        .arg(dest)
        .arg(url)
        .output()
        .map_err(|e| {
            source_error(
                format!("cannot run curl to fetch {url}: {e}"),
                "install curl, or use a path or Git dependency",
            )
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(source_error(
            format!("cannot fetch {url}: {stderr}"),
            "check the registry URL, package version and network access",
        ));
    }
    Ok(())
}

fn extract_archive(archive: &Path, dest: &Path) -> Result<(), Diagnostic> {
    let listed = Command::new("tar")
        .args(["-tzf"])
        .arg(archive)
        .output()
        .map_err(|e| {
            source_error(
                format!("cannot run tar to read {}: {e}", archive.display()),
                "install tar, or use a path or Git dependency",
            )
        })?;
    if !listed.status.success() {
        return Err(source_error(
            format!(
                "cannot read registry archive {}: {}",
                archive.display(),
                String::from_utf8_lossy(&listed.stderr).trim()
            ),
            "the registry archive is not a valid tar.gz file",
        ));
    }
    for entry in String::from_utf8_lossy(&listed.stdout).lines() {
        if entry.starts_with('/')
            || entry.contains('\\')
            || entry.split('/').any(|part| part == "..")
        {
            return Err(source_error(
                format!("registry archive contains an unsafe path `{entry}`"),
                "registry archives must not contain absolute paths or `..`",
            ));
        }
    }
    let extracted = Command::new("tar")
        .args(["-xzf"])
        .arg(archive)
        .arg("-C")
        .arg(dest)
        .output()
        .map_err(|e| {
            source_error(
                format!("cannot run tar to extract {}: {e}", archive.display()),
                "install tar, or use a path or Git dependency",
            )
        })?;
    if !extracted.status.success() {
        return Err(source_error(
            format!(
                "cannot extract registry archive {}: {}",
                archive.display(),
                String::from_utf8_lossy(&extracted.stderr).trim()
            ),
            "the registry archive is not a valid tar.gz file",
        ));
    }
    Ok(())
}

fn has_symlink(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return true;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            return true;
        };
        if meta.file_type().is_symlink() {
            return true;
        }
        if meta.is_dir() && has_symlink(&path) {
            return true;
        }
    }
    false
}

fn tree_digest(dir: &Path) -> std::io::Result<String> {
    let mut files = Vec::new();
    collect_files(dir, dir, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut data = Vec::new();
    for (rel, path) in files {
        data.extend_from_slice(rel.as_bytes());
        data.push(0);
        data.extend_from_slice(&std::fs::read(path)?);
        data.push(0);
    }
    Ok(sha256::hex(&data))
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.is_dir() {
            collect_files(root, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
    Ok(())
}

fn verify_cache(
    dir: &Path,
    marker: &Path,
    url: &str,
    name: &str,
    version: &str,
) -> Result<(), Diagnostic> {
    let expected = std::fs::read_to_string(marker).map_err(|_| {
        source_error(
            format!("cached registry package `{name}` {version} has no integrity marker"),
            format!("remove {} and run `kode install` again", dir.display()),
        )
    })?;
    let actual = tree_digest(dir).map_err(|e| {
        source_error(
            format!("cannot read cached registry package `{name}` {version}: {e}"),
            format!("remove {} and run `kode install` again", dir.display()),
        )
    })?;
    if !sha256::equal(expected.trim(), &actual) {
        return Err(source_error(
            format!("cached registry package `{name}` {version} from {url} was modified"),
            format!("remove {} and run `kode install` again", dir.display()),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_names_are_plain_files() {
        assert!(valid_archive_name("utils-0.1.0.tar.gz"));
        assert!(!valid_archive_name("../utils.tar.gz"));
        assert!(!valid_archive_name("dir/utils.tar.gz"));
        assert!(!valid_archive_name(".."));
    }

    #[test]
    fn metadata_must_match_the_requested_package() {
        let text = "name = \"utils\"\nversion = \"0.1.0\"\narchive = \"u.tar.gz\"\nsha256 = \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n";
        assert!(parse_metadata(text, "utils", "0.1.0").is_ok());
        assert!(parse_metadata(text, "other", "0.1.0").is_err());
        assert!(parse_metadata(text, "utils", "0.2.0").is_err());
    }
}
