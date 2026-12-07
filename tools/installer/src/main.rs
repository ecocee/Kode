mod detect;
mod doctor;
mod download;
mod error;
mod extract;
mod path_config;
mod sdk;
mod stages;
mod toolchain;
mod ui;
mod verify;

use anyhow::Result;
use detect::{default_install_dir, detect_existing_install, detect_system};
use sdk::{validate_sdk_layout, validate_single_binary_layout, Layout, SdkSource};
use stages::Pipeline;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

// CI passes the release tag so the download URL follows the release even if the
// crate version is not bumped; local builds fall back to the crate version.
const VERSION: &str = match option_env!("KODE_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

fn main() {
    if let Err(e) = run() {
        eprintln!("\n  INSTALLATION FAILED: {e}\n");
        pause();
        std::process::exit(1);
    }
    // The window is the whole UI: closing it on success hid the result and the
    // next steps from anyone who double-clicked the installer.
    pause_if_interactive();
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
    let install_dir = default_install_dir();
    println!("  Install directory: {}", install_dir.display());

    // KODE_SDK_ARCHIVE tests a local archive. Otherwise prefer the managed SDK
    // and fall back to the single-binary tarball every release already publishes.
    let mut source = match std::env::var("KODE_SDK_ARCHIVE") {
        Ok(path) => SdkSource::local(
            PathBuf::from(path),
            VERSION.to_string(),
            std::env::var("KODE_SDK_SHA256").ok(),
        ),
        Err(_) => SdkSource::managed_sdk(VERSION),
    };

    let stage_names: &'static [&'static str] = &[
        "System and architecture detection",
        "Existing installation detection",
        "Release metadata retrieval",
        "Download",
        "SHA-256 verification",
        "Archive extraction",
        "Archive validation",
        "Environment and PATH configuration",
        "Verification",
        "Final installation verification",
        "C++ toolchain (clang and linker)",
    ];
    let mut pipeline = Pipeline::new(stage_names);

    // Stage 0
    pipeline.set(0, stages::StageStatus::Running, None);
    let sys = detect_system()?;
    pipeline.set(
        0,
        stages::StageStatus::Done,
        Some(format!("{} {}", sys.os, sys.arch)),
    );

    // Stage 1
    pipeline.set(1, stages::StageStatus::Running, None);
    let _existing = detect_existing_install();
    pipeline.set(1, stages::StageStatus::Done, None);

    // Stage 2
    pipeline.set(2, stages::StageStatus::Running, None);
    pipeline.set(
        2,
        stages::StageStatus::Done,
        Some(format!("release v{}", VERSION.trim_start_matches('v'))),
    );

    // Stage 3: download or use a local archive, with a tarball fallback.
    pipeline.set(3, stages::StageStatus::Running, None);
    let archive_path = match source.archive_path.clone() {
        Some(p) => {
            pipeline.set(
                3,
                stages::StageStatus::Skipped,
                Some("local archive".into()),
            );
            p
        }
        None => {
            let sdk = source.clone();
            let sdk_dest = std::env::temp_dir().join(sdk.asset_name());
            let sdk_url = sdk.release_url.clone().unwrap_or_default();
            if download::download_optional(&sdk_url, &sdk_dest)? {
                pipeline.set(
                    3,
                    stages::StageStatus::Done,
                    Some(sdk_dest.display().to_string()),
                );
                sdk_dest
            } else if sdk.layout == Layout::ManagedSdk {
                // The managed SDK is not published yet: install what is.
                let fallback = SdkSource::tarball(VERSION);
                let dest = std::env::temp_dir().join(fallback.asset_name());
                let url = fallback.release_url.clone().unwrap_or_default();
                if !download::download_optional(&url, &dest)? {
                    pipeline.set(
                        3,
                        stages::StageStatus::Failed,
                        Some("no published archive".into()),
                    );
                    return Err(anyhow::anyhow!(
                        "neither the managed SDK nor the tarball is published for v{}",
                        VERSION
                    ));
                }
                println!(
                    "  Note: the managed SDK is not published yet; installing the single-binary tarball."
                );
                source = fallback;
                pipeline.set(
                    3,
                    stages::StageStatus::Done,
                    Some("single-binary tarball".into()),
                );
                dest
            } else {
                pipeline.set(3, stages::StageStatus::Failed, Some("not published".into()));
                return Err(anyhow::anyhow!("{sdk_url} is not published"));
            }
        }
    };

    // Stage 4: verify against the release's SHA256SUMS.txt.
    pipeline.set(4, stages::StageStatus::Running, None);
    let expected = match &source.sha256 {
        Some(h) => h.clone(),
        None => sdk::expected_sha256(&source.version, &source.asset_name())?,
    };
    verify::verify(&archive_path, &expected)?;
    pipeline.set(4, stages::StageStatus::Done, None);

    // Stage 5: extract.
    pipeline.set(5, stages::StageStatus::Running, None);
    let tmp_extract = std::env::temp_dir().join("kode-extract");
    let _ = std::fs::remove_dir_all(&tmp_extract);
    match source.layout {
        Layout::ManagedSdk => extract::extract_zip(&archive_path, &tmp_extract)?,
        Layout::SingleBinary => extract::extract_tar_gz(&archive_path, &tmp_extract)?,
    }
    pipeline.set(5, stages::StageStatus::Done, None);

    // Stage 6: validate the expected layout.
    pipeline.set(6, stages::StageStatus::Running, None);
    let valid = match source.layout {
        Layout::ManagedSdk => validate_sdk_layout(&tmp_extract),
        Layout::SingleBinary => validate_single_binary_layout(&tmp_extract),
    };
    if !valid {
        pipeline.set(
            6,
            stages::StageStatus::Failed,
            Some("invalid archive layout".into()),
        );
        return Err(anyhow::anyhow!("archive layout validation failed"));
    }
    pipeline.set(6, stages::StageStatus::Done, None);

    // Stage 7: install into place, then configure PATH.
    pipeline.set(7, stages::StageStatus::Running, None);
    std::fs::create_dir_all(&install_dir)?;
    match source.layout {
        Layout::ManagedSdk => copy_dir_all(&tmp_extract, &install_dir)?,
        Layout::SingleBinary => {
            let src = if tmp_extract.join("kode.exe").exists() {
                tmp_extract.join("kode.exe")
            } else {
                tmp_extract.join("kode")
            };
            let bin = install_dir.join("bin");
            std::fs::create_dir_all(&bin)?;
            let dst = bin.join(if cfg!(target_os = "windows") {
                "kode.exe"
            } else {
                "kode"
            });
            std::fs::copy(&src, &dst)?;
            std::fs::write(
                install_dir.join("VERSION"),
                format!("kode {}\n", source.version),
            )?;
        }
    }
    let bin_dir = install_dir.join("bin");
    let path_change = path_config::add_to_user_path(&bin_dir)?;
    pipeline.set(7, stages::StageStatus::Done, None);

    // Stage 8: verify. A managed SDK must pass `kode doctor`; a tarball has no
    // backend yet, so report its version instead.
    pipeline.set(8, stages::StageStatus::Running, None);
    let check = match source.layout {
        Layout::ManagedSdk => doctor::run_doctor(&install_dir),
        Layout::SingleBinary => doctor::verify_version(&install_dir, &source.version),
    };
    if let Err(e) = check {
        let _ = path_change.rollback();
        pipeline.mark_failed(8, &e);
        return Err(e.into());
    }
    pipeline.set(8, stages::StageStatus::Done, None);

    // Stage 9: final validation of the installed tree.
    pipeline.set(9, stages::StageStatus::Running, None);
    let final_ok = match source.layout {
        Layout::ManagedSdk => validate_sdk_layout(&install_dir),
        Layout::SingleBinary => {
            let name = if cfg!(target_os = "windows") {
                "kode.exe"
            } else {
                "kode"
            };
            install_dir.join("bin").join(name).exists()
        }
    };
    if !final_ok {
        pipeline.set(
            9,
            stages::StageStatus::Failed,
            Some("final validation failed".into()),
        );
        return Err(anyhow::anyhow!("Final validation failed"));
    }
    pipeline.set(9, stages::StageStatus::Done, None);

    // Stage 10: the tarball is the compiler alone, so offer the backend and
    // linker now instead of leaving a compiler that cannot build anything.
    pipeline.set(10, stages::StageStatus::Running, None);
    let outcome = toolchain::ensure(&install_dir)?;
    if outcome.toolchain.complete() {
        let mut parts = Vec::new();
        if let Some(clang) = &outcome.toolchain.clang {
            parts.push(format!("clang: {}", clang.display()));
        }
        if let Some(cc) = &outcome.toolchain.cc {
            parts.push(format!("gcc: {}", cc.display()));
        }
        pipeline.set(10, stages::StageStatus::Done, Some(parts.join(", ")));
    } else {
        pipeline.set(
            10,
            stages::StageStatus::Skipped,
            Some("clang and gcc not installed".into()),
        );
    }

    println!();
    println!("  KODE INSTALLED SUCCESSFULLY");
    println!("  Version: {VERSION}");
    println!("  Installation: {}", install_dir.display());
    println!();
    if outcome.toolchain.complete() {
        if outcome.installed {
            println!("  Installed clang and MinGW-w64 with winget.");
        }
        if outcome.doctor_ok {
            println!("  `kode build` is ready: clang and gcc are configured.");
        } else {
            println!("  clang and gcc are configured, but `kode doctor` did not pass.");
            println!("  Run `kode doctor` in a new terminal to see which piece is missing.");
        }
    } else if cfg!(target_os = "windows") {
        println!("  The compiler is installed, but building a program still needs:");
        println!(
            "    winget install --id {} --exact      (clang, the backend)",
            toolchain::CLANG_ID
        );
        println!(
            "    winget install --id {} --exact    (gcc, the linker)",
            toolchain::MINGW_ID
        );
        println!("  Then run `kode doctor`, or run this installer again to do it for you.");
    }
    println!();
    println!("  Try it:");
    println!("    kode --version");
    println!("    kode run hello.kode");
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

fn copy_dir_all(src: &Path, dst: &Path) -> Result<(), std::io::Error> {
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

/// Keep the console open after a successful install, but never block a script:
/// CI and `KODE_NO_PAUSE` run with no terminal on stdin.
fn pause_if_interactive() {
    use std::io::IsTerminal;
    if std::env::var_os("KODE_NO_PAUSE").is_some() || !io::stdin().is_terminal() {
        return;
    }
    println!();
    pause();
}
