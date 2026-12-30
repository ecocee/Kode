//! Loading a program: read the file, follow its `import`s, parse everything,
//! and merge it into one `Program`.
//!
//! All modules still share one namespace (`pub` gates module and `from`
//! imports, but not the shared namespace). A `kode.toml` found above the entry
//! file makes bare imports package-relative; `./` and `../` stay file-relative.
//! `import "x" as name` records a module alias for qualified access.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use kode_diagnostics::Diagnostic;
use kode_sema::ModuleInfo;
use kode_syntax::ast::{Item, Program};
use kode_syntax::{lexer, parser};

use crate::manifest::{self, Manifest};
use crate::resolve::{self, Resolved};
use crate::source::SourceMap;
use crate::std_sources;

pub struct Loaded {
    pub program: Program,
    pub map: SourceMap,
    pub modules: Vec<ModuleInfo>,
    pub graph: ModuleGraph,
}

/// One source file in the module graph, with the content hash the incremental
/// cache compares against the next build.
#[derive(Clone, Debug)]
pub struct GraphFile {
    /// The name used in `SourceMap` and diagnostics.
    pub name: String,
    /// Path used to read the file again; empty for embedded `std/` sources.
    pub path: PathBuf,
    pub hash: String,
    pub embedded: bool,
}

/// An import edge: the importing file and the file it resolved to.
#[derive(Clone, Debug)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
}

/// A path whose existence decided an import resolution. The cache checks that
/// it still exists or is still absent, so a new file that shadows an import
/// invalidates the cached graph.
#[derive(Clone, Debug)]
pub struct WatchPath {
    pub path: PathBuf,
    pub existed: bool,
}

/// A package manifest or lockfile that affected loading.
#[derive(Clone, Debug)]
pub struct ConfigFile {
    pub path: PathBuf,
    pub hash: String,
}

#[derive(Clone, Debug, Default)]
pub struct ModuleGraph {
    pub files: Vec<GraphFile>,
    pub edges: Vec<GraphEdge>,
    pub watch: Vec<WatchPath>,
    pub manifests: Vec<ConfigFile>,
}

struct State {
    map: SourceMap,
    next_id: u32,
    stack: Vec<PathBuf>,
    loaded: HashSet<PathBuf>,
    names: HashMap<PathBuf, Vec<String>>,
    public: HashMap<PathBuf, Vec<String>>,
    modules: Vec<ModuleInfo>,
    imported: Vec<Item>,
    errors: Vec<Diagnostic>,
    manifest: Option<Manifest>,
    deps: Vec<Resolved>,
    graph: ModuleGraph,
}

pub fn load(path: &Path) -> Result<Loaded, (SourceMap, Vec<Diagnostic>)> {
    load_with(path, &|_| None)
}

/// Like `load`, but `overlay` can supply the text of a file. The language
/// server uses it so an unsaved editor buffer is what gets checked.
pub fn load_with(
    path: &Path,
    overlay: &dyn Fn(&Path) -> Option<String>,
) -> Result<Loaded, (SourceMap, Vec<Diagnostic>)> {
    let manifest = match manifest::find(path) {
        Ok(m) => m,
        Err(err) => {
            let mut map = SourceMap::default();
            map.add(path.display().to_string(), String::new());
            return Err((map, vec![err]));
        }
    };
    let mut st = State {
        map: SourceMap::default(),
        next_id: 0,
        stack: Vec::new(),
        loaded: HashSet::new(),
        names: HashMap::new(),
        public: HashMap::new(),
        modules: Vec::new(),
        imported: Vec::new(),
        errors: Vec::new(),
        manifest,
        deps: Vec::new(),
        graph: ModuleGraph::default(),
    };
    if let Some(m) = &st.manifest {
        match resolve::dependencies(m) {
            Ok(deps) => st.deps = deps,
            Err(err) => {
                let mut map = SourceMap::default();
                map.add(path.display().to_string(), String::new());
                return Err((map, vec![err]));
            }
        }
    }
    st.graph.manifests = config_files(st.manifest.as_ref(), &st.deps);
    let items = match load_file(path, &mut st, overlay) {
        Ok(items) => items,
        Err(errs) => {
            st.errors.extend(errs);
            return Err((st.map, st.errors));
        }
    };
    if !st.errors.is_empty() {
        return Err((st.map, st.errors));
    }
    let mut all = std::mem::take(&mut st.imported);
    all.extend(items);
    let mut graph = st.graph;
    let mut seen_edges = HashSet::new();
    graph
        .edges
        .retain(|e| seen_edges.insert((e.from.clone(), e.to.clone())));
    let mut seen_watch = HashSet::new();
    graph
        .watch
        .retain(|w| seen_watch.insert((w.path.clone(), w.existed)));
    Ok(Loaded {
        program: Program {
            items: all,
            expr_count: st.next_id,
        },
        map: st.map,
        modules: std::mem::take(&mut st.modules),
        graph,
    })
}

