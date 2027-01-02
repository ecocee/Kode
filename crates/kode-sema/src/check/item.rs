use std::collections::HashSet;

use kode_diagnostics::{Diagnostic, Span};
use kode_syntax::ast::*;

use super::{
    CStructInfo, Checker, ClassInfo, EnumInfo, ExternFnInfo, FieldInfo, FnSig, IfaceMethod,
    InterfaceInfo,
};
use crate::builtins;
use crate::types::{CFieldKind, Type};

/// The types a written annotation can name, in one place so every "unknown
/// type" hint stays true.
const AVAILABLE_TYPES: &str =
    "The types are int, float, bool, string, bytes, ptr, your classes, interfaces and \
                              enums, [T] for a list, {string: T} for a map, T? for an optional, \
                              Task<T>, Channel<T> and fn(T) -> U";

/// A scalar or pointer type in an `extern fn` signature (ADR 0076).
fn extern_scalar(ck: &mut Checker, ann: &TypeAnn) -> Option<Type> {
    match &ann.kind {
        TypeAnnKind::Name(n) => match n.as_str() {
            "int" => Some(Type::Int),
            "float" => Some(Type::Float),
            "bool" => Some(Type::Bool),
            "ptr" => Some(Type::Ptr),
            _ => {
                if ck.cstruct_index.contains_key(n) {
                    Some(Type::CStruct(n.clone()))
                } else {
                    None
                }
            }
        },
        _ => None,
    }
}

/// A C callback parameter: scalar or pointer parameters and a scalar, pointer or
/// unit return. Captures, strings and collections do not cross as callbacks.
fn extern_callback(ck: &mut Checker, ann: &TypeAnn) -> Option<Type> {
    let TypeAnnKind::Fn(params, ret) = &ann.kind else {
        return None;
    };
    let ps = params
        .iter()
        .map(|p| extern_scalar(ck, p))
        .collect::<Option<Vec<_>>>()?;
    let r = match &ret.kind {
        TypeAnnKind::Name(n) if n == "nothing" => Type::Unit,
        _ => extern_scalar(ck, ret)?,
    };
    Some(Type::Fn(ps, Box::new(r)))
}

/// A parameter an `extern fn` can take: a scalar, `ptr`, `string` (copied to a
/// temporary NUL-terminated C string for the call) or a callback.
fn extern_param(ck: &mut Checker, ann: &TypeAnn) -> Option<Type> {
    match &ann.kind {
        TypeAnnKind::Name(n) if n == "string" => Some(Type::Str),
        TypeAnnKind::Fn(..) => extern_callback(ck, ann),
        _ => extern_scalar(ck, ann),
    }
}

/// A return an `extern fn` can give: a scalar or `ptr`. String returns and
/// callback returns have no ownership rule in this slice.
fn extern_return(ck: &mut Checker, ann: &TypeAnn) -> Option<Type> {
    extern_scalar(ck, ann)
}

/// `u8`, `i32`, `uint16`, `f64`: fixed-width names from other languages. Kode
/// has one `int` and one `float`, both 64-bit, and no sized variants yet.
fn is_fixed_width_number(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let digits = lower.trim_start_matches(|c: char| !c.is_ascii_digit());
    let prefix = &lower[..lower.len() - digits.len()];
    matches!(prefix, "u" | "i" | "uint" | "f") && matches!(digits, "8" | "16" | "32" | "64" | "128")
}

