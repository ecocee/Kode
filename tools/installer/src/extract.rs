use crate::error::InstallerError;
use std::fs;
use std::io;
use std::path::{Component, Path};

/// Extract a `.tar.gz` archive into `dest`, refusing path-traversal entries.
pub fn extract_tar_gz(archive: &Path, dest: &Path) -> Result<(), InstallerError> {
    let file = fs::File::open(archive)?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut ar = tar::Archive::new(gz);
    fs::create_dir_all(dest)?;

    for entry in ar
        .entries()
        .map_err(|e| InstallerError::Extraction(e.to_string()))?
    {
        let mut entry = entry.map_err(|e| InstallerError::Extraction(e.to_string()))?;
        let path = entry
            .path()
            .map_err(|e| InstallerError::Extraction(e.to_string()))?
            .to_path_buf();
        if path.is_absolute()
            || path.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(InstallerError::PathTraversal(path.display().to_string()));
        }
        let unpacked = entry
            .unpack_in(dest)
            .map_err(|e| InstallerError::Extraction(e.to_string()))?;
        if !unpacked {
            return Err(InstallerError::PathTraversal(path.display().to_string()));
        }
    }
    Ok(())
}

/// Extract a zip archive into `dest`, refusing path-traversal entries.
pub fn extract_zip(archive: &Path, dest: &Path) -> Result<(), InstallerError> {
    let file = fs::File::open(archive)?;
    let mut zip =
        zip::ZipArchive::new(file).map_err(|e| InstallerError::Extraction(e.to_string()))?;
    fs::create_dir_all(dest)?;
    let dest_canonical = dest
        .canonicalize()
        .map_err(|e| InstallerError::Extraction(e.to_string()))?;

    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| InstallerError::Extraction(e.to_string()))?;
        let name = entry.name().to_string();
        let entry_path = Path::new(&name);

        // Reject absolute paths and any ".." components.
        if entry_path.is_absolute() {
            return Err(InstallerError::PathTraversal(name.clone()));
        }
        for comp in entry_path.components() {
            match comp {
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(InstallerError::PathTraversal(name.clone()));
                }
                _ => {}
            }
        }

        let target = dest.join(entry_path);
        // Ensure the resolved target stays inside dest (defense in depth).
        if let Ok(canon) = target.canonicalize() {
            if !canon.starts_with(&dest_canonical) {
                return Err(InstallerError::PathTraversal(name.clone()));
            }
        }

        if entry.is_dir() {
            fs::create_dir_all(&target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = fs::File::create(&target)?;
            io::copy(&mut entry, &mut out)?;
        }
    }
    Ok(())
}
