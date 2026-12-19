//! A package is a folder with a `kode.toml` file:
//!
//! ```toml
//! [package]
//! name = "shop"
//! version = "0.1.0"
//! root = "src"
//! kode = "0.3"
//!
//! [dependencies]
//! utils = { path = "../utils" }
//! pricing = { path = "../pricing", version = "0.2.0" }
//! shared = { git = "https://example.com/shared.git", rev = "<40-hex commit>" }
//! ```
//!
//! `root` is the package source folder: `import "models/user"` (no leading
//! `./`) looks there. Paths that start with `./` or `../` stay relative to the
//! file that imports them. A manifest is found by walking up from the entry
//! file, so every program in a package shares one root.
//!
//! Dependencies are folders with their own `kode.toml`, either on disk or
//! checked out from Git at an exact commit. There is no registry yet, so a
//! version is only a compatibility check against that package's manifest.
//!
//! `kode = "0.3"` states the compiler a package needs. It is a minimum version,
//! like `go 1.24` in `go.mod`: the requirement is satisfied by that version and
//! anything newer. `kode doctor` reports a package whose requirement this
//! compiler does not meet, so a stale toolchain fails before the build does.

use std::path::{Component, Path, PathBuf};

use kode_diagnostics::Diagnostic;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DepSource {
    /// A folder that holds the dependency's `kode.toml`.
    Path(PathBuf),
    /// A Git repository at an exact commit.
    Git { url: String, rev: String },
    /// A registry base URL; the version is in `Dependency::version`.
    Registry { url: String },
}

#[derive(Clone, Debug)]
pub struct Dependency {
    pub name: String,
    pub source: DepSource,
    /// The version the importing package expects, when it names one.
    pub version: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    /// The minimum compiler version the package needs, when it declares one.
    pub kode: Option<String>,
    pub root: PathBuf,
    /// The folder that holds this manifest.
    pub dir: PathBuf,
    pub deps: Vec<Dependency>,
}

/// Find the nearest `kode.toml` at or above `entry`.
pub fn find(entry: &Path) -> Result<Option<Manifest>, Diagnostic> {
    let dir = match entry.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    find_in(&dir)
}

/// Find the nearest `kode.toml` at or above a folder.
pub fn find_in(dir: &Path) -> Result<Option<Manifest>, Diagnostic> {
    let mut dir = dir.to_path_buf();
    loop {
        let file = dir.join("kode.toml");
        if file.is_file() {
            return read(&file).map(Some);
        }
        if !dir.pop() {
            return Ok(None);
        }
    }
}

