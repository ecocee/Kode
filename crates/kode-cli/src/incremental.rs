//! Incremental checking and compilation caches.
//!
//! Everything here is keyed by content hashes of the compiler, the module
//! graph, the manifests that took part in loading, and the build options. A
//! cache hit is only trusted after the source files, manifests and watched
//! import paths still match. A miss falls back to the normal compiler path, and
//! no cache error fails a build.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

use kode_diagnostics::{Diagnostic, Severity, Span};
use kode_mir::ir::{Callee, Inst, MirFunc, MirProgram, Operand, Rvalue, Terminator};
use kode_mir::Mode;
use kode_syntax::ast::{
    ClassDecl, ConstDecl, EnumDecl, ExternFnDecl, FnDecl, IfaceMethod, ImportDecl, InterfaceDecl,
    Item, Program, TypeAnn, TypeAnnKind,
};

use crate::args::Options;
use crate::compile;
use crate::driver::{self, GraphFile, ModuleGraph, WatchPath};
use crate::report::report;
use crate::source::SourceMap;

const CHECK_FORMAT: &str = "KODEIC 1";
const GRAPH_FORMAT: &str = "KODEICG 1";

/// True unless `--no-cache` or `KODE_INCREMENTAL_CACHE=off|0` disabled caching.
pub(crate) fn enabled(opts: &Options) -> bool {
    if opts.no_cache {
        return false;
    }
    !matches!(std::env::var("KODE_INCREMENTAL_CACHE"), Ok(v) if v == "off" || v == "0")
}

/// Artifact/test caches are skipped when the run asks for side outputs or kept
/// IR (`KODE_LLVM_KEEP_IR`, `KODE_LINK_MAP`) that a replay would not produce.
pub(crate) fn artifact_cache_enabled(opts: &Options) -> bool {
    enabled(opts)
        && std::env::var_os("KODE_LLVM_KEEP_IR").is_none()
        && std::env::var_os("KODE_LINK_MAP").is_none()
}

pub(crate) fn cache_root() -> Option<PathBuf> {
    if let Ok(v) = std::env::var("KODE_INCREMENTAL_CACHE") {
        if v == "off" || v == "0" {
            return None;
        }
        if !v.is_empty() {
            return Some(PathBuf::from(v));
        }
    }
    if cfg!(target_os = "macos") {
        if let Ok(home) = std::env::var("HOME") {
            return Some(PathBuf::from(home).join("Library/Caches/kode/incremental"));
        }
    } else if cfg!(windows) {
        if let Ok(dir) = std::env::var("LOCALAPPDATA") {
            return Some(PathBuf::from(dir).join("kode").join("incremental"));
        }
    } else {
        if let Ok(dir) = std::env::var("XDG_CACHE_HOME") {
            return Some(PathBuf::from(dir).join("kode").join("incremental"));
        }
        if let Ok(home) = std::env::var("HOME") {
            return Some(PathBuf::from(home).join(".cache/kode/incremental"));
        }
    }
    None
}

fn project_key(entry: &str) -> String {
    let path = Path::new(entry);
    let canon = path.canonicalize().unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|d| d.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        }
    });
    kode_toolchain::sha256::hex(canon.to_string_lossy().as_bytes())
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn unesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Write bytes through a temporary file in the same folder, then rename.
fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!(
        "tmp.{}.{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::write(&tmp, bytes)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn compiler_id() -> String {
    let mut s = format!("kode {}", env!("CARGO_PKG_VERSION"));
    if let Ok(exe) = std::env::current_exe() {
        s.push('|');
        s.push_str(&exe.to_string_lossy());
        if let Ok(md) = std::fs::metadata(&exe) {
            s.push('|');
            s.push_str(&md.len().to_string());
            if let Ok(mtime) = md.modified() {
                if let Ok(d) = mtime.duration_since(UNIX_EPOCH) {
                    s.push('|');
                    s.push_str(&d.as_nanos().to_string());
                }
            }
        }
    }
    kode_toolchain::sha256::hex(s.as_bytes())
}

fn mode_key(mode: Mode) -> &'static str {
    match mode {
        Mode::Run => "run",
        Mode::Test => "test",
    }
}

fn target_key(t: &kode_target::TargetSpec) -> String {
    format!("{}/{}/{}/{}", t.name, t.triple, t.data_layout, t.wasm)
}

fn check_config(opts: &Options) -> String {
    let target = opts
        .target
        .clone()
        .unwrap_or_else(|| kode_target::TargetSpec::host().name.to_string());
    format!("inc-v1|target={target}")
}

