use crate::error::InstallerError;
use std::path::{Path, PathBuf};

/// The GitHub repository releases are published from.
pub const RELEASE_REPO: &str = "ecocee/Kode";

fn trim_v(version: &str) -> &str {
    version.trim_start_matches('v')
}

/// Base URL for one release's assets.
pub fn release_base(version: &str) -> String {
    format!(
        "https://github.com/{RELEASE_REPO}/releases/download/v{}",
        trim_v(version)
    )
}

/// The managed Windows SDK archive published alongside a release.
pub fn sdk_asset_name(version: &str) -> String {
    format!("kode-v{}-windows-x86_64-sdk.zip", trim_v(version))
}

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

    /// The official release asset. The checksum is fetched separately from the
    /// release's `SHA256SUMS.txt`, so a tampered archive cannot pass.
    pub fn official(version: &str) -> Option<Self> {
        Some(Self {
            archive_path: None,
            release_url: Some(format!(
                "{}/{}",
                release_base(version),
                sdk_asset_name(version)
            )),
            version: version.to_string(),
            sha256: None,
        })
    }
}

/// Fetch the expected SHA-256 for the SDK archive from the release's
/// `SHA256SUMS.txt`.
pub fn expected_sha256(version: &str) -> Result<String, InstallerError> {
    let url = format!("{}/SHA256SUMS.txt", release_base(version));
    let text = crate::download::fetch_text(&url)?;
    let asset = sdk_asset_name(version);
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(hash), Some(name)) = (parts.next(), parts.next()) {
            if name.trim_start_matches('*') == asset {
                return Ok(hash.to_string());
            }
        }
    }
    Err(InstallerError::Network(format!(
        "{asset} is not listed in {url}"
    )))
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