/// Read and validate one manifest.
pub fn read(path: &Path) -> Result<Manifest, Diagnostic> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| at(format!("cannot read {}: {e}", path.display())))?;
    let mut section = String::new();
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;
    let mut root: Option<String> = None;
    let mut kode: Option<String> = None;
    let mut raw_deps: Vec<(String, DepFields)> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') {
                return Err(at(format!(
                    "{}:{}: a section header needs a closing `]`",
                    path.display(),
                    i + 1
                )));
            }
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(at(format!(
                "{}:{}: expected `key = \"value\"`",
                path.display(),
                i + 1
            )));
        };
        let (key, value) = (key.trim(), value.trim());
        match section.as_str() {
            "package" => {
                let value = unquote(value).to_string();
                match key {
                    "name" => name = Some(value),
                    "version" => version = Some(value),
                    "root" => root = Some(value),
                    "kode" => kode = Some(value),
                    _ => {}
                }
            }
            "dependencies" => {
                if !valid_name(key) {
                    return Err(at(format!(
                        "{}:{}: `{key}` is not a valid dependency name",
                        path.display(),
                        i + 1
                    )));
                }
                if raw_deps.iter().any(|(n, _)| n == key) {
                    return Err(code(
                        "E0414",
                        format!(
                            "{}: `{key}` is listed twice under [dependencies]",
                            path.display()
                        ),
                    ));
                }
                let fields = dep_value(value)
                    .map_err(|m| at(format!("{}:{}: {m}", path.display(), i + 1)))?;
                raw_deps.push((key.to_string(), fields));
            }
            _ => {}
        }
    }
    let name = name.ok_or_else(|| {
        at(format!(
            "{}: `kode.toml` needs `name` under `[package]`",
            path.display()
        ))
    })?;
    if !valid_name(&name) {
        return Err(at(format!(
            "{}: the package name `{name}` must start with a letter or `_` and use only letters, digits, `_` and `-`",
            path.display()
        )));
    }
    let kode = match kode {
        Some(v) if valid_version(&v) => Some(v),
        Some(v) => {
            return Err(at(format!(
                "{}: `kode = \"{v}\"` must be a compiler version like \"0.3\" or \"0.3.5\"",
                path.display()
            )))
        }
        None => None,
    };
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();

    let mut deps = Vec::new();
    for (dep_name, fields) in raw_deps {
        if dep_name == name {
            return Err(code(
                "E0414",
                format!(
                    "{}: a package cannot depend on itself (`{name}`)",
                    path.display()
                ),
            ));
        }
        let dep_path = fields.path.filter(|p| !p.is_empty());
        let git = fields.git.filter(|g| !g.is_empty());
        let registry = fields.registry.filter(|r| !r.is_empty());
        let source_count = usize::from(dep_path.is_some())
            + usize::from(git.is_some())
            + usize::from(registry.is_some());
        if source_count > 1 {
            return Err(at(format!(
                "{}: `{dep_name}` has more than one source; pick `path`, `git` or `registry`",
                path.display()
            )));
        }
        let source = match (dep_path, git, registry) {
            (Some(relative), None, None) => DepSource::Path(dir.join(relative)),
            (None, Some(url), None) => {
                let Some(rev) = fields.rev.filter(|r| !r.is_empty()) else {
                    return Err(at(format!(
                        "{}: Git dependency `{dep_name}` needs an exact `rev` commit",
                        path.display()
                    )));
                };
                if !crate::git_dep::valid_rev(&rev) {
                    return Err(at(format!(
                        "{}: `{dep_name}` has `rev = \"{rev}\"`, which is not a full commit hash",
                        path.display()
                    )));
                }
                DepSource::Git {
                    url,
                    rev: rev.to_ascii_lowercase(),
                }
            }
            (None, None, Some(url)) => {
                if fields.version.as_deref().unwrap_or("").is_empty() {
                    return Err(at(format!(
                        "{}: registry dependency `{dep_name}` needs a `version`",
                        path.display()
                    )));
                }
                DepSource::Registry { url }
            }
            _ => {
                return Err(code(
                    "E0413",
                    format!("{}: `{dep_name}` is pinned by version only", path.display()),
                )
                .with_help(
                    "a dependency needs a `path`, a Git source, or a registry and version: \
                     `utils = { registry = \"https://...\", version = \"0.1.0\" }`",
                ))
            }
        };
        deps.push(Dependency {
            name: dep_name,
            source,
            version: fields.version,
        });
    }

    let root = root.unwrap_or_else(|| "src".to_string());
    let rel = Path::new(&root);
    if rel.is_absolute() || rel.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(at(format!(
            "{}: the package root `{root}` must be a relative folder inside the package",
            path.display()
        )));
    }
    Ok(Manifest {
        name,
        version: version.unwrap_or_else(|| "0.1.0".to_string()),
        kode,
        root: dir.join(rel),
        dir,
        deps,
    })
}

struct DepFields {
    path: Option<String>,
    version: Option<String>,
    git: Option<String>,
    rev: Option<String>,
    registry: Option<String>,
}

