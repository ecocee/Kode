//! LSP code actions: quick fixes derived from compiler diagnostics.
//!
//! Actions only suggest edits the compiler can prove: an unused variable name is
//! safe to prefix with `_`, and a "did you mean" suggestion names an existing
//! identifier. Everything else returns no action.

use kode_diagnostics::Diagnostic;

use super::features::range;
use super::json::Json;
use super::position;
use crate::source::SourceMap;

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
