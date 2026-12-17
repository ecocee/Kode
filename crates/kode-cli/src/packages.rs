//! Package commands: `kode init`, `kode new`, `kode add`, `kode remove`,
//! `kode install`. A package is a folder with a `kode.toml`; dependencies are
//! other packages, resolved by path or Git into one flat namespace.

use std::path::PathBuf;

use kode_diagnostics::Diagnostic;

use crate::args::Options;
use crate::manifest;
use crate::resolve;

fn cwd() -> Result<PathBuf, String> {
    std::env::current_dir().map_err(|e| format!("cannot read the current folder: {e}"))
}

fn describe(d: Diagnostic) -> String {
    match d.help {
        Some(help) => format!("{}: {} (help: {help})", d.code, d.message),
        None => format!("{}: {}", d.code, d.message),
    }
}

/// `kode init [name]`: a package in the current folder.
pub fn init(opts: &Options) -> Result<u8, String> {
    let dir = cwd()?;
    let name = match opts.file() {
        Some(n) => n.to_string(),
        None => dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "app".to_string()),
    };
    let file = manifest::create(&dir, &name)?;
    println!("created package `{name}` -> {}", file.display());
    println!("run it with: kode run src/main.kode");
    Ok(0)
}

/// `kode new <name>`: a package in a new folder.
pub fn new_package(opts: &Options) -> Result<u8, String> {
    let name = opts
        .file()
        .ok_or("`kode new` needs a name, for example `kode new shop`")?;
    let dir = cwd()?.join(name);
    let file = manifest::create(&dir, name)?;
    println!("created package `{name}` -> {}", file.display());
    println!("next: cd {name} && kode run src/main.kode");
    Ok(0)
}

/// `kode add <name> --path <folder>`, `--git <url> --rev <commit>`, or
/// `--registry <url> --version <version>`.
pub fn add(opts: &Options) -> Result<u8, String> {
    let name = opts
        .file()
        .ok_or("`kode add` needs a name, for example `kode add utils --path ../utils`")?;
    let dir = cwd()?;
    let m = manifest::find_in(&dir)
        .map_err(describe)?
        .ok_or("no `kode.toml` here; run `kode init` first")?;
    let sources = usize::from(opts.path.is_some())
        + usize::from(opts.git.is_some())
        + usize::from(opts.registry.is_some());
    if sources != 1 {
        return Err(
            "`kode add` needs one source: --path <folder>, --git <url> --rev <commit>, or --registry <url> --version <version>"
                .into(),
        );
    }
    if let Some(path) = opts.path.as_deref() {
        if opts.rev.is_some() || opts.version.is_some() {
            return Err("`kode add --path` does not take --rev or --version".into());
        }
        manifest::add_dependency(&m.dir, name, path, None)?;
        println!("added `{name}` from {path}");
    } else if let Some(url) = opts.git.as_deref() {
        let rev = opts
            .rev
            .as_deref()
            .ok_or("`kode add --git` needs --rev <commit> to pin the dependency")?;
        if opts.version.is_some() {
            return Err("`kode add --git` does not take --version".into());
        }
        manifest::add_git_dependency(&m.dir, name, url, rev, None)?;
        println!("added `{name}` from {url} at {rev}");
    } else if let Some(url) = opts.registry.as_deref() {
        let version = opts
            .version
            .as_deref()
            .ok_or("`kode add --registry` needs --version <version>")?;
        if opts.rev.is_some() {
            return Err("`kode add --registry` does not take --rev".into());
        }
        manifest::add_registry_dependency(&m.dir, name, url, version)?;
        println!("added `{name}` from {url} version {version}");
    }
    install(opts)?;
    Ok(0)
}

/// `kode remove <name>`
pub fn remove(opts: &Options) -> Result<u8, String> {
    let name = opts
        .file()
        .ok_or("`kode remove` needs a name, for example `kode remove utils`")?;
    let dir = cwd()?;
    let m = manifest::find_in(&dir)
        .map_err(describe)?
        .ok_or("no `kode.toml` here; run `kode init` first")?;
    if !manifest::remove_dependency(&m.dir, name)? {
        return Err(format!(
            "`{name}` is not a dependency in {}",
            m.dir.join("kode.toml").display()
        ));
    }
    println!("removed `{name}`");
    install(opts)?;
    Ok(0)
}

/// `kode install [--check]`: resolve dependencies and write `kode.lock`.
pub fn install(opts: &Options) -> Result<u8, String> {
    let dir = cwd()?;
    let m = manifest::find_in(&dir)
        .map_err(describe)?
        .ok_or("no `kode.toml` here; run `kode init` to start a package")?;
    let deps = resolve::dependencies(&m).map_err(describe)?;
    let lock = resolve::lock_text(&m, &deps);
    let file = m.dir.join("kode.lock");
    if opts.check {
        let current = std::fs::read_to_string(&file).unwrap_or_default();
        if current == lock {
            println!("kode.lock is up to date ({} package(s))", deps.len());
            return Ok(0);
        }
        eprintln!("kode.lock is out of date; run `kode install`");
        return Ok(1);
    }
    std::fs::write(&file, lock).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    println!("resolved {} package(s) -> {}", deps.len(), file.display());
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_a_diagnostic_with_its_hint() {
        let d = Diagnostic::error(
            "E0412",
            "dependency `utils` is not a package",
            Default::default(),
        )
        .with_help("check the path");
        assert_eq!(
            describe(d),
            "E0412: dependency `utils` is not a package (help: check the path)"
        );
    }
}
