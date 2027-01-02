use super::*;
use kode_syntax::ast::ExternStructDecl;

// ---- per-file names and interface hashes --------------------------------

fn type_key(t: &TypeAnn) -> String {
    match &t.kind {
        TypeAnnKind::Name(n) => n.clone(),
        TypeAnnKind::Generic(n, args) => {
            let a: Vec<String> = args.iter().map(type_key).collect();
            format!("{n}<{}>", a.join(","))
        }
        TypeAnnKind::List(a) => format!("[{}]", type_key(a)),
        TypeAnnKind::Map(a) => format!("{{string:{}}}", type_key(a)),
        TypeAnnKind::Opt(a) => format!("{}?", type_key(a)),
        TypeAnnKind::Task(a) => format!("Task<{}>", type_key(a)),
        TypeAnnKind::Channel(a) => format!("Channel<{}>", type_key(a)),
        TypeAnnKind::Fn(args, ret) => {
            let a: Vec<String> = args.iter().map(type_key).collect();
            format!("fn({})->{}", a.join(","), type_key(ret))
        }
    }
}

fn params_key(params: &[kode_syntax::ast::Param]) -> String {
    let mut s = String::new();
    for p in params {
        s.push_str(&format!("{}:{};", p.name, type_key(&p.ty)));
    }
    s
}

fn fn_sig_key(f: &FnDecl, map: &SourceMap) -> String {
    let tp: Vec<&str> = f.type_params.iter().map(|(n, _)| n.as_str()).collect();
    let mut s = format!(
        "fn|pub={}|const={}|name={}|tp={}|params={}|ret={}",
        f.is_pub,
        f.is_const,
        f.name,
        tp.join(","),
        params_key(&f.params),
        f.ret.as_ref().map(type_key).unwrap_or_default()
    );
    // A const function's body affects compile-time evaluation, so treat a body
    // edit as an interface change (full check fallback).
    if f.is_const {
        s.push_str(&format!("|body={}", slice_source(map, f.span)));
    }
    s
}

fn class_sig_key(c: &ClassDecl, map: &SourceMap) -> String {
    let mut s = format!(
        "class|pub={}|name={}|tp={}|implements={}",
        c.is_pub,
        c.name,
        c.type_params
            .iter()
            .map(|(n, _)| n.as_str())
            .collect::<Vec<_>>()
            .join(","),
        c.implements
            .iter()
            .map(|(n, _)| n.as_str())
            .collect::<Vec<_>>()
            .join(",")
    );
    for f in &c.fields {
        s.push_str(&format!(
            "|field:{}:{}:weak={}:default={}",
            f.name,
            type_key(&f.ty),
            f.is_weak,
            f.default
                .as_ref()
                .map(|e| slice_source(map, e.span))
                .unwrap_or_default()
        ));
    }
    for m in &c.methods {
        s.push_str(&format!("|method:{}", fn_sig_key(m, map)));
    }
    s
}

fn iface_method_sig(m: &IfaceMethod) -> String {
    format!(
        "{}|{}|{}",
        m.name,
        params_key(&m.params),
        m.ret.as_ref().map(type_key).unwrap_or_default()
    )
}

fn interface_sig_key(i: &InterfaceDecl) -> String {
    let mut s = format!("iface|pub={}|name={}", i.is_pub, i.name);
    for m in &i.methods {
        s.push_str(&format!("|m:{}", iface_method_sig(m)));
    }
    s
}

fn enum_sig_key(e: &EnumDecl) -> String {
    let mut s = format!("enum|pub={}|name={}", e.is_pub, e.name);
    for v in &e.variants {
        s.push_str(&format!("|v:{}:{}", v.name, params_key(&v.fields)));
    }
    s
}

fn extern_sig_key(e: &ExternFnDecl) -> String {
    format!(
        "extern|pub={}|name={}|params={}|ret={}",
        e.is_pub,
        e.name,
        params_key(&e.params),
        e.ret.as_ref().map(type_key).unwrap_or_default()
    )
}

fn extern_struct_sig_key(e: &ExternStructDecl) -> String {
    format!(
        "externstruct|pub={}|name={}|fields={:?}",
        e.is_pub, e.name, e.fields
    )
}

fn const_sig_key(c: &ConstDecl, map: &SourceMap) -> String {
    format!(
        "const|pub={}|name={}|ty={}|value={}",
        c.is_pub,
        c.name,
        c.ty.as_ref().map(type_key).unwrap_or_default(),
        slice_source(map, c.value.span)
    )
}

fn import_sig_key(i: &ImportDecl) -> String {
    format!(
        "import|path={}|names={}|alias={}",
        i.path,
        i.names
            .iter()
            .map(|(n, _)| n.as_str())
            .collect::<Vec<_>>()
            .join(","),
        i.alias
            .as_ref()
            .map(|(n, _)| n.as_str())
            .unwrap_or_default()
    )
}

