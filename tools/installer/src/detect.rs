use anyhow::Result;

#[derive(Debug, Clone)]
pub struct SystemInfo {
    pub os: String,
    pub arch: String,
    pub windows_version: Option<String>,
}

pub fn detect_system() -> Result<SystemInfo> {
    let os = std::env::consts::OS.to_string();
    let arch = std::env::consts::ARCH.to_string();
    let windows_version = if os == "windows" {
        Some(detect_windows_version())
    } else {
        None
    };
    Ok(SystemInfo { os, arch, windows_version })
}

#[cfg(target_os = "windows")]
fn detect_windows_version() -> String {
    // Best-effort; real implementation queries the registry / RtlGetVersion.
    "Windows 10/11".to_string()
}

#[cfg(not(target_os = "windows"))]
fn detect_windows_version() -> String {
    "n/a".to_string()
}

#[derive(Debug, Clone)]
pub struct ExistingInstall {
    pub root: std::path::PathBuf,
    pub version: Option<String>,
}

pub fn detect_existing_install() -> Option<ExistingInstall> {
    let root = default_install_dir();
    if root.join("bin").join("kode.exe").exists() || root.join("bin").join("kode").exists() {
        let version = std::fs::read_to_string(root.join("VERSION")).ok().map(|_| root.join("VERSION"))
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| s.trim().to_string());
        Some(ExistingInstall { root, version })
    } else {
        None
    }
}

pub fn default_install_dir() -> std::path::PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        std::path::PathBuf::from(local).join("Programs").join("Kode")
    } else {
        std::path::PathBuf::from(r"C:\Program Files\Kode")
    }
}
