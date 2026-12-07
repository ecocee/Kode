use crate::error::InstallerError;
use std::path::{Path, PathBuf};

/// The GitHub repository releases are published from.
pub const RELEASE_REPO: &str = "ecocee/Kode";

/// What an archive contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// The managed SDK: `bin/kode.exe`, `bin/kode-codegen.exe`, LLD, LLVM and packs.
    ManagedSdk,
    /// The single-binary release tarball: `kode.exe` at the archive root.
    SingleBinary,
}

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

/// The single-binary Windows archive every release already publishes.
pub fn tarball_asset_name(version: &str) -> String {
    format!("kode-v{}-windows-x86_64.tar.gz", trim_v(version))
}

/// Where an installation comes from.
#[derive(Debug, Clone)]
pub struct SdkSource {
    pub archive_path: Option<PathBuf>,
    pub release_url: Option<String>,
    pub version: String,
    pub sha256: Option<String>,
    pub layout: Layout,
}

impl SdkSource {
    /// A local archive for testing. The layout is inferred from the extension:
    /// `.zip` is the managed SDK, anything else the single-binary tarball.
    pub fn local(archive: PathBuf, version: String, sha256: Option<String>) -> Self {
        let layout = if archive.to_string_lossy().ends_with(".zip") {
            Layout::ManagedSdk
        } else {
            Layout::SingleBinary
        };
        Self {
            archive_path: Some(archive),
            release_url: None,
            version,
            sha256,
            layout,
        }
    }

    /// The managed SDK asset. If it is not published, the caller falls back to
    /// [`SdkSource::tarball`].
    pub fn managed_sdk(version: &str) -> Self {
        Self {
            archive_path: None,
            release_url: Some(format!(
                "{}/{}",
                release_base(version),
                sdk_asset_name(version)
            )),
            version: version.to_string(),
            sha256: None,
            layout: Layout::ManagedSdk,
        }
    }

    /// The single-binary tarball that is published today.
    pub fn tarball(version: &str) -> Self {
        Self {
            archive_path: None,
            release_url: Some(format!(
                "{}/{}",
                release_base(version),
                tarball_asset_name(version)
            )),
            version: version.to_string(),
            sha256: None,
            layout: Layout::SingleBinary,
        }
    }

    pub fn asset_name(&self) -> String {
        match self.layout {
            Layout::ManagedSdk => sdk_asset_name(&self.version),
            Layout::SingleBinary => tarball_asset_name(&self.version),
        }
    }
}

/// Fetch the expected SHA-256 for `asset` from the release's `SHA256SUMS.txt`.
pub fn expected_sha256(version: &str, asset: &str) -> Result<String, InstallerError> {
    let url = format!("{}/SHA256SUMS.txt", release_base(version));
    let text = crate::download::fetch_text(&url)?;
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

/// A managed SDK is complete when it has the compiler and its VERSION file.
pub fn validate_sdk_layout(root: &Path) -> bool {
    root.join("bin").exists()
        && (root.join("bin").join("kode.exe").exists() || root.join("bin").join("kode").exists())
        && root.join("VERSION").exists()
}

/// A single-binary tarball is complete when `kode(.exe)` sits at its root.
pub fn validate_single_binary_layout(root: &Path) -> bool {
    root.join("kode.exe").exists() || root.join("kode").exists()
}