impl Checker {
    pub(crate) fn resolve_type(&mut self, ann: &TypeAnn) -> Option<Type> {
        match &ann.kind {
            TypeAnnKind::Name(n) => {
                if let Some(t) = Type::from_name(n) {
                    Some(t)
                } else if self.generic_class_index.contains_key(n) {
                    self.errors.push(
                        Diagnostic::error(
                            "E0423",
                            format!("`{n}` is a generic class, so it needs type arguments"),
                            ann.span,
                        )
                        .with_help(format!("write `{n}<int>`, not `{n}`")),
                    );
                    None
                } else if self.class_index.contains_key(n) {
                    Some(Type::Class(n.clone()))
                } else if self.interface_index.contains_key(n) {
                    Some(Type::Interface(n.clone()))
                } else if self.enum_index.contains_key(n) {
                    Some(Type::Enum(n.clone()))
                } else if self.cstruct_index.contains_key(n) {
                    Some(Type::CStruct(n.clone()))
                } else {
                    let help = if is_fixed_width_number(n) {
                        format!(
                            "`{n}` is a fixed-width number, which Kode does not have yet (planned; see \
                             docs/planning/ROADMAP.md). `int` is already 64-bit and `float` is 64-bit. "
                        ) + AVAILABLE_TYPES
                    } else {
                        AVAILABLE_TYPES.to_string()
                    };
                    self.errors.push(
                        Diagnostic::error("E0303", format!("unknown type `{n}`"), ann.span)
                            .with_help(help),
                    );
                    None
                }
            }
            // `Box<int>`: one class per set of type arguments (ADR 0040).
            TypeAnnKind::Generic(n, args) => {
                let mut types = Vec::new();
                for a in args {
                    types.push(self.resolve_type(a)?);
                }
                let name = self.instantiate_class(n, &types, ann.span)?;
                Some(Type::Class(name))
            }
            TypeAnnKind::List(inner) => {
                let t = self.resolve_type(inner)?;
                // Optional scalars are now allowed in lists (ADR 0041 follow-up):
                // they are stored as a 16-byte value+flag pair.
                Some(Type::List(Box::new(t)))
            }
            TypeAnnKind::Map(inner) => {
                let t = self.resolve_type(inner)?;
                // Optional scalars are stored as wide value+flag entries (ADR 0074).
                Some(Type::Map(Box::new(t)))
            }
            TypeAnnKind::Fn(params, ret) => {
                let ps: Vec<Type> = params
                    .iter()
                    .map(|p| self.resolve_type(p))
                    .collect::<Option<Vec<_>>>()?;
                Some(Type::Fn(ps, Box::new(self.resolve_type(ret)?)))
            }
            TypeAnnKind::Task(inner) => Some(Type::Task(Box::new(self.resolve_type(inner)?))),
            TypeAnnKind::Channel(inner) => {
                let t = self.resolve_type(inner)?;
                if !Type::is_sendable(&t) {
                    self.errors.push(
                        Diagnostic::error("E0243", crate::types::CHANNEL_PAYLOAD_MESSAGE, ann.span)
                            .with_help(crate::types::CHANNEL_PAYLOAD_HELP),
                    );
                    return None;
                }
                Some(Type::Chan(Box::new(t)))
            }
            TypeAnnKind::Opt(inner) => {
                let t = self.resolve_type(inner)?;
                if !t.is_ref() && !matches!(t, Type::Int | Type::Float | Type::Bool) {
                    self.errors.push(
                        Diagnostic::error(
                            "E0219",
                            format!("`{}?` is not supported yet", t.name()),
                            ann.span,
                        )
                        .with_help("optionals work for string, lists, maps and classes"),
                    );
                    return None;
                }
                Some(Type::Opt(Box::new(t)))
            }
        }
    }

