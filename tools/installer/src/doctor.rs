use crate::error::InstallerError;
use std::path::Path;
use std::process::Command;

pub fn run_doctor(install_dir: &Path) -> Result<(), InstallerError> {
    let kode = install_dir.join("bin").join(if cfg!(target_os = "windows") {
        "kode.exe"
    } else {
        "kode"
    });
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
