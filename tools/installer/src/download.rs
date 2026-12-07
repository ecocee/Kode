use crate::error::InstallerError;
use indicatif::{ProgressBar, ProgressStyle};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

/// Fetch a small text file (for example the release's `SHA256SUMS.txt`).
pub fn fetch_text(url: &str) -> Result<String, InstallerError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| InstallerError::Network(e.to_string()))?;
    let resp = client
        .get(url)
        .send()
        .map_err(|e| InstallerError::Network(e.to_string()))?
        .error_for_status()
        .map_err(|e| InstallerError::Network(e.to_string()))?;
    resp.text()
        .map_err(|e| InstallerError::Network(e.to_string()))
}

/// Download `url` to `dest`. Returns `Ok(false)` when the asset is not
/// published (HTTP 404) so the caller can fall back to another archive.
pub fn download_optional(url: &str, dest: &Path) -> Result<bool, InstallerError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| InstallerError::Network(e.to_string()))?;

    let resp = client
        .get(url)
        .send()
        .map_err(|e| InstallerError::Network(e.to_string()))?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(false);
    }
    let mut resp = resp
        .error_for_status()
        .map_err(|e| InstallerError::Network(e.to_string()))?;

    let total = resp.content_length().unwrap_or(0);
    let pb = ProgressBar::new(total);
    pb.set_style(
        ProgressStyle::with_template(
            "{spinner:.green} [{bar:40.cyan/blue}] {bytes}/{total_bytes} ({eta}) {msg}",
        )
        .unwrap()
        .progress_chars("#>-"),
    );

    let mut file = fs::File::create(dest)?;
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded: u64 = 0;
    let mut last = Instant::now();
    let mut speed_bytes: u64 = 0;

    loop {
        let n = resp
            .read(&mut buf)
            .map_err(|e| InstallerError::Network(e.to_string()))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        downloaded += n as u64;
        pb.set_position(downloaded);

        speed_bytes += n as u64;
        if last.elapsed() >= Duration::from_secs(1) {
            let speed = speed_bytes as f64 / last.elapsed().as_secs_f64();
            pb.set_message(format!("{:.1} MB/s", speed / 1_048_576.0));
            speed_bytes = 0;
            last = Instant::now();
        }
    }
    pb.finish_with_message("done");
    Ok(true)
}

pub fn download(url: &str, dest: &Path) -> Result<(), InstallerError> {
    if download_optional(url, dest)? {
        Ok(())
    } else {
        Err(InstallerError::Network(format!("not published: {url}")))
    }
}