/// `{ path = "../x", version = "0.1.0" }`,
/// `{ git = "https://...", rev = "<commit>" }` or a bare version string.
fn dep_value(value: &str) -> Result<DepFields, String> {
    let mut fields = DepFields {
        path: None,
        version: None,
        git: None,
        rev: None,
        registry: None,
    };
    if let Some(inner) = value.strip_prefix('{') {
        let inner = inner
            .strip_suffix('}')
            .ok_or_else(|| format!("`{value}` needs a closing `}}`"))?;
        for part in inner.split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let Some((key, val)) = part.split_once('=') else {
                return Err(format!("expected `key = \"value\"` in `{value}`"));
            };
            let val = unquote(val.trim()).to_string();
            match key.trim() {
                "path" => fields.path = Some(val),
                "version" => fields.version = Some(val),
                "git" => fields.git = Some(val),
                "rev" => fields.rev = Some(val),
                "registry" => fields.registry = Some(val),
                other => {
                    return Err(format!(
                        "unknown dependency key `{other}`; only `path`, `git`, `rev`, `registry` and `version` are supported"
                    ))
                }
            }
        }
        Ok(fields)
    } else {
        fields.version = Some(unquote(value).to_string());
        Ok(fields)
    }
}

/// A requirement is one to three numbers, nothing else: `0`, `0.3`, `0.3.5`.
fn valid_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    (1..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

fn version_parts(v: &str) -> (u64, u64, u64) {
    let mut it = v.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
    )
}

/// Is `current` new enough for a `kode = "..."` requirement?
///
/// Requirements are minima, like `go 1.24`: `"0.3"` means 0.3.0 or newer and
/// `"0.3.5"` means 0.3.5 or newer. There is no upper bound; a language change
/// that breaks a package is the language version's problem, not a range check.
pub fn version_meets(required: &str, current: &str) -> bool {
    version_parts(current) >= version_parts(required)
}

/// The requirement written into a new package: the current major.minor.
fn compiler_requirement() -> String {
    let mut parts = crate::VERSION.split('.');
    let major = parts.next().unwrap_or("0");
    let minor = parts.next().unwrap_or("0");
    format!("{major}.{minor}")
}

/// Create a package: `kode.toml`, `src/` and a small `src/main.kode`.
pub fn create(dir: &Path, name: &str) -> Result<PathBuf, String> {
    if !valid_name(name) {
        return Err(format!(
            "`{name}` is not a valid package name: start with a letter or `_`, then letters, digits, `_` or `-`"
        ));
    }
    let file = dir.join("kode.toml");
    if file.exists() {
        return Err(format!("{} already has a kode.toml", dir.display()));
    }
    let src = dir.join("src");
    std::fs::create_dir_all(&src).map_err(|e| format!("cannot create {}: {e}", src.display()))?;
    let manifest = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nroot = \"src\"\nkode = \"{}\"\n",
        compiler_requirement()
    );
    std::fs::write(&file, manifest).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    let main = src.join("main.kode");
    if !main.exists() {
        let mut text = String::new();
        text.push_str(&format!("// {name}: a Kode package\n"));
        text.push_str("fn greet(who: string) {\n    print(\"hello, ${who}\")\n}\n\n");
        text.push_str(&format!("greet(\"{name}\")\n"));
        std::fs::write(&main, text).map_err(|e| format!("cannot write {}: {e}", main.display()))?;
    }
    Ok(file)
}

/// Add or replace one `[dependencies]` entry.
pub fn add_dependency(
    dir: &Path,
    name: &str,
    dep_path: &str,
    version: Option<&str>,
) -> Result<(), String> {
    let entry = match version {
        Some(v) => format!("{name} = {{ path = \"{dep_path}\", version = \"{v}\" }}"),
        None => format!("{name} = {{ path = \"{dep_path}\" }}"),
    };
    add_entry(dir, name, &entry)
}

