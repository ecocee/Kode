//! `kode target`: which platforms this installation can build for.
//!
//! The native target always works: its runtime archive is inside the compiler.
//! Everything else needs a pack, installed explicitly — a build never downloads
//! anything, because a build that fetches is a build that cannot be audited, run
//! offline, or trusted with a lockfile.

use std::path::{Path, PathBuf};

use crate::style;

pub fn run(opts: &crate::args::Options) -> Result<u8, String> {
    let sub = opts
        .files
        .first()
        .map(|s| s.as_str())
        .ok_or("`kode target` needs a subcommand: list, add or remove")?;
    match sub {
        "list" => list(),
        "add" => add(opts),
        "remove" | "rm" => remove(opts),
        other => Err(format!(
            "unknown `kode target` subcommand `{other}`; use list, add or remove"
        )),
    }
}

/// Every target the compiler knows, and what is installed for it.
fn list() -> Result<u8, String> {
    let on = style::on_stdout();
    let host = kode_target::TargetSpec::host();
    println!("{}", style::bold(on, "targets"));
    println!(
        "  {:<19} {:<32} {}",
        style::bold(on, "name"),
        style::bold(on, "triple"),
        style::bold(on, "state")
    );
    let installed: Vec<(PathBuf, Result<kode_toolchain::Pack, String>)> =
        kode_toolchain::Pack::installed();
    for spec in kode_target::TargetSpec::all() {
        let state = if spec.is_host() {
            "native, runtime embedded in the compiler".to_string()
        } else if spec.wasm {
            "wasm shim built in; needs clang + wasm-ld/rust-lld".to_string()
        } else if let Some((_, Ok(pack))) = installed
            .iter()
            .find(|(_, p)| p.as_ref().map(|p| p.triple == spec.triple).unwrap_or(false))
        {
            format!(
                "installed pack, ABI {}, {}{}",
                pack.abi,
                if pack.min_os.is_empty() {
                    String::new()
                } else {
                    format!("{}, ", pack.min_os)
                },
                pack.archives.join(", ")
            )
        } else {
            format!("not installed — `kode target add {}`", spec.name)
        };
        println!("  {:<19} {:<32} {state}", spec.name, spec.triple);
    }
    let broken: Vec<&(PathBuf, Result<kode_toolchain::Pack, String>)> =
        installed.iter().filter(|(_, p)| p.is_err()).collect();
    for (dir, err) in &broken {
        let why = err.as_ref().err().cloned().unwrap_or_default();
        println!(
            "  {} {}: {why}",
            style::red(on, "broken pack"),
            dir.display()
        );
    }
    let packs_known = installed
        .iter()
        .filter(|(_, p)| {
            p.as_ref()
                .map(|p| p.triple.as_str() != host.triple)
                .unwrap_or(false)
        })
        .count();
    println!(
        "{}",
        style::dim(
            on,
            &format!(
                "{} of {} platforms have a pack installed; the native one and wasm need none",
                packs_known,
                kode_target::TargetSpec::all()
                    .iter()
                    .filter(|t| !t.is_host() && !t.wasm)
                    .count()
            )
        )
    );
    Ok(u8::from(!broken.is_empty()))
}