fn item_file(map: &SourceMap, offset: usize) -> Option<String> {
    map.file_at(offset).map(|(f, _)| f.name.clone())
}

fn slice_source(map: &SourceMap, span: Span) -> String {
    let Some((f, _)) = map.file_at(span.start) else {
        return String::new();
    };
    let a = span.start.saturating_sub(f.start).min(f.text.len());
    let b = span.end.saturating_sub(f.start).min(f.text.len());
    if a <= b && f.text.is_char_boundary(a) && f.text.is_char_boundary(b) {
        f.text[a..b].to_string()
    } else {
        String::new()
    }
}

/// Interface hash for each file: declaration signatures, without bodies.
/// A change to a body keeps the interface hash; a signature, field default,
/// import, const value, or const-function body changes it.
pub(super) fn interface_hashes(program: &Program, map: &SourceMap) -> HashMap<String, String> {
    let mut texts: BTreeMap<String, String> = map
        .files
        .iter()
        .map(|f| (f.name.clone(), String::new()))
        .collect();
    for item in &program.items {
        let (offset, key) = match item {
            Item::Fn(f) => (f.name_span.start, fn_sig_key(f, map)),
            Item::ExternFn(e) => (e.name_span.start, extern_sig_key(e)),
            Item::ExternStruct(e) => (e.name_span.start, extern_struct_sig_key(e)),
            Item::Const(c) => (c.name_span.start, const_sig_key(c, map)),
            Item::Class(c) => (c.name_span.start, class_sig_key(c, map)),
            Item::Interface(i) => (i.name_span.start, interface_sig_key(i)),
            Item::Enum(e) => (e.name_span.start, enum_sig_key(e)),
            Item::Import(i) => (i.path_span.start, import_sig_key(i)),
            Item::Test(t) => (t.name_span.start, format!("test|{}", t.name)),
            Item::Stmt(_) => continue,
        };
        if let Some(file) = item_file(map, offset) {
            if let Some(t) = texts.get_mut(&file) {
                t.push_str(&key);
                t.push('\n');
            }
        }
    }
    texts
        .into_iter()
        .map(|(f, t)| (f, kode_toolchain::sha256::hex(t.as_bytes())))
        .collect()
}

/// Names of all generic declarations, including generic classes and methods.
fn generic_names(program: &Program) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for item in &program.items {
        match item {
            Item::Fn(f) if !f.type_params.is_empty() => {
                out.insert(f.name.clone());
            }
            Item::Class(c) => {
                let class_generic = !c.type_params.is_empty();
                if class_generic {
                    out.insert(c.name.clone());
                }
                for m in &c.methods {
                    if class_generic || !m.type_params.is_empty() {
                        out.insert(m.name.clone());
                    }
                }
            }
            Item::Interface(i) => {
                for m in &i.methods {
                    if !m.name.is_empty() {
                        // An interface method can be implemented by a generic
                        // class; scanning is deliberately broad.
                        let _ = m;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

pub(super) fn generic_use_files(program: &Program, map: &SourceMap) -> BTreeSet<String> {
    let names = generic_names(program);
    let mut out = BTreeSet::new();
    if names.is_empty() {
        return out;
    }
    for f in &map.files {
        if names.iter().any(|n| !n.is_empty() && f.text.contains(n)) {
            out.insert(f.name.clone());
        }
    }
    out
}

/// Every declaration name in a file. A changed file's names are scanned for in
/// unchanged files to decide which callers need checking again.
pub(super) fn file_names(program: &Program, map: &SourceMap) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut add = |offset: usize, name: &str| {
        if name.is_empty() {
            return;
        }
        if let Some(file) = item_file(map, offset) {
            out.entry(file).or_default().insert(name.to_string());
        }
    };
    for item in &program.items {
        match item {
            Item::Fn(f) => add(f.name_span.start, &f.name),
            Item::ExternFn(e) => add(e.name_span.start, &e.name),
            Item::ExternStruct(e) => add(e.name_span.start, &e.name),
            Item::Const(c) => add(c.name_span.start, &c.name),
            Item::Class(c) => {
                add(c.name_span.start, &c.name);
                for f in &c.fields {
                    add(f.name_span.start, &f.name);
                }
                for m in &c.methods {
                    add(m.name_span.start, &m.name);
                    add(m.name_span.start, &format!("{}.{}", c.name, m.name));
                }
            }
            Item::Interface(i) => {
                add(i.name_span.start, &i.name);
                for m in &i.methods {
                    add(m.name_span.start, &m.name);
                }
            }
            Item::Enum(e) => {
                add(e.name_span.start, &e.name);
                for v in &e.variants {
                    add(v.name_span.start, &v.name);
                }
            }
            Item::Test(t) => add(t.name_span.start, &t.name),
            Item::Import(_) | Item::Stmt(_) => {}
        }
    }
    out.into_iter()
        .map(|(f, ns)| (f, ns.into_iter().collect()))
        .collect()
}