/// Add or replace one Git `[dependencies]` entry pinned to an exact commit.
pub fn add_git_dependency(
    dir: &Path,
    name: &str,
    url: &str,
    rev: &str,
    version: Option<&str>,
) -> Result<(), String> {
    if !crate::git_dep::valid_rev(rev) {
        return Err(format!(
            "`{rev}` is not a full commit hash (40 or 64 hex characters)"
        ));
    }
    let mut entry = format!(
        "{name} = {{ git = \"{url}\", rev = \"{}\"",
        rev.to_ascii_lowercase()
    );
    if let Some(v) = version {
        entry.push_str(&format!(", version = \"{v}\""));
    }
    entry.push_str(" }");
    add_entry(dir, name, &entry)
}

/// Add or replace one registry `[dependencies]` entry.
pub fn add_registry_dependency(
    dir: &Path,
    name: &str,
    url: &str,
    version: &str,
) -> Result<(), String> {
    if version.is_empty() {
        return Err("a registry dependency needs a version".into());
    }
    let entry = format!("{name} = {{ registry = \"{url}\", version = \"{version}\" }}");
    add_entry(dir, name, &entry)
}

fn add_entry(dir: &Path, name: &str, entry: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err(format!("`{name}` is not a valid dependency name"));
    }
    let file = dir.join("kode.toml");
    let text = std::fs::read_to_string(&file).map_err(|e| {
        format!(
            "cannot read {}: {e} (run `kode init` first)",
            file.display()
        )
    })?;
    let updated = upsert_in_section(&text, "dependencies", name, entry);
    std::fs::write(&file, updated).map_err(|e| format!("cannot write {}: {e}", file.display()))
}

/// Remove one `[dependencies]` entry. Returns false when it was not there.
pub fn remove_dependency(dir: &Path, name: &str) -> Result<bool, String> {
    let file = dir.join("kode.toml");
    let text = std::fs::read_to_string(&file).map_err(|e| {
        format!(
            "cannot read {}: {e} (run `kode init` first)",
            file.display()
        )
    })?;
    let (updated, removed) = remove_from_section(&text, "dependencies", name);
    if removed {
        std::fs::write(&file, updated)
            .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    }
    Ok(removed)
}

fn upsert_in_section(text: &str, section: &str, key: &str, entry: &str) -> String {
    let header = format!("[{section}]");
    let mut lines: Vec<String> = text.lines().map(|s| s.to_string()).collect();
    let Some(start) = lines.iter().position(|l| l.trim() == header) else {
        let mut out = text.trim_end().to_string();
        if !out.is_empty() {
            out.push('\n');
        }
        out.push('\n');
        out.push_str(&header);
        out.push('\n');
        out.push_str(entry);
        out.push('\n');
        return out;
    };
    let end = lines[start + 1..]
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .map(|i| start + 1 + i)
        .unwrap_or(lines.len());
    let existing = (start + 1..end).find(|&i| {
        let line = lines[i].trim_start();
        line.strip_prefix(key)
            .map(|rest| rest.starts_with(' ') || rest.starts_with('='))
            .unwrap_or(false)
    });
    match existing {
        Some(i) => lines[i] = entry.to_string(),
        None => lines.insert(end, entry.to_string()),
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn remove_from_section(text: &str, section: &str, key: &str) -> (String, bool) {
    let header = format!("[{section}]");
    let mut lines: Vec<String> = text.lines().map(|s| s.to_string()).collect();
    let Some(start) = lines.iter().position(|l| l.trim() == header) else {
        return (text.to_string(), false);
    };
    let end = lines[start + 1..]
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .map(|i| start + 1 + i)
        .unwrap_or(lines.len());
    let found = (start + 1..end).find(|&i| {
        let line = lines[i].trim_start();
        line.strip_prefix(key)
            .map(|rest| rest.starts_with(' ') || rest.starts_with('='))
            .unwrap_or(false)
    });
    let Some(i) = found else {
        return (text.to_string(), false);
    };
    lines.remove(i);
    let mut out = lines.join("\n");
    out.push('\n');
    (out, true)
}

fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value)
}

fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn at(message: String) -> Diagnostic {
    Diagnostic::error("E0406", message, Default::default())
}

