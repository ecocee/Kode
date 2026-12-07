use std::fmt;

#[derive(Debug)]
pub enum InstallerError {
    UnsupportedPlatform(String),
    Network(String),
    ChecksumMismatch { expected: String, actual: String },
    Extraction(String),
    PathTraversal(String),
    PathConfig(String),
    DoctorFailed(String),
    Io(std::io::Error),
    Other(String),
}

impl fmt::Display for InstallerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstallerError::UnsupportedPlatform(s) => write!(f, "Unsupported platform: {s}"),
            InstallerError::Network(s) => write!(f, "Network error: {s}"),
            InstallerError::ChecksumMismatch { expected, actual } => {
                write!(f, "SHA-256 mismatch: expected {expected}, got {actual}")
            }
            InstallerError::Extraction(s) => write!(f, "Extraction error: {s}"),
            InstallerError::PathTraversal(s) => write!(f, "Unsafe archive entry: {s}"),
            InstallerError::PathConfig(s) => write!(f, "PATH configuration error: {s}"),
            InstallerError::DoctorFailed(s) => write!(f, "kode doctor failed: {s}"),
            InstallerError::Io(e) => write!(f, "I/O error: {e}"),
            InstallerError::Other(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for InstallerError {}

impl From<std::io::Error> for InstallerError {
    fn from(e: std::io::Error) -> Self {
        InstallerError::Io(e)
    }
}
