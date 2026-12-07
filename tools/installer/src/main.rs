mod detect;
mod doctor;
mod download;
mod error;
mod extract;
mod path_config;
mod sdk;
mod stages;
mod ui;
mod verify;

use anyhow::Result;
use detect::{default_install_dir, detect_existing_install, detect_system};
use sdk::{SdkSource, validate_sdk_layout};
use stages::Pipeline;
use std::io::{self, Write};
use std::path::PathBuf;

const VERSION: &str = "0.4.0";

fn main() {
    if let Err(e) = run() {
        eprintln!("\n  INSTALLATION FAILED: {e}\n");
        pause();
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let sys = detect_system()?;
    let platform = format!("{} {}", sys.os, sys.arch);
    ui::banner(VERSION, &platform);

    // Guard: this installer is Windows-only for real installs.
    if sys.os != "windows" {
        println!("  NOTE: This installer targets Windows x86_64.");
        println!("  On this platform it runs in development/test mode only.");
        println!();
    }

    let existing = detect_existing_install();
    if let Some(e) = &existing {
        println!("  Existing installation detected: {}", e.root.display());
        if let Some(v) = &e.version {
            println!("  Installed version: {v}");
        }
        println!();
    }

    let choice = prompt_choice();
    match choice.as_str() {
        "1" => install_recommended()?,
        "2" => install_custom()?,
        "3" => repair(existing)?,
        "4" => update(existing)?,
        "5" => uninstall(existing)?,
        _ => {
            println!("  Exiting.");
        }
    }
    Ok(())
}

fn prompt_choice() -> String {
    ui::menu();
    print!("  Select an option: ");
    let _ = io::stdout().flush();
    let mut input = String::new();
    let _ = io::stdin().read_line(&mut input);
    input.trim().to_string()
}

fn install_recommended() -> Result<()> {
    // The Windows managed SDK is not release-ready: there is no official
    // download URL yet. Use local test mode if KODE_SDK_ARCHIVE is set.
    let archive_env = std::env::var("KODE_SDK_ARCHIVE").ok();
    let source = if let Some(path) = archive_env {
        SdkSource::local(PathBuf::from(path), VERSION.to_string(), None)
    } else {
        match SdkSource::official(VERSION) {
            Some(s) => s,
            None => {
                println!("  The official Windows managed SDK is not available yet.");
                println!("  Set KODE_SDK_ARCHIVE to a local SDK .zip to test the pipeline.");
                return Ok(());
            }
        }
    };

    let install_dir = default_install_dir();
    println!("  Install directory: {}", install_dir.display());

    let stage_names: &'static [&'static str] = &[
        "System and architecture detection",
        "Existing installation detection",
        "Release metadata retrieval",
        "SDK download",
        "SHA-256 verification",
        "Archive extraction",
        "SDK structure validation",
        "Environment and PATH configuration",
        "kode doctor execution",
        "Final installation verification",
    ];
    let mut pipeline = Pipeline::new(stage_names);

    // Stage 0
    pipeline.set(0, stages::StageStatus::Running, None);
    let sys = detect_system()?;
    pipeline.set(0, stages::StageStatus::Done, Some(format!("{} {}", sys.os, sys.arch)));

    // Stage 1
    pipeline.set(1, stages::StageStatus::Running, None);
    let _existing = detect_existing_install();
    pipeline.set(1, stages::StageStatus::Done, None);

    // Stage 2
    pipeline.set(2, stages::StageStatus::Running, None);
    // No network metadata fetch yet (SDK not released).
    pipeline.set(2, stages::StageStatus::Skipped, Some("no release metadata (local mode)".into()));

    // Stage 3: download or use local archive
    pipeline.set(3, stages::StageStatus::Running, None);
    let archive_path = if let Some(p) = source.archive_path.clone() {
        pipeline.set(3, stages::StageStatus::Skipped, Some("local archive".into()));
        p
    } else if let Some(url) = source.release_url.clone() {
        let dest = std::env::temp_dir().join(format!("kode-sdk-{}.zip", source.version));
        download::download(&url, &dest)?;
        pipeline.set(3, stages::StageStatus::Done, Some(dest.display().to_string()));
        dest
    } else {
        pipeline.set(3, stages::StageStatus::Failed, Some("no SDK source".into()));
        return Err(anyhow::anyhow!("No SDK source available"));
    };

    // Stage 4: verify. A local archive may carry its own hash; a release
    // download is verified against the release's SHA256SUMS.txt.
    pipeline.set(4, stages::StageStatus::Running, None);
    let expected = match &source.sha256 {
        Some(h) => h.clone(),
        None => sdk::expected_sha256(&source.version)?,
    };
    verify::verify(&archive_path, &expected)?;
    pipeline.set(4, stages::StageStatus::Done, None);

    // Stage 5: extract
    pipeline.set(5, stages::StageStatus::Running, None);
    let tmp_extract = std::env::temp_dir().join("kode-sdk-extract");
    let _ = std::fs::remove_dir_all(&tmp_extract);
    extract::extract_zip(&archive_path, &tmp_extract)?;
    pipeline.set(5, stages::StageStatus::Done, None);

    // Stage 6: validate
    pipeline.set(6, stages::StageStatus::Running, None);
    if !validate_sdk_layout(&tmp_extract) {
        pipeline.set(6, stages::StageStatus::Failed, Some("invalid SDK layout".into()));
        return Err(anyhow::anyhow!("SDK layout validation failed"));
    }
    pipeline.set(6, stages::StageStatus::Done, None);

    // Stage 7: move into place + PATH
    pipeline.set(7, stages::StageStatus::Running, None);
    std::fs::create_dir_all(&install_dir)?;
    // Copy extracted contents into install_dir.
    copy_dir_all(&tmp_extract, &install_dir)?;
    let bin_dir = install_dir.join("bin");
    let path_change = path_config::add_to_user_path(&bin_dir)?;
    pipeline.set(7, stages::StageStatus::Done, None);

    // Stage 8: doctor (roll the PATH change back if verification fails).
    pipeline.set(8, stages::StageStatus::Running, None);
    if let Err(e) = doctor::run_doctor(&install_dir) {
        let _ = path_change.rollback();
        pipeline.mark_failed(8, &e);
        return Err(e.into());
    }
    pipeline.set(8, stages::StageStatus::Done, None);

    // Stage 9: final
    pipeline.set(9, stages::StageStatus::Running, None);
    if !validate_sdk_layout(&install_dir) {
        pipeline.set(9, stages::StageStatus::Failed, Some("final validation failed".into()));
        return Err(anyhow::anyhow!("Final validation failed"));
    }
    pipeline.set(9, stages::StageStatus::Done, None);

    println!();
    println!("  KODE INSTALLED SUCCESSFULLY");
    println!("  Version: {VERSION}");
    println!("  Installation: {}", install_dir.display());
    println!();
    ui::print_pipeline(&pipeline);

    let _ = std::fs::remove_dir_all(&tmp_extract);
    Ok(())
}