fn sanitize_env() -> String {
    std::env::var("KODE_SANITIZE").unwrap_or_default()
}

fn codegen_id() -> String {
    let tool = kode_toolchain::Codegen::resolve();
    format!("{:?}:{}", tool.kind, tool.program.display())
}

fn base_obj_config(opts: &Options, mode: Mode, target: &kode_target::TargetSpec) -> String {
    let opt_flag = if opts.opt_none { "-O0" } else { "-O2" };
    format!(
        "inc-v1|compiler={}|mode={}|target={}|opt={}|debug={}|debug_info={}|opt_none={}|sanitize={}|codegen={}",
        compiler_id(),
        mode_key(mode),
        target_key(target),
        opt_flag,
        opts.debug,
        opts.debug_info,
        opts.opt_none,
        sanitize_env(),
        codegen_id()
    )
}

fn link_args_key(opts: &Options) -> String {
    let mut args = Vec::new();
    for dir in &opts.link_search {
        args.push(format!("-L{dir}"));
    }
    for lib in &opts.link_libs {
        args.push(format!("-l{lib}"));
    }
    esc(&args.join("\u{1f}"))
}

fn runtime_hash() -> String {
    // The embedded runtime archives are part of this executable, so the
    // compiler identity (path, size, mtime) already distinguishes them. Hashing
    // the 55 MB embedded archives on every lookup was pure overhead. An
    // external `KODE_RT_LIB` gets its content hash so swapping it invalidates.
    let mut s = format!("embedded:{}", compiler_id());
    if let Ok(p) = std::env::var("KODE_RT_LIB") {
        let h = std::fs::read(&p)
            .map(|b| kode_toolchain::sha256::hex(&b))
            .unwrap_or_else(|_| "missing".into());
        s.push_str(&format!("|rt:{p}:{h}"));
    }
    s
}

// ---- graph serialization and validation ---------------------------------

fn sorted_edges(g: &ModuleGraph) -> Vec<(String, String)> {
    let mut e: Vec<(String, String)> = g
        .edges
        .iter()
        .map(|e| (e.from.clone(), e.to.clone()))
        .collect();
    e.sort();
    e.dedup();
    e
}

fn sorted_watch(g: &ModuleGraph) -> Vec<WatchPath> {
    let mut w = g.watch.clone();
    w.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.existed.cmp(&b.existed)));
    w.dedup_by(|a, b| a.path == b.path && a.existed == b.existed);
    w
}

fn sorted_manifests(g: &ModuleGraph) -> Vec<crate::driver::ConfigFile> {
    let mut m = g.manifests.clone();
    m.sort_by(|a, b| a.path.cmp(&b.path));
    m.dedup_by(|a, b| a.path == b.path);
    m
}

/// The canonical graph hash: file order and content hashes, import edges,
/// watched paths, and the manifests/lockfile that affected loading.
pub(crate) fn graph_hash(g: &ModuleGraph) -> String {
    let mut s = String::new();
    for f in &g.files {
        s.push_str(&format!(
            "F|{:?}|{}|{:?}|{:?}\n",
            f.hash,
            f.embedded,
            f.name,
            f.path.to_string_lossy()
        ));
    }
    for (a, b) in sorted_edges(g) {
        s.push_str(&format!("E|{a:?}|{b:?}\n"));
    }
    for w in sorted_watch(g) {
        s.push_str(&format!("W|{}|{:?}\n", w.existed, w.path.to_string_lossy()));
    }
    for m in sorted_manifests(g) {
        s.push_str(&format!("M|{:?}|{:?}\n", m.hash, m.path.to_string_lossy()));
    }
    kode_toolchain::sha256::hex(s.as_bytes())
}

fn encode_graph(g: &ModuleGraph, out: &mut Vec<String>) {
    for f in &g.files {
        out.push(format!(
            "F\t{}\t{}\t{}\t{}",
            f.hash,
            usize::from(f.embedded),
            esc(&f.name),
            esc(&f.path.to_string_lossy())
        ));
    }
    for (a, b) in sorted_edges(g) {
        out.push(format!("E\t{}\t{}", esc(&a), esc(&b)));
    }
    for w in sorted_watch(g) {
        out.push(format!(
            "W\t{}\t{}",
            usize::from(w.existed),
            esc(&w.path.to_string_lossy())
        ));
    }
    for m in sorted_manifests(g) {
        out.push(format!("M\t{}\t{}", m.hash, esc(&m.path.to_string_lossy())));
    }
}

