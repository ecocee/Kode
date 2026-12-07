use crate::stages::Pipeline;
use console::style;

pub fn banner(version: &str, platform: &str) {
    println!();
    println!("  {}", style("KODE").bold().cyan());
    println!("  Programming Language Installer");
    println!();
    println!("  Version: {version}");
    println!("  Platform: {platform}");
    println!();
    println!("  Welcome to Kode Setup.");
    println!();
    println!("  This installer installs the Kode compiler (the runtime is");
    println!("  embedded), then offers the clang and MinGW-w64 it needs to build.");
    println!();
}

pub fn menu() -> &'static str {
    println!("  Select an installation option:");
    println!();
    println!("  [1] Install Kode (Recommended)");
    println!("  [2] Custom Installation");
    println!("  [3] Repair Existing Installation");
    println!("  [4] Update Kode");
    println!("  [5] Uninstall Kode");
    println!("  [6] Exit");
    println!();
    "1"
}

pub fn print_pipeline(p: &Pipeline) {
    for (i, s) in p.stages.iter().enumerate() {
        println!(
            "  [{}/{}] {:<32} {}",
            i + 1,
            p.stages.len(),
            s.name,
            s.status.label()
        );
    }
    println!();
    println!("  Overall progress: {}%", p.overall_percent());
}
