//! LSP code actions: quick fixes derived from compiler diagnostics.
//!
//! Actions only suggest edits the compiler can prove: an unused variable name is
//! safe to prefix with `_`, and a "did you mean" suggestion names an existing
//! identifier. Everything else returns no action.

use std::fs;
use std::path::{Path, PathBuf};

use crate::source::{SourceFile, SourceMap};

use kode_diagnostics::Diagnostic;

use super::features::range;
use super::json::Json;
use super::position;

/// Quick fixes for one document.
///
/// When `filter` is present (the requested editor range, in document-local
/// bytes), only diagnostics whose span overlaps that range produce actions.
pub fn code_actions(
    map: &SourceMap,
    uri: &str,
    doc_name: &str,
    diags: &[Diagnostic],
    filter: Option<(usize, usize)>,
) -> Vec<Json> {
    let mut out = Vec::new();
    for d in diags {
        let Some((file, local)) = map.file_at(d.span.start) else {
            continue;
        };
        if file.name != doc_name {
            continue;
        }
        let start = local;
        let end = (local + d.span.end.saturating_sub(d.span.start)).min(file.text.len());
        if start > end || !file.text.is_char_boundary(start) || !file.text.is_char_boundary(end) {
            continue;
        }
        if let Some((lo, hi)) = filter {
            if end <= lo || start >= hi {
                continue;
            }
        }
        let Some(current) = file.text.get(start..end) else {
            continue;
        };
        if d.code == "W0001" && !current.starts_with('_') && !current.is_empty() {
            let title = format!("Prefix `{current}` with `_`");
            let new_text = format!("_{current}");
            out.push(action(uri, &file.text, start, end, title, new_text));
        }
        if d.code == "E0401" {
            for candidate in missing_import_candidates(file, current) {
                let quoted = format!("\"{}\"", candidate);
                let title = format!("Replace `{current}` with `{quoted}`");
                out.push(action(uri, &file.text, start, end, title, quoted));
            }
        }
        if let Some(suggestion) = suggestion_from_help(d.help.as_deref()) {
            if suggestion != current && is_identifier(suggestion) {
                let title = format!("Replace `{current}` with `{suggestion}`");
                out.push(action(
                    uri,
                    &file.text,
                    start,
                    end,
                    title,
                    suggestion.to_string(),
                ));
            }
        }
    }
    out
}

/// Extract `X` from help text of the form ``did you mean `X`?``.
fn suggestion_from_help(help: Option<&str>) -> Option<&str> {
    let rest = help?.split("did you mean `").nth(1)?;
    let end = rest.find('`')?;
    let candidate = &rest[..end];
    if candidate.is_empty() {
        None
    } else {
        Some(candidate)
    }
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_alphanumeric() || c == '_')
}

/// Candidate import paths for a missing module: existing `.kode` files in the
/// workspace whose name is close to the missing path.
fn missing_import_candidates(file: &SourceFile, current: &str) -> Vec<String> {
    let raw = current.trim_matches('"').trim();
    if raw.is_empty() {
        return Vec::new();
    }
    let missing = Path::new(raw);
    let stem = missing
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(raw)
        .to_string();

    let source_path = Path::new(&file.name);
    let source_dir = source_path.parent().unwrap_or_else(|| Path::new("."));
    let root = workspace_root(source_dir);

    let mut files = Vec::new();
    collect_kode_files(&root, &mut files);

    // Prefer exact stem matches (a module that exists under another path).
    let mut exact: Vec<String> = Vec::new();
    for candidate_path in &files {
        if candidate_path == source_path {
            continue;
        }
        let candidate_stem = candidate_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if candidate_stem != stem {
            continue;
        }
        if let Some(rel) = relative_import_path(source_dir, candidate_path) {
            if rel != raw && !exact.contains(&rel) {
                exact.push(rel);
            }
        }
    }
    if !exact.is_empty() {
        exact.sort();
        exact.dedup();
        return exact;
    }

    // Otherwise, suggest close names (typos) within a small edit distance.
    let mut fuzzy: Vec<(usize, String)> = Vec::new();
    for candidate_path in &files {
        if candidate_path == source_path {
            continue;
        }
        let candidate_stem = candidate_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if candidate_stem.is_empty() {
            continue;
        }
        let distance = edit_distance(&stem, candidate_stem);
        if distance == 0 || distance > 2 {
            continue;
        }
        if let Some(rel) = relative_import_path(source_dir, candidate_path) {
            if rel != raw && !fuzzy.iter().any(|(_, r)| r == &rel) {
                fuzzy.push((distance, rel));
            }
        }
    }
    fuzzy.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    fuzzy.into_iter().map(|(_, r)| r).collect()
}

fn workspace_root(start: &Path) -> PathBuf {
    let mut cur = start.to_path_buf();
    loop {
        if cur.join("kode.toml").is_file() || cur.join(".git").exists() {
            return cur;
        }
        match cur.parent() {
            Some(parent) => cur = parent.to_path_buf(),
            None => return start.to_path_buf(),
        }
    }
}

fn collect_kode_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_kode_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("kode") {
            out.push(path);
        }
    }
}

fn relative_import_path(from: &Path, to: &Path) -> Option<String> {
    let from = from.canonicalize().unwrap_or_else(|_| from.to_path_buf());
    let to = to.canonicalize().unwrap_or_else(|_| to.to_path_buf());
    let from_parts: Vec<_> = from.components().collect();
    let to_parts: Vec<_> = to.components().collect();
    let mut common = 0;
    while common < from_parts.len()
        && common < to_parts.len()
        && from_parts[common] == to_parts[common]
    {
        common += 1;
    }
    let mut result = String::new();
    for _ in common..from_parts.len() {
        if !result.is_empty() {
            result.push('/');
        }
        result.push_str("..");
    }
    for comp in &to_parts[common..] {
        if let std::path::Component::Normal(name) = comp {
            if !result.is_empty() {
                result.push('/');
            }
            result.push_str(name.to_str()?);
        } else {
            return None;
        }
    }
    if result.is_empty() {
        return None;
    }
    if result.ends_with(".kode") {
        result.truncate(result.len() - ".kode".len());
    }
    if !result.starts_with("..") && !result.starts_with("./") {
        result = format!("./{}", result);
    }
    Some(result)
}

fn edit_distance(a: &str, b: &str) -> usize {
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.chars().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.chars().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn action(
    uri: &str,
    text: &str,
    start: usize,
    end: usize,
    title: String,
    new_text: String,
) -> Json {
    let edit = Json::obj(vec![
        (
            "range",
            range(
                position::position(text, start),
                position::position(text, end),
            ),
        ),
        ("newText", Json::str(new_text)),
    ]);
    Json::obj(vec![
        ("title", Json::str(title)),
        ("kind", Json::str("quickfix")),
        ("isPreferred", Json::Bool(true)),
        (
            "edit",
            Json::obj(vec![(
                "changes",
                Json::obj(vec![(uri, Json::Arr(vec![edit]))]),
            )]),
        ),
    ])
}
