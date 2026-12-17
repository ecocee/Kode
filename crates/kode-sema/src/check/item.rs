use std::collections::HashSet;

use kode_diagnostics::Diagnostic;
use kode_syntax::ast::*;

use super::{
    Checker, ClassInfo, ConstVal, EnumInfo, ExternFnInfo, FieldInfo, FnSig, IfaceMethod,
    InterfaceInfo,
};
use crate::builtins;
use crate::types::Type;

/// The types a written annotation can name, in one place so every "unknown
/// type" hint stays true.
const AVAILABLE_TYPES: &str =
    "The types are int, float, bool, string, bytes, your classes, interfaces and \
                              enums, [T] for a list, {string: T} for a map, T? for an optional, \
                              Task<T>, Channel<T> and fn(T) -> U";

/// The only types an `extern fn` may name in this slice. C strings and structs
/// stay behind the boundary until an ownership model exists (ADR 0062).
fn extern_scalar(ann: &TypeAnn) -> Option<Type> {
    match &ann.kind {
        TypeAnnKind::Name(n) => match n.as_str() {
            "int" => Some(Type::Int),
            "float" => Some(Type::Float),
            "bool" => Some(Type::Bool),
            _ => None,
        },
        _ => None,
    }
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
                if crate::types::is_opt_scalar(&t).is_some() {
                    self.errors.push(
                        Diagnostic::error(
                            "E0219",
                            format!("a list of `{}` is not supported yet", t.name()),
                            ann.span,
                        )
                        .with_help(
                            "keep the value and a `bool` in a class or two separate lists for now",
                        ),
                    );
                    return None;
                }
                Some(Type::List(Box::new(t)))
            }
            TypeAnnKind::Map(inner) => {
                let t = self.resolve_type(inner)?;
                if crate::types::is_opt_scalar(&t).is_some() {
                    self.errors.push(
                        Diagnostic::error(
                            "E0219",
                            format!("a map of `{}` is not supported yet", t.name()),
                            ann.span,
                        )
                        .with_help("keep the value and a `bool` in a class for now"),
                    );
                    return None;
                }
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
                _ => {}
            }
        }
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
        for item in &program.items {
            let Item::Const(c) = item else { continue };
            let mut overflow_const = false;
            let value = match &c.value.kind {
                ExprKind::Int(v) => Some((Type::Int, ConstVal::Int(*v))),
                ExprKind::Float(v) => Some((Type::Float, ConstVal::Float(*v))),
                ExprKind::Bool(v) => Some((Type::Bool, ConstVal::Bool(*v))),
                ExprKind::Str(s) => Some((Type::Str, ConstVal::Str(s.clone()))),
                ExprKind::Unary {
                    op: UnOp::Neg,
                    expr,
                } => match expr.kind {
                    ExprKind::Int(v) if v == i64::MIN => {
                        self.errors.push(
                            Diagnostic::error("E0315", "integer overflow", c.value.span)
                                .with_help("use wrapping_neg or saturating_neg"),
                        );
                        overflow_const = true;
                        None
                    }
                    ExprKind::Int(v) => Some((Type::Int, ConstVal::Int(v.wrapping_neg()))),
                    ExprKind::Float(v) => Some((Type::Float, ConstVal::Float(-v))),
                    _ => None,
                },
                _ => None,
            };
            let Some((ty, val)) = value else {
                if !overflow_const {
                    self.errors.push(
                        Diagnostic::error(
                            "E0307",
                            "a constant must be a plain value",
                            c.value.span,
                        )
                        .with_help("use a number, true, false or a string without `${}`"),
                    );
                }
                continue;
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
                match extern_scalar(&p.ty) {
                    Some(t) => params.push((p.name.clone(), t)),
                    None => {
                        self.errors.push(
                            Diagnostic::error(
                                "E0427",
                                format!(
                                    "the extern parameter `{}` must be int, float or bool",
                                    p.name
                                ),
                                p.ty.span,
                            )
                            .with_help("strings, lists, classes and optionals have no C ABI mapping in this slice"),
                        );
                        ok = false;
                    }
                }
            }
            let ret = match &e.ret {
                None => Type::Unit,
                Some(a) => match extern_scalar(a) {
                    Some(t) => t,
                    None => {
                        self.errors.push(
                            Diagnostic::error(
                                "E0427",
                                format!("the extern function `{}` must return int, float, bool or nothing", e.name),
                                a.span,
                            )
                            .with_help("strings, lists, classes and optionals have no C ABI mapping in this slice"),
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
            });
            self.bodies.push(f.clone());
            self.direct_throw.push(false);
            self.calls.push(Vec::new());
        }
    }

    /// A generic declaration is not a function yet: it is checked once per set of
    /// concrete type arguments (ADR 0030).
    fn collect_generic(&mut self, cls: Option<&ClassDecl>, f: &FnDecl) {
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

    pub(crate) fn check_field_defaults(&mut self, program: &Program) {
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
