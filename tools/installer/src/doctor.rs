use crate::error::InstallerError;
use std::path::{Path, PathBuf};
use std::process::Command;

fn bin_path(install_dir: &Path) -> PathBuf {
    install_dir
        .join("bin")
        .join(if cfg!(target_os = "windows") {
            "kode.exe"
        } else {
            "kode"
        })
}

/// Run `kode doctor`. Used for a managed SDK, which carries the backend and
/// linker the check needs.
pub fn run_doctor(install_dir: &Path) -> Result<(), InstallerError> {
    let kode = bin_path(install_dir);
    if !kode.exists() {
        return Err(InstallerError::DoctorFailed(format!(
            "kode binary not found at {}",
            kode.display()
        )));
    }
    let status = Command::new(&kode)
        .arg("doctor")
        .status()
        .map_err(|e| InstallerError::DoctorFailed(e.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        Err(InstallerError::DoctorFailed(format!(
            "kode doctor exited with {status}"
        )))
    }
}

/// Check that the installed compiler runs and reports its version. Used for the
/// single-binary tarball, which has no backend to satisfy `kode doctor`.
pub fn verify_version(install_dir: &Path, version: &str) -> Result<(), InstallerError> {
    let kode = bin_path(install_dir);
    if !kode.exists() {
        return Err(InstallerError::DoctorFailed(format!(
            "kode binary not found at {}",
            kode.display()
        )));
    }
    let out = Command::new(&kode)
        .arg("--version")
        .output()
        .map_err(|e| InstallerError::DoctorFailed(e.to_string()))?;
    if !out.status.success() {
        return Err(InstallerError::DoctorFailed(format!(
            "kode --version exited with {}",
            out.status
        )));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let want = version.trim_start_matches('v');
    if text.contains(want) {
        Ok(())
    } else {
        Err(InstallerError::DoctorFailed(format!(
            "kode --version does not report {want}: {}",
            text.trim()
        )))
    }
}
