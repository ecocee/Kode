use std::path::{Path, PathBuf};

/// Local test mode: an SDK archive already present on disk.
#[derive(Debug, Clone)]
pub struct SdkSource {
    pub archive_path: Option<PathBuf>,
    pub release_url: Option<String>,
    pub version: String,
    pub sha256: Option<String>,
}

impl SdkSource {
    /// Build a source for local testing. No network download is performed.
    pub fn local(archive: PathBuf, version: String, sha256: Option<String>) -> Self {
        Self {
            archive_path: Some(archive),
            release_url: None,
            version,
            sha256,
        }
    }

    /// Placeholder for the official release. Returns None until a real,
    /// validated release URL exists. The installer must not invent one.
    pub fn official(_version: &str) -> Option<Self> {
        // Intentionally None: the Windows managed SDK is not release-ready.
        None
    }
}

pub fn unpacked_sdk_root(install_dir: &Path) -> PathBuf {
    install_dir.to_path_buf()
}

pub fn validate_sdk_layout(root: &Path) -> bool {
    root.join("bin").exists()
        && (root.join("bin").join("kode.exe").exists()
            || root.join("bin").join("kode").exists())
        && root.join("VERSION").exists()
}