    pub(crate) fn collect(&mut self, program: &Program) {
        // 1. class and enum names
        for item in &program.items {
            match item {
                Item::Class(c) => {
                    if self.class_index.contains_key(&c.name)
                        || self.enum_index.contains_key(&c.name)
                        || self.interface_index.contains_key(&c.name)
                    {
                        let what = if c.name == "Error" {
                            "is built in"
                        } else {
                            "is defined twice"
                        };
                        self.errors.push(Diagnostic::error(
                            "E0301",
                            format!("the class `{}` {what}", c.name),
                            c.name_span,
                        ));
                    } else if !c.type_params.is_empty() {
                        for m in &c.methods {
                            if !m.type_params.is_empty() {
                                self.errors.push(
                                    Diagnostic::error(
                                        "E0252",
                                        format!(
                                            "the method `{}.{}` cannot have type parameters yet: `{}` already has its own",
                                            c.name, m.name, c.name
                                        ),
                                        m.name_span,
                                    )
                                    .with_help("take the class's type parameter instead, or move the method out as a free `fn`"),
                                );
                            }
                        }
                        // A generic class is a template: it has no class entry of
                        // its own, only one per set of type arguments (ADR 0040).
                        self.generic_class_index
                            .insert(c.name.clone(), self.generic_classes.len());
                        self.generic_classes.push(c.clone());
                    } else {
                        self.class_index.insert(c.name.clone(), self.classes.len());
                        self.classes.push(ClassInfo {
                            name: c.name.clone(),
                            fields: Vec::new(),
                            methods: Default::default(),
                            implements: Vec::new(),
                        });
                    }
                }
                Item::Enum(e) => {
                    if self.class_index.contains_key(&e.name)
                        || self.enum_index.contains_key(&e.name)
                        || self.interface_index.contains_key(&e.name)
                    {
                        self.errors.push(Diagnostic::error(
                            "E0301",
                            format!("the name `{}` is defined twice", e.name),
                            e.name_span,
                        ));
                    } else {
                        self.enum_index.insert(e.name.clone(), self.enums.len());
                        self.enums.push(EnumInfo {
                            name: e.name.clone(),
                            variants: e.variants.iter().map(|v| v.name.clone()).collect(),
                            // Filled by 1c, once every declared name is known.
                            fields: vec![Vec::new(); e.variants.len()],
                        });
                    }
                }
                Item::Interface(i) => {
                    if self.class_index.contains_key(&i.name)
                        || self.enum_index.contains_key(&i.name)
                        || self.interface_index.contains_key(&i.name)
                    {
                        self.errors.push(Diagnostic::error(
                            "E0301",
                            format!("the name `{}` is defined twice", i.name),
                            i.name_span,
                        ));
                    } else {
                        self.interface_index
                            .insert(i.name.clone(), self.interfaces.len());
                        self.interfaces.push(InterfaceInfo {
                            name: i.name.clone(),
                            methods: Vec::new(),
                        });
                    }
                }
                Item::ExternStruct(s) => {
                    if self.class_index.contains_key(&s.name)
                        || self.enum_index.contains_key(&s.name)
                        || self.interface_index.contains_key(&s.name)
                        || self.fn_index.contains_key(&s.name)
                        || self.extern_fns.contains_key(&s.name)
                        || self.consts.contains_key(&s.name)
                        || self.cstruct_index.contains_key(&s.name)
                        || builtins::lookup(&s.name).is_some()
                        || crate::std_fns::find_free(&s.name).is_some()
                    {
                        self.errors.push(Diagnostic::error(
                            "E0301",
                            format!("the name `{}` is defined twice", s.name),
                            s.name_span,
                        ));
                    } else {
                        self.cstruct_index
                            .insert(s.name.clone(), self.cstructs.len());
                        self.cstructs.push(CStructInfo {
                            name: s.name.clone(),
                            fields: Vec::new(),
                        });
                    }
                }
                _ => {}
            }
        }
        self.collect_extern_structs(program);
        // 1b. interface method signatures
        for item in &program.items {
            let Item::Interface(i) = item else { continue };
            let Some(&ii) = self.interface_index.get(&i.name) else {
                continue;
            };
            let mut methods: Vec<IfaceMethod> = Vec::new();
            for m in &i.methods {
                if methods.iter().any(|x| x.name == m.name) {
                    self.errors.push(Diagnostic::error(
                        "E0306",
                        format!("the method `{}` appears twice in this interface", m.name),
                        m.name_span,
                    ));
                }
                let mut params: Vec<(String, Type)> = Vec::new();
                for p in &m.params {
                    if params.iter().any(|(n, _)| *n == p.name) {
                        self.errors.push(Diagnostic::error(
                            "E0306",
                            format!("the parameter `{}` appears twice", p.name),
                            p.name_span,
                        ));
                    }
                    let ty = self.resolve_type(&p.ty).unwrap_or(Type::Int);
                    params.push((p.name.clone(), ty));
                }
                let ret = match &m.ret {
                    Some(a) => self.resolve_type(a).unwrap_or(Type::Unit),
                    None => Type::Unit,
                };
                methods.push(IfaceMethod {
                    name: m.name.clone(),
                    params,
                    ret,
                });
            }
            self.interfaces[ii].methods = methods;
        }
        // 1c. enum variant fields (ADR 0039): resolved once every name exists,
        // so a variant may carry a class or another enum declared later.
        // A duplicate enum name reuses the first entry (and is reported as an
        // error in pass 1); do not let the duplicate overwrite its fields,
        // since the two declarations may have different variant shapes.
        let mut enum_fields_done: HashSet<String> = HashSet::new();
        for item in &program.items {
            let Item::Enum(e) = item else { continue };
            if !enum_fields_done.insert(e.name.clone()) {
                continue;
            }
            let Some(&ei) = self.enum_index.get(&e.name) else {
                continue;
            };
            let mut fields: Vec<Vec<(String, Type)>> = Vec::new();
            for v in &e.variants {
                let mut f: Vec<(String, Type)> = Vec::new();
                for p in &v.fields {
                    if f.iter().any(|(n, _)| *n == p.name) {
                        self.errors.push(Diagnostic::error(
                            "E0306",
                            format!("the field `{}` appears twice in this variant", p.name),
                            p.name_span,
                        ));
                    }
                    let ty = self.resolve_type(&p.ty).unwrap_or(Type::Int);
                    f.push((p.name.clone(), ty));
                }
                fields.push(f);
            }
            self.enums[ei].fields = fields;
        }
        // 2. class fields
        let mut done = HashSet::new();
        for item in &program.items {
            let Item::Class(c) = item else { continue };
            // A generic class has no instance yet: its fields and methods are
            // collected per instantiation, which is the next slice of ADR 0040.
            if !done.insert(c.name.clone()) || c.name == "Error" || !c.type_params.is_empty() {
                continue;
            }
            let ci = self.class_index[&c.name];
            let mut implements = Vec::new();
            for (iname, ispan) in &c.implements {
                if !self.interface_index.contains_key(iname) {
                    self.errors.push(
                        Diagnostic::error("E0303", format!("unknown interface `{iname}`"), *ispan)
                            .with_help("declare it first with `interface Name { ... }`"),
                    );
                } else if implements.contains(iname) {
                    self.errors.push(Diagnostic::error(
                        "E0301",
                        format!("the interface `{iname}` is listed twice"),
                        *ispan,
                    ));
                } else {
                    implements.push(iname.clone());
                }
            }
            self.classes[ci].implements = implements;
            let mut fields: Vec<FieldInfo> = Vec::new();
            for f in &c.fields {
                if fields.iter().any(|x| x.name == f.name) {
                    self.errors.push(Diagnostic::error(
                        "E0306",
                        format!("the field `{}` appears twice", f.name),
                        f.name_span,
                    ));
                }
                let ty = self.resolve_type(&f.ty).unwrap_or(Type::Int);
                if f.is_weak {
                    let is_class = match &ty {
                        Type::Class(_) => true,
                        Type::Opt(inner) => matches!(inner.as_ref(), Type::Class(_)),
                        _ => false,
                    };
                    if !is_class {
                        self.errors.push(Diagnostic::error(
                            "E0415",
                            format!(
                                "`weak` can only be used on class fields, not `{}`",
                                ty.name()
                            ),
                            f.name_span,
                        ));
                    }
                }
                fields.push(FieldInfo {
                    name: f.name.clone(),
                    ty,
                    default: f.default.clone(),
                    is_weak: f.is_weak,
                });
            }
            self.classes[ci].fields = fields;
        }
        self.collect_consts(program);
        self.collect_fns(program);
        self.collect_extern_fns(program);
        self.check_implements(program);
        self.collect_modules();
        if self.classes.len() > 256 {
            let span = program
                .items
                .iter()
                .rev()
                .find_map(|i| match i {
                    Item::Class(c) => Some(c.name_span),
                    _ => None,
                })
                .unwrap_or_default();
            self.errors.push(Diagnostic::error(
                "E0239",
                "too many classes: at most 256 are supported",
                span,
            ));
        }
    }

