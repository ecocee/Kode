use crate::error::InstallerError;
use std::path::Path;

#[cfg(target_os = "windows")]
pub fn add_to_user_path(dir: &Path) -> Result<(), InstallerError> {
    use windows_sys::Win32::System::Registry::*;
    // Minimal, safe: read current user PATH, append if missing, write back.
    // Full implementation would use RegOpenKeyExW/RegQueryValueExW/RegSetValueExW.
    // Left as a documented stub to avoid incorrect registry writes without testing.
    let _ = dir;
    Err(InstallerError::PathConfig(
        "PATH configuration not yet implemented for this build".to_string(),
    ))
}

#[cfg(not(target_os = "windows"))]
pub fn add_to_user_path(_dir: &Path) -> Result<(), InstallerError> {
    // No-op on non-Windows; installer is Windows-only.
    Ok(())
}

pub fn remove_from_user_path(_dir: &Path) -> Result<(), InstallerError> {
    Ok(())
}