fn decode_graph_line(line: &str, g: &mut ModuleGraph) {
    let mut it = line.split('\t');
    let tag = it.next().unwrap_or("");
    let a = it.next().unwrap_or("");
    let b = it.next().unwrap_or("");
    let c = it.next().unwrap_or("");
    let d = it.next().unwrap_or("");
    match tag {
        "F" => {
            g.files.push(GraphFile {
                hash: a.to_string(),
                embedded: b == "1",
                name: unesc(c),
                path: PathBuf::from(unesc(d)),
            });
        }
        "E" => g.edges.push(crate::driver::GraphEdge {
            from: unesc(a),
            to: unesc(b),
        }),
        "W" => g.watch.push(WatchPath {
            existed: a == "1",
            path: PathBuf::from(unesc(b)),
        }),
        "M" => g.manifests.push(crate::driver::ConfigFile {
            hash: a.to_string(),
            path: PathBuf::from(unesc(b)),
        }),
        _ => {}
    }
}

fn file_bytes(f: &GraphFile) -> Option<Vec<u8>> {
    if f.embedded {
        crate::std_sources::source(Path::new(&f.name)).map(|s| s.as_bytes().to_vec())
    } else {
        std::fs::read(&f.path).ok()
    }
}

fn validate_graph(g: &ModuleGraph) -> bool {
    for m in &g.manifests {
        let Ok(bytes) = std::fs::read(&m.path) else {
            return false;
        };
        if kode_toolchain::sha256::hex(&bytes) != m.hash {
            return false;
        }
    }
    for w in &g.watch {
        if w.path.exists() != w.existed {
            return false;
        }
    }
    for f in &g.files {
        let Some(bytes) = file_bytes(f) else {
            return false;
        };
        if kode_toolchain::sha256::hex(&bytes) != f.hash {
            return false;
        }
    }
    true
}

fn validate_graph_with_map(g: &ModuleGraph) -> Option<SourceMap> {
    for m in &g.manifests {
        let bytes = std::fs::read(&m.path).ok()?;
        if kode_toolchain::sha256::hex(&bytes) != m.hash {
            return None;
        }
    }
    for w in &g.watch {
        if w.path.exists() != w.existed {
            return None;
        }
    }
    let mut map = SourceMap::default();
    for f in &g.files {
        let bytes = file_bytes(f)?;
        if kode_toolchain::sha256::hex(&bytes) != f.hash {
            return None;
        }
        let text = String::from_utf8(bytes).ok()?;
        map.add(f.name.clone(), text);
    }
    Some(map)
}

fn graph_state_path(entry: &str) -> Option<PathBuf> {
    Some(
        cache_root()?
            .join("graph")
            .join(format!("{}.state", project_key(entry))),
    )
}

/// Store the loaded graph so a later build can validate the same files without
/// parsing them first.
pub(crate) fn save_graph_snapshot(opts: &Options, entry: &str, graph: &ModuleGraph) {
    if !enabled(opts) {
        return;
    }
    let Some(path) = graph_state_path(entry) else {
        return;
    };
    let mut lines = vec![GRAPH_FORMAT.to_string()];
    encode_graph(graph, &mut lines);
    let mut text = lines.join("\n");
    text.push('\n');
    let _ = atomic_write(&path, text.as_bytes());
}

fn load_graph_snapshot(entry: &str) -> Option<ModuleGraph> {
    let path = graph_state_path(entry)?;
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    if lines.next()? != GRAPH_FORMAT {
        return None;
    }
    let mut g = ModuleGraph::default();
    for line in lines {
        decode_graph_line(line, &mut g);
    }
    Some(g)
}

/// The graph hash for `entry`, but only when every source file, manifest and
/// watched import path still matches the stored graph.
pub(crate) fn valid_graph_hash(entry: &str, opts: &Options) -> Option<String> {
    if !enabled(opts) {
        return None;
    }
    let g = load_graph_snapshot(entry)?;
    if !validate_graph(&g) {
        return None;
    }
    Some(graph_hash(&g))
}

mod artifacts;
mod check;
mod interface;

pub(crate) use artifacts::{
    cached_exe_path, copy_cached_exe, exe_key_for, function_cache_possible, load_test_result,
    objects_incremental, remove_test_result, run_cached_exe, save_cached_exe, store_test_result,
};
pub(crate) use check::check_command;