fn code(code: &'static str, message: String) -> Diagnostic {
    Diagnostic::error(code, message, Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kode-pkg-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_package_keys() {
        let dir = temp_dir("keys");
        let file = dir.join("kode.toml");
        std::fs::write(
            &file,
            "[package]\nname = \"shop\"\nversion = \"1.2.0\"\nroot = \"lib\"\n",
        )
        .unwrap();
        let m = read(&file).unwrap();
        assert_eq!(m.name, "shop");
        assert_eq!(m.version, "1.2.0");
        assert_eq!(m.root, dir.join("lib"));
        assert!(m.deps.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_the_compiler_requirement() {
        let dir = temp_dir("kode-req");
        let file = dir.join("kode.toml");
        std::fs::write(
            &file,
            "[package]\nname = \"shop\"\nversion = \"1.2.0\"\nkode = \"0.3\"\n",
        )
        .unwrap();
        let m = read(&file).unwrap();
        assert_eq!(m.kode.as_deref(), Some("0.3"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_a_malformed_compiler_requirement() {
        let dir = temp_dir("kode-bad-req");
        let file = dir.join("kode.toml");
        for bad in ["0.3.x", "0.3.5.1", "v0.3", ""] {
            std::fs::write(
                &file,
                format!("[package]\nname = \"shop\"\nkode = \"{bad}\"\n"),
            )
            .unwrap();
            let err = read(&file).unwrap_err();
            assert_eq!(err.code, "E0406", "accepted {bad:?}");
            assert!(
                err.message.contains("compiler version"),
                "got: {}",
                err.message
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn requirements_are_minimum_versions() {
        assert!(version_meets("0.3", "0.3.5"));
        assert!(version_meets("0.3.5", "0.3.5"));
        assert!(version_meets("0.3.5", "1.0.0"));
        assert!(!version_meets("0.3.6", "0.3.5"));
        assert!(!version_meets("0.4", "0.3.9"));
        assert!(!version_meets("1", "0.99.99"));
    }

    #[test]
    fn rejects_a_missing_name() {
        let dir = temp_dir("bad");
        let file = dir.join("kode.toml");
        std::fs::write(&file, "[package]\nroot = \"src\"\n").unwrap();
        assert_eq!(read(&file).unwrap_err().code, "E0406");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_path_dependencies() {
        let dir = temp_dir("deps");
        let file = dir.join("kode.toml");
        std::fs::write(
            &file,
            "[package]\nname = \"app\"\n\n[dependencies]\nutils = { path = \"../utils\" }\npricing = { path = \"vendor/pricing\", version = \"0.2.0\" }\n",
        )
        .unwrap();
        let m = read(&file).unwrap();
        assert_eq!(m.deps.len(), 2);
        assert_eq!(m.deps[0].name, "utils");
        assert_eq!(m.deps[0].source, DepSource::Path(dir.join("../utils")));
        assert_eq!(m.deps[0].version, None);
        assert_eq!(m.deps[1].version.as_deref(), Some("0.2.0"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_git_dependencies_pinned_to_a_commit() {
        let dir = temp_dir("git");
        let file = dir.join("kode.toml");
        let rev = "a".repeat(40);
        std::fs::write(
            &file,
            format!(
                "[package]\nname = \"app\"\n\n[dependencies]\nutils = {{ git = \"https://example.com/utils.git\", rev = \"{}\" }}\n",
                rev.to_uppercase()
            ),
        )
        .unwrap();
        let m = read(&file).unwrap();
        assert_eq!(
            m.deps[0].source,
            DepSource::Git {
                url: "https://example.com/utils.git".into(),
                rev
            }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_registry_dependencies_with_a_version() {
        let dir = temp_dir("registry");
        let file = dir.join("kode.toml");
        std::fs::write(
            &file,
            "[package]\nname = \"app\"\n\n[dependencies]\nutils = { registry = \"https://example.com\", version = \"0.1.0\" }\n",
        )
        .unwrap();
        let m = read(&file).unwrap();
        assert_eq!(
            m.deps[0].source,
            DepSource::Registry {
                url: "https://example.com".into()
            }
        );
        assert_eq!(m.deps[0].version.as_deref(), Some("0.1.0"));
        std::fs::write(
            &file,
            "[package]\nname = \"app\"\n\n[dependencies]\nutils = { registry = \"https://example.com\" }\n",
        )
        .unwrap();
        assert_eq!(read(&file).unwrap_err().code, "E0406");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn git_dependencies_need_an_exact_revision_and_one_source() {
        let dir = temp_dir("git-bad");
        let file = dir.join("kode.toml");
        for deps in [
            "utils = { git = \"https://example.com/utils.git\" }",
            "utils = { git = \"https://example.com/utils.git\", rev = \"main\" }",
            "utils = { path = \"../u\", git = \"https://example.com/u.git\", rev = \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\" }",
        ] {
            std::fs::write(
                &file,
                format!("[package]\nname = \"app\"\n\n[dependencies]\n{deps}\n"),
            )
            .unwrap();
            assert_eq!(read(&file).unwrap_err().code, "E0406", "{deps}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_version_only_dependency_has_a_useful_error() {
        let dir = temp_dir("version-only");
        let file = dir.join("kode.toml");
        std::fs::write(
            &file,
            "[package]\nname = \"app\"\n\n[dependencies]\nutils = \"1.0\"\n",
        )
        .unwrap();
        let err = read(&file).unwrap_err();
        assert_eq!(err.code, "E0413");
        assert!(err.help.unwrap().contains("path"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_a_self_dependency_and_duplicates() {
        let dir = temp_dir("self");
        let file = dir.join("kode.toml");
        std::fs::write(
            &file,
            "[package]\nname = \"app\"\n\n[dependencies]\napp = { path = \".\" }\n",
        )
        .unwrap();
        assert_eq!(read(&file).unwrap_err().code, "E0414");
        std::fs::write(&file, "[package]\nname = \"app\"\n\n[dependencies]\nutils = { path = \"a\" }\nutils = { path = \"b\" }\n").unwrap();
        assert_eq!(read(&file).unwrap_err().code, "E0414");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn adds_and_removes_a_dependency() {
        let dir = temp_dir("edit");
        std::fs::write(
            dir.join("kode.toml"),
            "[package]\nname = \"app\"\nroot = \"src\"\n",
        )
        .unwrap();
        add_dependency(&dir, "utils", "../utils", None).unwrap();
        add_dependency(&dir, "pricing", "../pricing", Some("0.2.0")).unwrap();
        let m = read(&dir.join("kode.toml")).unwrap();
        assert_eq!(m.deps.len(), 2);

        // Replacing, not duplicating.
        add_dependency(&dir, "utils", "../tools", None).unwrap();
        let m = read(&dir.join("kode.toml")).unwrap();
        assert_eq!(m.deps.len(), 2);
        assert_eq!(m.deps[0].source, DepSource::Path(dir.join("../tools")));

        assert!(remove_dependency(&dir, "utils").unwrap());
        assert!(!remove_dependency(&dir, "utils").unwrap());
        let m = read(&dir.join("kode.toml")).unwrap();
        assert_eq!(m.deps.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn creates_a_package() {
        let dir = temp_dir("create");
        let pkg = dir.join("notes");
        create(&pkg, "notes").unwrap();
        assert!(pkg.join("kode.toml").is_file());
        assert!(pkg.join("src/main.kode").is_file());
        let m = read(&pkg.join("kode.toml")).unwrap();
        assert_eq!(m.name, "notes");
        // A new package states the compiler it was made for.
        assert_eq!(m.kode, Some(compiler_requirement()));
        assert_eq!(m.root, pkg.join("src"));
        assert!(create(&pkg, "notes")
            .unwrap_err()
            .contains("already has a kode.toml"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