    /// A module name is a qualifier, not a value: it may not repeat or hide a
    /// declaration in the shared namespace.
    fn collect_modules(&mut self) {
        let mut index = std::collections::HashMap::new();
        for (i, m) in self.modules.iter().enumerate() {
            if index.contains_key(&m.alias) {
                self.errors.push(Diagnostic::error(
                    "E0408",
                    format!("the module name `{}` is imported twice", m.alias),
                    m.span,
                ));
            } else if self.fn_index.contains_key(&m.alias)
                || self.consts.contains_key(&m.alias)
                || self.class_index.contains_key(&m.alias)
                || self.enum_index.contains_key(&m.alias)
                || self.interface_index.contains_key(&m.alias)
            {
                self.errors.push(
                    Diagnostic::error(
                        "E0409",
                        format!("the module name `{}` hides another declaration", m.alias),
                        m.span,
                    )
                    .with_help("choose another name, for example `import \"...\" as pkg`"),
                );
            } else {
                index.insert(m.alias.clone(), i);
            }
        }
        self.module_index = index;
    }

    /// Every class must provide every method of each interface it lists.
    fn check_implements(&mut self, program: &Program) {
        for item in &program.items {
            let Item::Class(c) = item else { continue };
            // A generic class is checked per instantiation, where its type
            // parameters are concrete (ADR 0040).
            if !c.type_params.is_empty() {
                continue;
            }
            let Some(&ci) = self.class_index.get(&c.name) else {
                continue;
            };
            let implements = self.classes[ci].implements.clone();
            let methods = self.classes[ci].methods.clone();
            for iname in implements {
                let Some(&ii) = self.interface_index.get(&iname) else {
                    continue;
                };
                let wanted = self.interfaces[ii].methods.clone();
                for m in wanted {
                    match methods.get(&m.name).copied() {
                        None => self.errors.push(
                            Diagnostic::error(
                                "E0234",
                                format!(
                                    "`{}` implements `{iname}` but has no method `{}`",
                                    c.name, m.name
                                ),
                                c.name_span,
                            )
                            .with_help("add the method with the same parameters and return type"),
                        ),
                        Some(mi) => {
                            let sig = self.fns[mi].clone();
                            let got: Vec<Type> =
                                sig.params.iter().skip(1).map(|(_, t)| t.clone()).collect();
                            let want: Vec<Type> = m.params.iter().map(|(_, t)| t.clone()).collect();
                            if got != want || sig.ret != m.ret {
                                self.errors.push(
                                    Diagnostic::error(
                                        "E0235",
                                        format!("`{}` does not match the signature of `{iname}.{}`", sig.name, m.name),
                                        c.name_span,
                                    )
                                    .with_help("the parameter types and the return type must match exactly"),
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    fn collect_consts(&mut self, program: &Program) {
        // `const fn` declarations first: a constant initialiser may call one.
        // Methods and generic declarations cannot be const in this slice, so
        // only free functions with no type parameters enter the table.
        let mut const_fns: std::collections::HashMap<String, super::const_eval::ConstFnInfo> =
            std::collections::HashMap::new();
        for item in &program.items {
            let Item::Fn(f) = item else { continue };
            if !f.is_const || !f.type_params.is_empty() {
                continue;
            }
            match super::const_eval::check_const_signature(f) {
                Ok((params, ret)) => {
                    const_fns.insert(
                        f.name.clone(),
                        super::const_eval::ConstFnInfo {
                            decl: f,
                            params,
                            ret,
                        },
                    );
                }
                Err(d) => self.errors.push(d),
            }
        }
        for item in &program.items {
            let Item::Const(c) = item else { continue };
            let (ty, val) = {
                let mut ev = super::const_eval::ConstEval::new(&const_fns, &self.consts);
                match ev.eval_const(&c.value) {
                    Ok(v) => v,
                    Err(d) => {
                        self.errors.push(d);
                        continue;
                    }
                }
            };
            if let Some(ann) = &c.ty {
                if let Some(want) = self.resolve_type(ann) {
                    if want != ty {
                        self.errors.push(Diagnostic::error(
                            "E0202",
                            format!(
                                "`{}` is declared {} but its value is {}",
                                c.name,
                                want.article(),
                                ty.article()
                            ),
                            c.value.span,
                        ));
                        continue;
                    }
                }
            }
            if self.consts.contains_key(&c.name) {
                self.errors.push(Diagnostic::error(
                    "E0308",
                    format!("the constant `{}` is defined twice", c.name),
                    c.name_span,
                ));
                continue;
            }
            self.consts.insert(c.name.clone(), (ty, val));
        }
    }

    /// `extern fn name(a: int) -> int`: validate the scalar signature and record
    /// it for the call checker and MIR lowering.
    fn collect_extern_fns(&mut self, program: &Program) {
        for item in &program.items {
            let Item::ExternFn(e) = item else { continue };
            if e.name.starts_with("kode_") {
                self.errors.push(
                    Diagnostic::error(
                        "E0428",
                        format!(
                            "the extern function `{}` uses the reserved `kode_` prefix",
                            e.name
                        ),
                        e.name_span,
                    )
                    .with_help(
                        "use the C symbol name directly; `kode_` names belong to the runtime",
                    ),
                );
                continue;
            }
            if self.extern_fns.contains_key(&e.name)
                || self.fn_index.contains_key(&e.name)
                || self.class_index.contains_key(&e.name)
                || self.consts.contains_key(&e.name)
                || builtins::lookup(&e.name).is_some()
                || crate::std_fns::find_free(&e.name).is_some()
            {
                self.errors.push(
                    Diagnostic::error(
                        "E0428",
                        format!("the extern function name `{}` is already used", e.name),
                        e.name_span,
                    )
                    .with_help("choose another name or rename the declaration"),
                );
                continue;
            }
            let mut params = Vec::new();
            let mut ok = true;
            for p in &e.params {
                match extern_param(self, &p.ty) {
                    Some(t) => params.push((p.name.clone(), t)),
                    None => {
                        self.errors.push(
                            Diagnostic::error(
                                "E0427",
                                format!(
                                    "the extern parameter `{}` must be int, float, bool, string, ptr or a callback of those",
                                    p.name
                                ),
                                p.ty.span,
                            )
                            .with_help("lists, maps, classes and optionals have no C ABI mapping; a callback can only take scalars or ptr"),
                        );
                        ok = false;
                    }
                }
            }
            let ret = match &e.ret {
                None => Type::Unit,
                Some(a) => match extern_return(self, a) {
                    Some(t) => t,
                    None => {
                        self.errors.push(
                            Diagnostic::error(
                                "E0427",
                                format!("the extern function `{}` must return int, float, bool, ptr or nothing", e.name),
                                a.span,
                            )
                            .with_help("returning string, a list, a map, a class, an optional or a callback has no ownership rule yet"),
                        );
                        ok = false;
                        Type::Unit
                    }
                },
            };
            if ok {
                self.extern_fns.insert(
                    e.name.clone(),
                    ExternFnInfo {
                        name: e.name.clone(),
                        params,
                        ret,
                    },
                );
            }
        }
    }

    fn collect_extern_structs(&mut self, program: &Program) {
        for item in &program.items {
            let Item::ExternStruct(e) = item else {
                continue;
            };
            let Some(&si) = self.cstruct_index.get(&e.name) else {
                continue;
            };
            // Duplicate field names are rejected.
            let mut field_names: Vec<String> = Vec::new();
            let mut fields: Vec<(String, CFieldKind)> = Vec::new();
            for f in &e.fields {
                if field_names.contains(&f.name) {
                    self.errors.push(Diagnostic::error(
                        "E0228",
                        format!("the field `{}` appears twice", f.name),
                        f.name_span,
                    ));
                    continue;
                }
                field_names.push(f.name.clone());
                if let Some(kind) = self.extern_field_kind(&f.ty) {
                    fields.push((f.name.clone(), kind));
                }
            }
            self.cstructs[si].fields = fields;
        }
    }

    fn extern_field_kind(&mut self, ann: &TypeAnn) -> Option<CFieldKind> {
        match &ann.kind {
            TypeAnnKind::Name(n) => match n.as_str() {
                "u8" => Some(CFieldKind::U8),
                "i8" => Some(CFieldKind::I8),
                "u16" => Some(CFieldKind::U16),
                "i16" => Some(CFieldKind::I16),
                "u32" => Some(CFieldKind::U32),
                "i32" => Some(CFieldKind::I32),
                "u64" => Some(CFieldKind::U64),
                "i64" => Some(CFieldKind::I64),
                "f32" => Some(CFieldKind::F32),
                "f64" => Some(CFieldKind::F64),
                "int" => Some(CFieldKind::I64),
                "float" => Some(CFieldKind::F64),
                "bool" => Some(CFieldKind::Bool),
                "ptr" => Some(CFieldKind::Ptr),
                other => {
                    if let Some(&si) = self.cstruct_index.get(other) {
                        Some(CFieldKind::CStruct(si))
                    } else if is_fixed_width_number(other) {
                        self.errors.push(Diagnostic::error(
                            "E0427",
                            format!("`{other}` is not a supported C field type"),
                            ann.span,
                        ).with_help("use u8, i8, u16, i16, u32, i32, u64, i64, f32, f64, bool, ptr, int, float, or another extern struct"));
                        None
                    } else {
                        self.errors.push(
                            Diagnostic::error("E0303", format!("unknown type `{other}`"), ann.span)
                                .with_help(
                                    "an extern struct field must be a C scalar or an extern struct",
                                ),
                        );
                        None
                    }
                }
            },
            _ => {
                self.errors.push(Diagnostic::error(
                    "E0427",
                    "an extern struct field must be a C scalar or an extern struct",
                    ann.span,
                ));
                None
            }
        }
    }

    fn collect_fns(&mut self, program: &Program) {
        for (cls, f) in program.fn_decls() {
            // Methods of a generic class arrive with their instance.
            if let Some(c) = cls {
                if !c.type_params.is_empty() {
                    continue;
                }
            }
            if !f.type_params.is_empty() {
                self.collect_generic(cls, f);
                continue;
            }
            let mut params: Vec<(String, Type)> = Vec::new();
            if let Some(c) = cls {
                params.push(("this".into(), Type::Class(c.name.clone())));
            }
            let field_names: Vec<String> = cls
                .and_then(|c| self.class_index.get(&c.name))
                .map(|&ci| {
                    self.classes[ci]
                        .fields
                        .iter()
                        .map(|f| f.name.clone())
                        .collect()
                })
                .unwrap_or_default();
            for p in &f.params {
                if params.iter().any(|(n, _)| *n == p.name) {
                    self.errors.push(Diagnostic::error(
                        "E0306",
                        format!("the parameter `{}` appears twice", p.name),
                        p.name_span,
                    ));
                }
                if field_names.contains(&p.name) {
                    self.errors.push(
                        Diagnostic::error(
                            "E0228",
                            format!("the parameter `{}` has the same name as a field", p.name),
                            p.name_span,
                        )
                        .with_help("rename the parameter; inside a method a field is used by its plain name"),
                    );
                }
                let ty = self.resolve_type(&p.ty).unwrap_or(Type::Int);
                params.push((p.name.clone(), ty));
            }
            let ret = match &f.ret {
                Some(a) => self.resolve_type(a).unwrap_or(Type::Unit),
                None => Type::Unit,
            };
            let index = self.fns.len();
            let name = match cls {
                None => {
                    if builtins::lookup(&f.name).is_some()
                        || crate::std_fns::find_free(&f.name).is_some()
                        || f.name == "serve"
                        || f.name == "serve_tls"
                    {
                        self.errors.push(
                            Diagnostic::error(
                                "E0302",
                                format!(
                                    "`{}` is a built-in function and cannot be redefined",
                                    f.name
                                ),
                                f.name_span,
                            )
                            .with_help("pick another name"),
                        );
                    } else if self.fn_index.contains_key(&f.name)
                        || self.class_index.contains_key(&f.name)
                    {
                        self.errors.push(Diagnostic::error(
                            "E0301",
                            format!("the name `{}` is defined twice", f.name),
                            f.name_span,
                        ));
                    } else {
                        self.fn_index.insert(f.name.clone(), index);
                    }
                    f.name.clone()
                }
                Some(c) => {
                    if let Some(&ci) = self.class_index.get(&c.name) {
                        if self.classes[ci].methods.contains_key(&f.name) {
                            self.errors.push(Diagnostic::error(
                                "E0301",
                                format!("the method `{}` is defined twice", f.name),
                                f.name_span,
                            ));
                        } else {
                            self.classes[ci].methods.insert(f.name.clone(), index);
                        }
                    }
                    format!("{}.{}", c.name, f.name)
                }
            };
            self.fns.push(FnSig {
                name,
                params,
                ret,
                class: cls.map(|c| c.name.clone()),
                type_params: Vec::new(),
                is_const: f.is_const,
            });
            self.bodies.push(f.clone());
            self.direct_throw.push(false);
            self.calls.push(Vec::new());
            self.skip_bodies.push(false);
        }
    }

    /// A generic declaration is not a function yet: it is checked once per set of
    /// concrete type arguments (ADR 0030).
    fn collect_generic(&mut self, cls: Option<&ClassDecl>, f: &FnDecl) {
        if f.is_const {
            self.errors.push(
                Diagnostic::error(
                    "E0426",
                    format!("the const function `{}` cannot have type parameters yet", f.name),
                    f.name_span,
                )
                .with_help("remove the type parameters; const functions work on int, float, bool and string"),
            );
            return;
        }
        // A method may declare its own type parameters; one instance is compiled
        // per set of arguments, with `this` first (ADR 0040 slice 1c).
        if let Some(c) = cls {
            if !c.type_params.is_empty() {
                self.errors.push(
                    Diagnostic::error(
                        "E0252",
                        format!(
                            "the method `{}.{}` cannot have type parameters yet: `{}` already has its own",
                            c.name, f.name, c.name
                        ),
                        f.name_span,
                    )
                    .with_help("take the class's type parameter instead, or move the method out as a free `fn`"),
                );
                return;
            }
            if self.classes[self.class_index[&c.name]]
                .methods
                .contains_key(&f.name)
                || self
                    .class_generic_index
                    .contains_key(&(c.name.clone(), f.name.clone()))
            {
                self.errors.push(Diagnostic::error(
                    "E0306",
                    format!("the method `{}` appears twice", f.name),
                    f.name_span,
                ));
                return;
            }
        }
        let mut seen = HashSet::new();
        for (name, span) in &f.type_params {
            if !seen.insert(name.clone()) {
                self.errors.push(Diagnostic::error(
                    "E0306",
                    format!("the type parameter `{name}` appears twice"),
                    *span,
                ));
            }
        }
        if builtins::lookup(&f.name).is_some()
            || crate::std_fns::find_free(&f.name).is_some()
            || f.name == "serve"
            || f.name == "serve_tls"
        {
            self.errors.push(
                Diagnostic::error(
                    "E0302",
                    format!(
                        "`{}` is a built-in function and cannot be redefined",
                        f.name
                    ),
                    f.name_span,
                )
                .with_help("pick another name"),
            );
        } else if self.fn_index.contains_key(&f.name)
            || self.generic_index.contains_key(&f.name)
            || self.class_index.contains_key(&f.name)
            || self.consts.contains_key(&f.name)
        {
            self.errors.push(Diagnostic::error(
                "E0301",
                format!("the name `{}` is defined twice", f.name),
                f.name_span,
            ));
        } else {
            match cls {
                Some(c) => {
                    // Free-function name rules do not apply: a method lives in
                    // its class's namespace.
                    self.class_generic_index
                        .insert((c.name.clone(), f.name.clone()), self.generic_decls.len());
                }
                None => {
                    self.generic_index
                        .insert(f.name.clone(), self.generic_decls.len());
                }
            }
            self.generic_decl_class.push(cls.map(|c| c.name.clone()));
            self.generic_decls.push(f.clone());
        }
    }

    pub(crate) fn check_fn(&mut self, f: &FnDecl, index: usize, class: Option<&str>) {
        let sig = self.fns[index].clone();
        self.reset_context();
        self.in_fn = true;
        self.cur_fn = Some(index);
        self.cur_class = class.and_then(|c| self.class_index.get(c).copied());
        let skip = usize::from(class.is_some());
        for (i, (name, ty)) in sig.params.iter().enumerate() {
            let span = if i < skip {
                f.name_span
            } else {
                f.params[i - skip].name_span
            };
            self.scopes.declare(name, ty.clone(), span, true);
        }
        self.ret_type = sig.ret.clone();

        match &f.body {
            FnBody::Block(stmts) => {
                for s in stmts {
                    self.stmt(s);
                }
                if sig.ret != Type::Unit && !super::stmt::always_returns(stmts) {
                    self.errors.push(
                        Diagnostic::error(
                            "E0305",
                            format!("`{}` must return {} on every path", f.name, sig.ret.article()),
                            f.name_span,
                        )
                        .with_help("end the function with a `return`, or give both branches of the last `if` a `return`"),
                    );
                }
            }
            FnBody::Expr(e) => {
                if let Some(t) = self.expr(e) {
                    if !self.assignable(&t, &sig.ret) {
                        let help = if f.ret.is_none() && t != Type::Unit {
                            format!("write `-> {}` after the parameters", t.name())
                        } else {
                            format!("the body should give {}", sig.ret.article())
                        };
                        self.errors.push(
                            Diagnostic::error(
                                "E0304",
                                format!(
                                    "`{}` is declared to give {} but the body gives {}",
                                    f.name,
                                    sig.ret.article(),
                                    t.article()
                                ),
                                e.span,
                            )
                            .with_help(help),
                        );
                    } else {
                        self.retype(e, &sig.ret);
                    }
                }
            }
        }
        self.pop_scope();
    }

    pub(crate) fn check_field_defaults(
        &mut self,
        program: &Program,
        should_check: &dyn Fn(Span) -> bool,
    ) {
        for item in &program.items {
            let Item::Class(c) = item else { continue };
            if !should_check(c.name_span) {
                continue;
            }
            // A generic class is checked per instantiation, where its type
            // parameters are concrete (ADR 0040).
            if !c.type_params.is_empty() {
                continue;
            }
            let Some(&ci) = self.class_index.get(&c.name) else {
                continue;
            };
            if c.name == "Error" {
                continue;
            }
            let fields = self.classes[ci].fields.clone();
            for f in fields {
                if let Some(d) = &f.default {
                    self.reset_context();
                    let got = self.expr(d);
                    self.coerce(d, got, &f.ty, "the default value", "E0202");
                    self.pop_scope();
                }
            }
        }
    }
}