/// The manifests and lockfile that took part in loading this package.
fn config_files(manifest: Option<&Manifest>, deps: &[Resolved]) -> Vec<ConfigFile> {
    let mut out = Vec::new();
    let Some(m) = manifest else {
        return out;
    };
    let mut add = |path: PathBuf| {
        if let Ok(bytes) = std::fs::read(&path) {
            out.push(ConfigFile {
                path,
                hash: kode_toolchain::sha256::hex(&bytes),
            });
        }
    };
    add(m.dir.join("kode.toml"));
    add(m.dir.join("kode.lock"));
    for dep in deps {
        add(dep.dir.join("kode.toml"));
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup_by(|a, b| a.path == b.path);
    out
}

fn defined_names(items: &[Item]) -> (Vec<String>, Vec<String>) {
    let mut all = Vec::new();
    let mut public = Vec::new();
    for item in items {
        let entry = match item {
            Item::Fn(f) => Some((&f.name, f.is_pub)),
            Item::ExternFn(e) => Some((&e.name, e.is_pub)),
            Item::Const(c) => Some((&c.name, c.is_pub)),
            Item::Class(c) => Some((&c.name, c.is_pub)),
            Item::Enum(e) => Some((&e.name, e.is_pub)),
            Item::Interface(i) => Some((&i.name, i.is_pub)),
            _ => None,
        };
        if let Some((name, is_pub)) = entry {
            all.push(name.clone());
            if is_pub {
                public.push(name.clone());
            }
        }
    }
    (all, public)
}

fn load_file(
    path: &Path,
    st: &mut State,
    overlay: &dyn Fn(&Path) -> Option<String>,
) -> Result<Vec<Item>, Vec<Diagnostic>> {
    let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let (text, embedded) = match overlay(path) {
        Some(text) => (text, false),
        None => match std_sources::source(path) {
            Some(text) => (text.to_string(), true),
            None => match std::fs::read_to_string(path) {
                Ok(text) => (text, false),
                Err(e) => {
                    // Record the file before reporting. The diagnostic renders
                    // against the source map, and a map with no entry for the file
                    // used to be indexed anyway, which aborted the compiler instead
                    // of showing this message. `E0401` covers a source that cannot
                    // be opened as well as one that cannot be found.
                    st.map.add(path.display().to_string(), String::new());
                    return Err(vec![Diagnostic::error(
                        "E0401",
                        format!("cannot read {}: {e}", path.display()),
                        Default::default(),
                    )
                    .with_help("the source must be a readable UTF-8 file")]);
                }
            },
        },
    };
    let file_name = path.display().to_string();
    let base = st.map.add(file_name.clone(), text.clone());
    st.graph.files.push(GraphFile {
        name: file_name.clone(),
        path: if embedded {
            PathBuf::new()
        } else {
            canon.clone()
        },
        hash: kode_toolchain::sha256::hex(text.as_bytes()),
        embedded,
    });
    let tokens = lexer::lex_at(&text, base)?;
    let program = parser::parse_from(tokens, st.next_id)?;
    st.next_id = program.expr_count;
    let (names, public) = defined_names(&program.items);
    st.names.insert(canon.clone(), names);
    st.public.insert(canon.clone(), public);

    st.stack.push(canon.clone());
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    for item in &program.items {
        let Item::Import(imp) = item else { continue };
        let (target, watch) = match resolve_import(
            &dir,
            st.manifest.as_ref(),
            &st.deps,
            &imp.path,
            imp.path_span,
        ) {
            Ok(r) => (r.target, r.watch),
            Err(e) => {
                st.errors.push(e);
                continue;
            }
        };
        for (path, existed) in watch {
            st.graph.watch.push(WatchPath { path, existed });
        }
        st.graph.edges.push(GraphEdge {
            from: file_name.clone(),
            to: target.display().to_string(),
        });
        if std_sources::source(&target).is_none() && !target.exists() {
            let help = match st.manifest.as_ref() {
                Some(m) if !st.deps.is_empty() => format!(
                    "looked for {} in package `{}` {}; dependencies: {}",
                    target.display(),
                    m.name,
                    m.version,
                    st.deps
                        .iter()
                        .map(|d| d.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Some(m) => format!(
                    "looked for {} in package `{}` {}",
                    target.display(),
                    m.name,
                    m.version
                ),
                None => format!("looked for {}", target.display()),
            };
            st.errors.push(
                Diagnostic::error(
                    "E0401",
                    format!("cannot find the file `{}`", imp.path),
                    imp.path_span,
                )
                .with_help(help),
            );
            continue;
        }
        let tcanon = target.canonicalize().unwrap_or_else(|_| target.clone());
        if st.stack.contains(&tcanon) {
            st.errors.push(Diagnostic::error(
                "E0402",
                format!(
                    "`{}` imports itself, directly or through other files",
                    imp.path
                ),
                imp.path_span,
            ));
            continue;
        }
        if !st.loaded.contains(&tcanon) {
            st.loaded.insert(tcanon.clone());
            match load_file(&target, st, overlay) {
                Ok(items) => {
                    let mut keep = Vec::new();
                    for it in items {
                        match it {
                            Item::Stmt(_) => st.errors.push(
                                Diagnostic::error(
                                    "E0403",
                                    format!("`{}` has top-level code, which a module cannot have", imp.path),
                                    imp.path_span,
                                )
                                .with_help("a module may only contain fn, const, class, interface and enum"),
                            ),
                            Item::Test(_) | Item::Import(_) => {}
                            other => keep.push(other),
                        }
                    }
                    st.imported.extend(keep);
                }
                Err(errs) => st.errors.extend(errs),
            }
        }
        if let Some(defined) = st.names.get(&tcanon) {
            let public = st.public.get(&tcanon).cloned().unwrap_or_default();
            for (n, span) in &imp.names {
                if !defined.contains(n) {
                    st.errors.push(Diagnostic::error(
                        "E0405",
                        format!("`{}` does not define `{n}`", imp.path),
                        *span,
                    ));
                } else if !public.contains(n) {
                    st.errors.push(
                        Diagnostic::error(
                            "E0411",
                            format!("`{}` does not export `{n}`", imp.path),
                            *span,
                        )
                        .with_help("mark it `pub` in that file to import it"),
                    );
                }
            }
            if let Some((alias, aspan)) = &imp.alias {
                st.modules.push(ModuleInfo {
                    alias: alias.clone(),
                    path: imp.path.clone(),
                    exports: public,
                    all: defined.clone(),
                    span: *aspan,
                });
            }
        }
    }
    st.stack.pop();
    Ok(program.items)
}

/// `./x` and `../x` are relative to the importing file; a bare `pkg/x` is
/// relative to the package root when a manifest exists. A bare `name/x` whose
/// `name` is a dependency resolves inside that dependency's source root.
#[derive(Debug)]
struct ResolvedImport {
    target: PathBuf,
    watch: Vec<(PathBuf, bool)>,
}

fn resolve_import(
    dir: &Path,
    manifest: Option<&Manifest>,
    deps: &[Resolved],
    raw: &str,
    span: kode_diagnostics::Span,
) -> Result<ResolvedImport, Diagnostic> {
    let done = |target: PathBuf, watch: Vec<(PathBuf, bool)>| ResolvedImport { target, watch };
    // `std/...` is the embedded standard library. It resolves before any
    // package root and never reads the disk (ADR 0056). A relative `./std/...`
    // still means a folder next to the importing file.
    if raw.starts_with("std/") {
        let mut path = PathBuf::from(raw);
        if path.extension().is_none() {
            path.set_extension("kode");
        }
        return Ok(done(path, Vec::new()));
    }
    let relative = raw.starts_with("./") || raw.starts_with("../") || Path::new(raw).is_absolute();
    if let Some(m) = manifest.filter(|_| !relative) {
        if !m.root.is_dir() {
            return Err(Diagnostic::error(
                "E0407",
                format!("the package root `{}` does not exist", m.root.display()),
                span,
            )
            .with_help(format!(
                "create that folder, or change `root` in the `{}` package",
                m.name
            )));
        }
        let mut own = m.root.join(raw);
        if own.extension().is_none() {
            own.set_extension("kode");
        }
        if own.exists() {
            return Ok(done(own.clone(), vec![(own, true)]));
        }
        if let Some((first, rest)) = raw.split_once('/') {
            if let Some(dep) = deps.iter().find(|d| d.name == first) {
                let mut target = dep.root.join(rest);
                if target.extension().is_none() {
                    target.set_extension("kode");
                }
                return Ok(done(target.clone(), vec![(own, false), (target, true)]));
            }
        }
        return Ok(done(own.clone(), vec![(own, false)]));
    }
    let mut target = dir.join(raw);
    if target.extension().is_none() {
        target.set_extension("kode");
    }
    let existed = target.exists();
    Ok(done(target.clone(), vec![(target, existed)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_diagnostics::Span;

    #[test]
    fn bare_imports_use_the_package_root() {
        let dir = std::env::temp_dir().join(format!("kode-root-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let m = Manifest {
            name: "pkg".into(),
            version: "0.1.0".into(),
            kode: None,
            root: dir.join("missing"),
            dir: dir.clone(),
            deps: Vec::new(),
        };
        let err = resolve_import(&dir, Some(&m), &[], "models/user", Span::default()).unwrap_err();
        assert_eq!(err.code, "E0407");

        std::fs::create_dir_all(&m.root).unwrap();
        let path = resolve_import(&dir, Some(&m), &[], "models/user", Span::default())
            .unwrap()
            .target;
        assert_eq!(path, m.root.join("models/user.kode"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
