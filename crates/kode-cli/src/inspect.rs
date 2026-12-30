//! Source inspection commands (`kode show`, `kode lint`).

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use kode_diagnostics::Span;
use kode_syntax::ast::{FnDecl, Item};
use kode_syntax::token::TokenKind;

use crate::args::Options;

fn collect_files(paths: &[String]) -> Result<Vec<PathBuf>, String> {
    if paths.is_empty() {
        return crate::collect_kode_files(&[".".to_string()]);
    }
    crate::collect_kode_files(paths)
}

fn line_at(src: &str, byte_offset: usize) -> usize {
    let clamped = byte_offset.min(src.len());
    src[..clamped].bytes().filter(|&b| b == b'\n').count() + 1
}

fn doc_comment_above(src: &str, def_line: usize) -> Vec<String> {
    let lines: Vec<&str> = src.lines().collect();
    let mut docs = Vec::new();
    let mut idx = def_line.saturating_sub(2);
    while idx < lines.len() {
        let trimmed = lines[idx].trim_start();
        if let Some(doc) = trimmed.strip_prefix("///") {
            docs.push(doc.trim().to_string());
        } else {
            break;
        }
        if idx == 0 {
            break;
        }
        idx -= 1;
    }
    docs.reverse();
    docs
}

fn format_fn_sig(owner: Option<&str>, f: &FnDecl) -> String {
    let mut s = String::new();
    if f.is_pub {
        s.push_str("pub ");
    }
    if f.is_const {
        s.push_str("const ");
    }
    s.push_str("fn ");
    if let Some(c) = owner {
        s.push_str(c);
        s.push('.');
    }
    s.push_str(&f.name);
    if !f.type_params.is_empty() {
        let tps: Vec<&str> = f.type_params.iter().map(|(n, _)| n.as_str()).collect();
        s.push('<');
        s.push_str(&tps.join(", "));
        s.push('>');
    }
    s.push('(');
    let params: Vec<String> = f
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, format_type(&p.ty)))
        .collect();
    s.push_str(&params.join(", "));
    s.push(')');
    if let Some(ret) = &f.ret {
        s.push_str(" -> ");
        s.push_str(&format_type(ret));
    }
    s
}

fn format_type(ty: &kode_syntax::ast::TypeAnn) -> String {
    use kode_syntax::ast::TypeAnnKind;
    match &ty.kind {
        TypeAnnKind::Name(n) => n.clone(),
        TypeAnnKind::Generic(n, args) => {
            let a: Vec<String> = args.iter().map(format_type).collect();
            format!("{n}<{}>", a.join(", "))
        }
        TypeAnnKind::List(inner) => format!("[{}]", format_type(inner)),
        TypeAnnKind::Map(v) => format!("{{string: {}}}", format_type(v)),
        TypeAnnKind::Opt(inner) => format!("{}?", format_type(inner)),
        TypeAnnKind::Task(inner) => format!("Task<{}>", format_type(inner)),
        TypeAnnKind::Channel(inner) => format!("Channel<{}>", format_type(inner)),
        TypeAnnKind::Fn(params, ret) => {
            let p: Vec<String> = params.iter().map(format_type).collect();
            format!("fn({}) -> {}", p.join(", "), format_type(ret))
        }
    }
}

fn matches_name(query: &str, owner: Option<&str>, name: &str) -> bool {
    if let Some((q_owner, q_method)) = query.split_once('.') {
        owner == Some(q_owner) && name == q_method
    } else {
        name == query
    }
}