fn install_custom() -> Result<()> {
    println!("  Custom installation is not yet implemented.");
    Ok(())
}

fn repair(existing: Option<detect::ExistingInstall>) -> Result<()> {
    match existing {
        Some(e) => println!("  Repairing {}", e.root.display()),
        None => println!("  No existing installation found."),
    }
    Ok(())
}

fn update(existing: Option<detect::ExistingInstall>) -> Result<()> {
    match existing {
        Some(e) => println!("  Updating {}", e.root.display()),
        None => println!("  No existing installation to update."),
    }
    Ok(())
}

fn uninstall(existing: Option<detect::ExistingInstall>) -> Result<()> {
    if let Some(e) = existing {
        println!("  Remove {}? (y/N)", e.root.display());
        let mut input = String::new();
        let _ = io::stdin().read_line(&mut input);
        if input.trim().eq_ignore_ascii_case("y") {
            let _ = std::fs::remove_dir_all(&e.root);
            println!("  Uninstalled.");
        }
    } else {
        println!("  No installation found.");
    }
    Ok(())
}

fn copy_dir_all(src: &PathBuf, dst: &PathBuf) -> Result<(), std::io::Error> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&src_path, &dst_path)?;
        } else {
            std::fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

fn pause() {
    print!("  Press Enter to exit...");
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().read_line(&mut s);
}