/// Install a pack directory after checking what it claims against this compiler.
fn add(opts: &crate::args::Options) -> Result<u8, String> {
    let on = style::on_stdout();
    let arg = opts
        .files
        .get(1)
        .ok_or("`kode target add` needs a pack directory, or a target name with --path")?;
    // `kode target add linux-x64` with no pack to install is an instruction, not
    // an error: say what the user actually has to do.
    let source = match &opts.path {
        Some(path) => PathBuf::from(path),
        None => PathBuf::from(arg),
    };
    if !source.is_dir() {
        // `kode target add linux-x64` on an installation that already ships that
        // pack is the documented workflow, so it succeeds and names the pack it
        // found rather than sending the user off to build one.
        if let Some(spec) = kode_target::TargetSpec::by_name(arg) {
            if let Some(dir) = crate::target::pack_archive_dir(spec) {
                let pack = kode_toolchain::Pack::read(&dir)?;
                println!(
                    "{} `{}` is already installed in {}",
                    style::green(on, "ok:"),
                    pack.name,
                    dir.display()
                );
                return Ok(0);
            }
            return Err(format!(
                "there is no pack for `{arg}` to install: packs are distributed as a directory \
                 with a pack.toml, so pass one (`kode target add {arg} --path <dir>`), or \
                 build it with tools/packs/build.sh"
            ));
        }
        return Err(format!("{} is not a directory", source.display()));
    }
    let pack = kode_toolchain::Pack::read(&source)?;
    let spec = kode_target::TargetSpec::by_name(&pack.name).ok_or_else(|| {
        format!(
            "pack `{}` names a target this compiler does not know",
            pack.name
        )
    })?;
    if spec.triple != pack.triple {
        return Err(format!(
            "pack `{}` is built for `{}` but this compiler's `{}` is `{}`",
            pack.name, pack.triple, spec.name, spec.triple
        ));
    }
    pack.compatible(
        crate::VERSION,
        kode_target::RUNTIME_ABI,
        kode_target::LAYOUT_TAG,
    )?;
    verify_pack_archives(&source, &pack)?;
    let dest = pack.install(&source, opts.force)?;
    println!(
        "{} `{}` installed in {}",
        style::green(on, "ok:"),
        pack.name,
        dest.display()
    );
    println!(
        "{}",
        style::dim(
            on,
            &format!(
                "built for {}, minimum {}, ABI {} — `kode build --target {}` now works",
                pack.triple,
                if pack.min_os.is_empty() {
                    "unknown"
                } else {
                    &pack.min_os
                },
                pack.abi,
                pack.name
            )
        )
    );
    Ok(0)
}

fn remove(opts: &crate::args::Options) -> Result<u8, String> {
    let on = style::on_stdout();
    let name = opts
        .files
        .get(1)
        .ok_or("`kode target remove` needs a target name")?;
    let host = kode_target::TargetSpec::host();
    if host.name == *name || host.triple == *name {
        return Err("the native target is part of the compiler and cannot be removed".to_string());
    }
    let removed = kode_toolchain::Pack::remove(name)?;
    println!("{} removed {}", style::green(on, "ok:"), removed.display());
    Ok(0)
}

/// Is a pack installed for this target, with the archive the linker needs?
pub fn pack_archive_dir(target: &kode_target::TargetSpec) -> Option<PathBuf> {
    kode_toolchain::pack_dir(target.triple)
}

/// Read every archive in a pack and refuse one whose layout record is not the
/// compiler's. The manifest's `layout` field is a declaration; this checks the
/// bytes that will actually be linked.
fn verify_pack_archives(dir: &Path, pack: &kode_toolchain::Pack) -> Result<(), String> {
    let mut blobs = Vec::new();
    for name in &pack.archives {
        let path = dir.join(name);
        let bytes = std::fs::read(&path)
            .map_err(|e| format!("cannot read the pack archive {}: {e}", path.display()))?;
        blobs.push(bytes);
    }
    let refs: Vec<&[u8]> = blobs.iter().map(|b| b.as_slice()).collect();
    kode_target::check_layout_set(&refs).map_err(|e| format!("pack `{}`: {e}", pack.name))
}

/// The archives a build for `target` links: the embedded ones for the host, the
/// pack's for everything else.
pub fn runtime_archives(
    target: &kode_target::TargetSpec,
    embedded: &[(&Path, &'static [u8])],
    dir: &Path,
) -> Result<Vec<PathBuf>, String> {
    if target.is_host() {
        let refs: Vec<&[u8]> = embedded.iter().map(|(_, bytes)| *bytes).collect();
        kode_target::check_layout_set(&refs).map_err(|e| format!("the embedded runtime: {e}"))?;
        let mut out = Vec::new();
        for (path, bytes) in embedded {
            let written = dir.join(path);
            std::fs::write(&written, bytes)
                .map_err(|e| format!("cannot write the runtime library: {e}"))?;
            out.push(written);
        }
        return Ok(out);
    }
    let pack = pack_archive_dir(target).ok_or_else(|| {
        format!(
            "no `{}` pack is installed; `kode target add {} --path <dir>` installs one \
             (see `kode target list`)",
            target.name, target.name
        )
    })?;
    let manifest = kode_toolchain::Pack::read(&pack)?;
    manifest.compatible(
        crate::VERSION,
        kode_target::RUNTIME_ABI,
        kode_target::LAYOUT_TAG,
    )?;
    verify_pack_archives(&pack, &manifest)?;
    Ok(manifest.archives.iter().map(|a| pack.join(a)).collect())
}