pub fn show(opts: &Options) -> Result<u8, String> {
    let query = opts
        .file()
        .ok_or("`kode show` needs a symbol name, for example `kode show main`")?;
    let search_paths = if opts.files.len() > 1 {
        &opts.files[1..]
    } else {
        &[]
    };
    let files = collect_files(search_paths)?;
    let mut found = 0usize;
    let mut callers = Vec::new();
    let target_ident = query.rsplit('.').next().unwrap_or(query);

    for file in &files {
        let Ok(src) = std::fs::read_to_string(file) else {
            continue;
        };
        let Ok(tokens) = kode_syntax::lexer::lex(&src) else {
            continue;
        };
        let Ok(prog) = kode_syntax::parser::parse(tokens.clone()) else {
            continue;
        };
        let mut def_spans: Vec<Span> = Vec::new();
        let mut scopes: Vec<(String, Span)> = Vec::new();

        for item in &prog.items {
            match item {
                Item::Fn(f) => {
                    scopes.push((f.name.clone(), f.span));
                    if matches_name(query, None, &f.name) {
                        found += 1;
                        def_spans.push(f.name_span);
                        let line = line_at(&src, f.name_span.start);
                        println!("{}:{}: {}", file.display(), line, format_fn_sig(None, f));
                        for doc in doc_comment_above(&src, line) {
                            println!("  /// {doc}");
                        }
                    }
                }
                Item::ExternFn(f) => {
                    if matches_name(query, None, &f.name) {
                        found += 1;
                        def_spans.push(f.name_span);
                        let line = line_at(&src, f.name_span.start);
                        println!("{}:{}: extern fn {}", file.display(), line, f.name);
                        for doc in doc_comment_above(&src, line) {
                            println!("  /// {doc}");
                        }
                    }
                }
                Item::Const(c) => {
                    if matches_name(query, None, &c.name) {
                        found += 1;
                        def_spans.push(c.name_span);
                        let line = line_at(&src, c.name_span.start);
                        println!("{}:{}: const {}", file.display(), line, c.name);
                    }
                }
                Item::Class(c) => {
                    if matches_name(query, None, &c.name) {
                        found += 1;
                        def_spans.push(c.name_span);
                        let line = line_at(&src, c.name_span.start);
                        let kw = if c.is_pub { "pub class" } else { "class" };
                        println!("{}:{}: {kw} {}", file.display(), line, c.name);
                        for doc in doc_comment_above(&src, line) {
                            println!("  /// {doc}");
                        }
                    }
                    for m in &c.methods {
                        scopes.push((format!("{}.{}", c.name, m.name), m.span));
                        if matches_name(query, Some(&c.name), &m.name) {
                            found += 1;
                            def_spans.push(m.name_span);
                            let line = line_at(&src, m.name_span.start);
                            println!(
                                "{}:{}: {}",
                                file.display(),
                                line,
                                format_fn_sig(Some(&c.name), m)
                            );
                        }
                    }
                }
                Item::Enum(e) => {
                    if matches_name(query, None, &e.name) {
                        found += 1;
                        def_spans.push(e.name_span);
                        let line = line_at(&src, e.name_span.start);
                        let kw = if e.is_pub { "pub enum" } else { "enum" };
                        println!("{}:{}: {kw} {}", file.display(), line, e.name);
                    }
                }
                Item::Interface(i) => {
                    if matches_name(query, None, &i.name) {
                        found += 1;
                        def_spans.push(i.name_span);
                        let line = line_at(&src, i.name_span.start);
                        let kw = if i.is_pub {
                            "pub interface"
                        } else {
                            "interface"
                        };
                        println!("{}:{}: {kw} {}", file.display(), line, i.name);
                    }
                }
                Item::Test(t) => {
                    let mut depth = 0usize;
                    let mut end = t.name_span.end;
                    for tok in &tokens {
                        if tok.span.start < t.name_span.end {
                            continue;
                        }
                        match tok.kind {
                            TokenKind::LBrace => depth += 1,
                            TokenKind::RBrace => {
                                depth = depth.saturating_sub(1);
                                if depth == 0 {
                                    end = tok.span.end;
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    scopes.push((
                        format!("test \"{}\"", t.name),
                        Span::new(t.name_span.start, end),
                    ));
                }
                _ => {}
            }
        }

        if opts.callers {
            for tok in &tokens {
                if let TokenKind::Ident(ident) = &tok.kind {
                    if ident == target_ident
                        && !def_spans
                            .iter()
                            .any(|d| tok.span.start >= d.start && tok.span.end <= d.end)
                    {
                        let line = line_at(&src, tok.span.start);
                        let scope = scopes
                            .iter()
                            .find(|(_, s)| tok.span.start >= s.start && tok.span.end <= s.end)
                            .map(|(n, _)| n.as_str())
                            .unwrap_or("<top-level>");
                        callers.push(format!("{}:{}: in {scope}", file.display(), line));
                    }
                }
            }
        }
    }

    if opts.callers && !callers.is_empty() {
        println!("callers/references ({}):", callers.len());
        for c in callers {
            println!("  {c}");
        }
    }

    if found == 0 {
        eprintln!("kode show: no definition found for `{query}`");
        return Ok(1);
    }
    Ok(0)
}

struct PrivateDef {
    kind: &'static str,
    name: String,
    file: PathBuf,
    line: usize,
    span: Span,
}

pub fn lint(opts: &Options) -> Result<u8, String> {
    let files = collect_files(&opts.files)?;
    let mut defs: Vec<PrivateDef> = Vec::new();
    let mut refs: BTreeMap<String, Vec<(PathBuf, Span)>> = BTreeMap::new();

    for file in &files {
        let Ok(src) = std::fs::read_to_string(file) else {
            continue;
        };
        let Ok(tokens) = kode_syntax::lexer::lex(&src) else {
            continue;
        };
        let Ok(prog) = kode_syntax::parser::parse(tokens.clone()) else {
            continue;
        };

        for item in &prog.items {
            match item {
                Item::Fn(f) if !f.is_pub && f.name != "main" => {
                    defs.push(PrivateDef {
                        kind: "fn",
                        name: f.name.clone(),
                        file: file.clone(),
                        line: line_at(&src, f.name_span.start),
                        span: f.name_span,
                    });
                }
                Item::Const(c) if !c.is_pub => {
                    defs.push(PrivateDef {
                        kind: "const",
                        name: c.name.clone(),
                        file: file.clone(),
                        line: line_at(&src, c.name_span.start),
                        span: c.name_span,
                    });
                }
                Item::Class(c) if !c.is_pub => {
                    defs.push(PrivateDef {
                        kind: "class",
                        name: c.name.clone(),
                        file: file.clone(),
                        line: line_at(&src, c.name_span.start),
                        span: c.name_span,
                    });
                }
                Item::Enum(e) if !e.is_pub => {
                    defs.push(PrivateDef {
                        kind: "enum",
                        name: e.name.clone(),
                        file: file.clone(),
                        line: line_at(&src, e.name_span.start),
                        span: e.name_span,
                    });
                }
                Item::Interface(i) if !i.is_pub => {
                    defs.push(PrivateDef {
                        kind: "interface",
                        name: i.name.clone(),
                        file: file.clone(),
                        line: line_at(&src, i.name_span.start),
                        span: i.name_span,
                    });
                }
                _ => {}
            }
        }

        for tok in tokens {
            if let TokenKind::Ident(ident) = tok.kind {
                refs.entry(ident)
                    .or_default()
                    .push((file.clone(), tok.span));
            }
        }
    }

    let mut dead = Vec::new();
    let mut seen_names: HashSet<(PathBuf, usize, String)> = HashSet::new();
    for d in defs {
        let is_used = refs.get(&d.name).is_some_and(|occ| {
            occ.iter()
                .any(|(f, s)| f != &d.file || s.start != d.span.start || s.end != d.span.end)
        });
        if !is_used && seen_names.insert((d.file.clone(), d.line, d.name.clone())) {
            dead.push(d);
        }
    }

    if opts.json {
        let items: Vec<String> = dead
            .iter()
            .map(|d| {
                format!(
                    "{{\"kind\":{:?},\"name\":{:?},\"file\":{:?},\"line\":{}}}",
                    d.kind,
                    d.name,
                    d.file.display().to_string(),
                    d.line
                )
            })
            .collect();
        println!("[{}]", items.join(","));
    } else if dead.is_empty() {
        let _ = Path::new(".");
        println!("ok: no dead private definitions");
    } else {
        for d in &dead {
            eprintln!(
                "warning: unused private {} `{}` at {}:{}",
                d.kind,
                d.name,
                d.file.display(),
                d.line
            );
        }
    }

    if opts.strict && !dead.is_empty() {
        return Ok(1);
    }
    Ok(0)
}

/// Returns the subset of `test_files` whose `test "..." { ... }` blocks
/// transitively reference `target` (via the cross-file call/identifier graph).
/// Falls back to `None` when `target` has no matching AST definition in `files`.
pub(crate) fn tests_reaching(files: &[PathBuf], target: &str) -> Option<Vec<PathBuf>> {
    let mut defined = false;
    // callee_name -> set of caller_fn_names
    let mut callers_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // file -> list of (test_block_scope_id, referenced_idents)
    let mut test_refs: Vec<(PathBuf, Vec<String>)> = Vec::new();
    let mut fn_scopes: Vec<(String, Vec<String>)> = Vec::new();

    for file in files {
        let Ok(src) = std::fs::read_to_string(file) else {
            continue;
        };
        let Ok(tokens) = kode_syntax::lexer::lex(&src) else {
            continue;
        };
        let Ok(prog) = kode_syntax::parser::parse(tokens.clone()) else {
            continue;
        };

        for item in &prog.items {
            match item {
                Item::Fn(f) => {
                    if f.name == target {
                        defined = true;
                    }
                    let idents = idents_in_span(&tokens, f.span, Some(f.name_span));
                    fn_scopes.push((f.name.clone(), idents));
                }
                Item::Class(c) => {
                    if c.name == target {
                        defined = true;
                    }
                    for m in &c.methods {
                        if m.name == target || format!("{}.{}", c.name, m.name) == target {
                            defined = true;
                        }
                        let idents = idents_in_span(&tokens, m.span, Some(m.name_span));
                        fn_scopes.push((m.name.clone(), idents));
                    }
                }
                Item::Const(c) if c.name == target => defined = true,
                Item::Enum(e) if e.name == target => defined = true,
                Item::Interface(i) if i.name == target => defined = true,
                Item::Test(t) => {
                    let mut depth = 0usize;
                    let mut end = t.name_span.end;
                    for tok in &tokens {
                        if tok.span.start < t.name_span.end {
                            continue;
                        }
                        match tok.kind {
                            TokenKind::LBrace => depth += 1,
                            TokenKind::RBrace => {
                                depth = depth.saturating_sub(1);
                                if depth == 0 {
                                    end = tok.span.end;
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    let idents = idents_in_span(
                        &tokens,
                        Span::new(t.name_span.start, end),
                        Some(t.name_span),
                    );
                    test_refs.push((file.clone(), idents));
                }
                _ => {}
            }
        }
    }

    if !defined {
        return None;
    }

    for (caller, idents) in fn_scopes {
        for ident in idents {
            callers_of.entry(ident).or_default().push(caller.clone());
        }
    }

    // BFS backwards from `target` through `callers_of`.
    let target_ident = target.rsplit('.').next().unwrap_or(target).to_string();
    let mut reachable: HashSet<String> = HashSet::new();
    let mut queue = vec![target_ident];
    while let Some(sym) = queue.pop() {
        if !reachable.insert(sym.clone()) {
            continue;
        }
        if let Some(callers) = callers_of.get(&sym) {
            for c in callers {
                if !reachable.contains(c) {
                    queue.push(c.clone());
                }
            }
        }
    }

    let mut matched = Vec::new();
    let mut seen_files = HashSet::new();
    for (file, idents) in test_refs {
        if idents.iter().any(|id| reachable.contains(id)) && seen_files.insert(file.clone()) {
            matched.push(file);
        }
    }
    Some(matched)
}

fn idents_in_span(
    tokens: &[kode_syntax::token::Token],
    span: Span,
    exclude: Option<Span>,
) -> Vec<String> {
    let mut out = Vec::new();
    for tok in tokens {
        if tok.span.start < span.start || tok.span.end > span.end {
            continue;
        }
        if let Some(ex) = exclude {
            if tok.span.start >= ex.start && tok.span.end <= ex.end {
                continue;
            }
        }
        if let TokenKind::Ident(ident) = &tok.kind {
            out.push(ident.clone());
        }
    }
    out
}
