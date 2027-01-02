use std::collections::HashMap;

use kode_diagnostics::{Diagnostic, Span};
use kode_syntax::ast::*;

use crate::scope::Scopes;
use crate::types::{CFieldKind, Type};

mod const_eval;
mod expr;
mod instantiate;
mod item;
mod stmt;

#[derive(Clone, Debug)]
pub struct FnSig {
    /// Free functions: `name`. Methods: `Class.name`.
    pub name: String,
    /// Methods have an implicit first parameter called `this`.
    pub params: Vec<(String, Type)>,
    pub ret: Type,
    pub class: Option<String>,
    /// Non-empty only for a generic declaration; an instantiation has none.
    pub type_params: Vec<String>,
    /// `const fn`: the body may be evaluated at compile time (ADR 0061).
    pub is_const: bool,
}

#[derive(Clone, Debug)]
pub struct FieldInfo {
    pub name: String,
    pub ty: Type,
    pub default: Option<Expr>,
    pub is_weak: bool,
}

#[derive(Clone, Debug)]
pub struct ClassInfo {
    pub name: String,
    pub fields: Vec<FieldInfo>,
    /// method name -> index into `Checked::fns`
    pub methods: HashMap<String, usize>,
    /// Interfaces this class declares with `implements`.
    pub implements: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct IfaceMethod {
    pub name: String,
    pub params: Vec<(String, Type)>,
    pub ret: Type,
}

#[derive(Clone, Debug)]
pub struct InterfaceInfo {
    pub name: String,
    pub methods: Vec<IfaceMethod>,
}

/// One `import "path" as alias` in the program. The loader lists every name
/// the file defines, and the public subset that the alias may reach.
#[derive(Clone, Debug)]
pub struct ModuleInfo {
    pub alias: String,
    pub path: String,
    pub exports: Vec<String>,
    pub all: Vec<String>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct EnumInfo {
    pub name: String,
    pub variants: Vec<String>,
    /// The fields of each variant, parallel to `variants` (ADR 0039).
    pub fields: Vec<Vec<(String, Type)>>,
}

impl EnumInfo {
    /// Any variant with a field makes every value of this enum a heap object
    /// (ADR 0039 §2); a tag-only enum stays an `int`.
    pub fn has_payloads(&self) -> bool {
        self.fields.iter().any(|f| !f.is_empty())
    }

    /// The tag of a variant: its index in declaration order.
    pub fn variant_index(&self, name: &str) -> Option<usize> {
        self.variants.iter().position(|v| v == name)
    }
}

/// One `extern fn` declaration: a C symbol with scalar parameters and return.
#[derive(Clone, Debug)]
pub struct ExternFnInfo {
    pub name: String,
    pub params: Vec<(String, Type)>,
    pub ret: Type,
}

/// One `extern struct` declaration: a C struct passed by value.
#[derive(Clone, Debug)]
pub struct CStructInfo {
    pub name: String,
    pub fields: Vec<(String, CFieldKind)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConstVal {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
}

/// What a closure literal needs to be compiled: its parameters, its result and
/// a copy of every variable that was visible where it was written.
#[derive(Clone, Debug)]
pub struct ClosureInfo {
    pub params: Vec<(String, Type)>,
    pub ret: Type,
    pub captures: Vec<(String, Type)>,
}

/// Result of a successful check. Later stages read everything from here.
#[derive(Debug)]
pub struct Checked {
    /// Type of every expression, indexed by `ExprId`.
    pub expr_types: Vec<Type>,
    /// Every function in `Program::fn_decls()` order (free functions and methods).
    pub fns: Vec<FnSig>,
    pub fn_index: HashMap<String, usize>,
    /// Class 0 is the built-in `Error` class.
    pub classes: Vec<ClassInfo>,
    pub class_index: HashMap<String, usize>,
    pub cstructs: Vec<CStructInfo>,
    pub cstruct_index: HashMap<String, usize>,
    pub enums: Vec<EnumInfo>,
    pub enum_index: HashMap<String, usize>,
    pub interfaces: Vec<InterfaceInfo>,
    pub interface_index: HashMap<String, usize>,
    pub modules: Vec<ModuleInfo>,
    pub module_index: HashMap<String, usize>,
    pub consts: HashMap<String, (Type, ConstVal)>,
    /// `extern fn` declarations by C symbol name.
    pub extern_fns: HashMap<String, ExternFnInfo>,
    /// For each call: which argument fills each parameter (`None` = use the default).
    pub call_args: HashMap<ExprId, Vec<Option<usize>>>,
    /// Can this function raise an error (directly or through a call)?
    pub throws: Vec<bool>,
    /// Calls that go through a function value (`f(1)` where `f` is a variable).
    pub fn_value_calls: std::collections::HashSet<ExprId>,
    /// The signature behind a call through a function value, so lowering knows
    /// which arguments travel as a boxed pair (ADR 0041 §5).
    pub fn_value_sigs: std::collections::HashMap<ExprId, (Vec<(String, Type)>, Type)>,
    /// Closure literals, by expression id.
    pub closures: HashMap<ExprId, ClosureInfo>,
    /// The body of every function in `fns`, in the same order: declared
    /// functions and methods first, then each monomorphized instantiation.
    pub bodies: Vec<FnDecl>,
    /// For a generic call: the instantiated function it resolved to.
    pub generic_calls: HashMap<ExprId, usize>,
    /// For a constructor call on a generic class: the instance it built.
    pub class_ctor_calls: HashMap<ExprId, usize>,
    /// For `s.radius` on a narrowed enum: (enum, variant, field).
    pub enum_field_reads: HashMap<ExprId, (usize, usize, usize)>,
    /// For `Shape.Circle(..)`: (enum, variant).
    pub enum_ctor_calls: HashMap<ExprId, (usize, usize)>,
    pub warnings: Vec<Diagnostic>,
    pub weak_fields: HashMap<(usize, String), bool>,
}

pub(crate) struct Checker {
    pub errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
    pub expr_types: Vec<Type>,
    pub fns: Vec<FnSig>,
    pub fn_index: HashMap<String, usize>,
    pub classes: Vec<ClassInfo>,
    pub class_index: HashMap<String, usize>,
    pub cstructs: Vec<CStructInfo>,
    pub cstruct_index: HashMap<String, usize>,
    pub enums: Vec<EnumInfo>,
    pub enum_index: HashMap<String, usize>,
    pub interfaces: Vec<InterfaceInfo>,
    pub interface_index: HashMap<String, usize>,
    pub modules: Vec<ModuleInfo>,
    pub module_index: HashMap<String, usize>,
    pub consts: HashMap<String, (Type, ConstVal)>,
    pub extern_fns: HashMap<String, ExternFnInfo>,
    pub call_args: HashMap<ExprId, Vec<Option<usize>>>,
    pub fn_value_calls: std::collections::HashSet<ExprId>,
    /// The signature behind a call through a function value, so lowering knows
    /// which arguments travel as a boxed pair (ADR 0041 §5).
    pub fn_value_sigs: std::collections::HashMap<ExprId, (Vec<(String, Type)>, Type)>,
    pub closures: HashMap<ExprId, ClosureInfo>,
    /// Inside a closure literal: fields of `this` cannot be reached (E0242).
    pub in_closure: bool,
    /// Generic declarations, by name. They are never lowered themselves.
    pub generic_index: HashMap<String, usize>,
    /// `(class, method)` for a method that declares its own type parameters
    /// (ADR 0040 slice 1c).
    pub class_generic_index: HashMap<(String, String), usize>,
    /// The class each generic declaration belongs to, parallel to
    /// `generic_decls`; `None` for a free function.
    pub generic_decl_class: Vec<Option<String>>,
    pub generic_decls: Vec<FnDecl>,
    /// (generic index, concrete type names) -> instantiated function index.
    pub instances: Vec<((usize, Vec<String>), usize)>,
    /// Fresh expression ids for instantiated bodies.
    pub next_expr_id: u32,
    /// How many entries of `bodies` have been checked so far.
    pub checked_bodies: usize,
    pub generic_calls: HashMap<ExprId, usize>,
    /// Constructor calls that resolved to a generic class instance, and which
    /// class instance each one is (ADR 0040).
    pub class_ctor_calls: HashMap<ExprId, usize>,
    /// `Shape.Circle(..)` calls, by expression: (enum, variant).
    pub enum_ctor_calls: HashMap<ExprId, (usize, usize)>,
    /// `s.radius` reads that a narrowing made safe.
    pub enum_field_reads: HashMap<ExprId, (usize, usize, usize)>,
    /// Generic class declarations, by name. They are never instantiated
    /// themselves and never lowered; the source name is not a class in
    /// `class_index`, which is what makes a bare `Box` an E0423.
    pub generic_class_index: HashMap<String, usize>,
    pub generic_classes: Vec<ClassDecl>,
    /// Bodies of `fns`, in the same order.
    pub bodies: Vec<FnDecl>,
    pub direct_throw: Vec<bool>,
    pub calls: Vec<Vec<usize>>,
    /// Parallel to `bodies`: true for a body that this selective check leaves
    /// to the cache because its file and dependencies did not change.
    pub skip_bodies: Vec<bool>,
    /// Throw status of functions from the previous check, used to seed skipped
    /// bodies so callers still see the right `try` requirement.
    pub cached_throws: HashMap<String, bool>,
    pub scopes: Scopes,
    /// Locals proven not to be `none` in this block: (scope depth, name, type).
    narrowed: Vec<(usize, String, Type)>,
    /// Locals narrowed to one variant: (depth, name, enum, variant).
    narrowed_variants: Vec<(usize, String, String, usize)>,
    pub ret_type: Type,
    pub in_fn: bool,
    pub loop_depth: usize,
    pub cur_class: Option<usize>,
    pub cur_fn: Option<usize>,
    /// Fields marked `weak` on a class, keyed by (class index, field name).
    /// Populated during class checking; consumed by MIR lowering later.
    pub weak_fields: HashMap<(usize, String), bool>,
}

impl Checker {
    /// Interface values are class references, so a class can go anywhere its
    /// interfaces are expected. Everything else uses the plain type rules.
    pub(crate) fn assignable(&self, from: &Type, to: &Type) -> bool {
        if from == to || crate::types::assignable(from, to) {
            return true;
        }
        match (from, to) {
            (Type::Class(c), Type::Interface(i)) => self
                .class_index
                .get(c)
                .map(|&ci| self.classes[ci].implements.iter().any(|x| x == i))
                .unwrap_or(false),
            (_, Type::Opt(inner)) => self.assignable(from, inner),
            _ => false,
        }
    }

    /// Record the type of an expression, growing the table for cloned bodies.
    pub(crate) fn set_expr_type(&mut self, id: ExprId, ty: Type) {
        let i = id as usize;
        if self.expr_types.len() <= i {
            self.expr_types.resize(i + 1, Type::Unit);
        }
        self.expr_types[i] = ty;
    }

    fn new(program: &Program) -> Self {
        let n = program.expr_count as usize;
        let mut expr_types = vec![Type::Unit; n + 1];
        expr_types[n] = Type::Int;
        let error_class = ClassInfo {
            name: "Error".into(),
            fields: vec![
                FieldInfo {
                    name: "message".into(),
                    ty: Type::Str,
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "code".into(),
                    ty: Type::Int,
                    default: Some(Expr {
                        id: n as ExprId,
                        span: Span::default(),
                        kind: ExprKind::Int(0),
                    }),
                    is_weak: false,
                },
            ],
            methods: HashMap::new(),
            implements: Vec::new(),
        };
        // Built-in `Json` (a dynamic JSON value) and `HttpResponse`.
        // Field order and types are mirrored by `kode-rt/src/json.rs` and
        // `kode-rt/src/http_client.rs`; change both together.
        let json = Type::Class("Json".into());
        let json_class = ClassInfo {
            name: "Json".into(),
            fields: vec![
                FieldInfo {
                    name: "kind".into(),
                    ty: Type::Enum("JsonKind".into()),
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "int_value".into(),
                    ty: Type::Int,
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "float_value".into(),
                    ty: Type::Float,
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "string_value".into(),
                    ty: Type::Opt(Box::new(Type::Str)),
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "list_value".into(),
                    ty: Type::Opt(Box::new(Type::List(Box::new(json.clone())))),
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "map_value".into(),
                    ty: Type::Opt(Box::new(Type::Map(Box::new(json)))),
                    default: None,
                    is_weak: false,
                },
            ],
            methods: HashMap::new(),
            implements: Vec::new(),
        };
        let response_class = ClassInfo {
            name: "HttpResponse".into(),
            fields: vec![
                FieldInfo {
                    name: "status".into(),
                    ty: Type::Int,
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "body".into(),
                    ty: Type::Str,
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "headers".into(),
                    ty: Type::Map(Box::new(Type::Str)),
                    default: None,
                    is_weak: false,
                },
            ],
            methods: HashMap::new(),
            implements: Vec::new(),
        };
        // `Request`, `Response` and `Router` are the simple web API layer.
        // Field order is mirrored by `kode-rt/src/router.rs`; change both together.
        // The result of `exec`. Order and types mirror `kode-rt/src/process.rs`.
        let process_result = ClassInfo {
            name: "ProcessResult".into(),
            fields: vec![
                FieldInfo {
                    name: "code".into(),
                    ty: Type::Int,
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "stdout".into(),
                    ty: Type::Str,
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "stderr".into(),
                    ty: Type::Str,
                    default: None,
                    is_weak: false,
                },
            ],
            methods: HashMap::new(),
            implements: Vec::new(),
        };
        let request_class = ClassInfo {
            name: "Request".into(),
            fields: vec![
                FieldInfo {
                    name: "method".into(),
                    ty: Type::Str,
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "path".into(),
                    ty: Type::Str,
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "params".into(),
                    ty: Type::Map(Box::new(Type::Str)),
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "query".into(),
                    ty: Type::Map(Box::new(Type::Str)),
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "headers".into(),
                    ty: Type::Map(Box::new(Type::Str)),
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "body".into(),
                    ty: Type::Str,
                    default: None,
                    is_weak: false,
                },
            ],
            methods: HashMap::new(),
            implements: Vec::new(),
        };
        let reply_class = ClassInfo {
            name: "Response".into(),
            fields: vec![
                FieldInfo {
                    name: "status".into(),
                    ty: Type::Int,
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "body".into(),
                    ty: Type::Str,
                    default: None,
                    is_weak: false,
                },
                FieldInfo {
                    name: "content_type".into(),
                    ty: Type::Str,
                    default: None,
                    is_weak: false,
                },
            ],
            methods: HashMap::new(),
            implements: Vec::new(),
        };
        let router_class = ClassInfo {
            name: "Router".into(),
            fields: vec![FieldInfo {
                name: "id".into(),
                ty: Type::Int,
                default: None,
                is_weak: false,
            }],
            methods: HashMap::new(),
            implements: Vec::new(),
        };
        let mut class_index = HashMap::new();
        class_index.insert("Error".to_string(), 0);
        class_index.insert("Json".to_string(), 1);
        class_index.insert("HttpResponse".to_string(), 2);
        class_index.insert("Request".to_string(), 3);
        class_index.insert("Response".to_string(), 4);
        class_index.insert("Router".to_string(), 5);
        class_index.insert("ProcessResult".to_string(), 6);
        let json_kind = EnumInfo {
            name: "JsonKind".into(),
            variants: ["Null", "Bool", "Int", "Float", "Str", "List", "Map"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            fields: vec![Vec::new(); 7],
        };
        let mut enum_index = HashMap::new();
        enum_index.insert("JsonKind".to_string(), 0);
        Checker {
            errors: Vec::new(),
            warnings: Vec::new(),
            expr_types,
            fns: Vec::new(),
            fn_index: HashMap::new(),
            classes: vec![
                error_class,
                json_class,
                response_class,
                request_class,
                reply_class,
                router_class,
                process_result,
            ],
            class_index,
            cstructs: Vec::new(),
            cstruct_index: HashMap::new(),
            enums: vec![json_kind],
            enum_index,
            interfaces: Vec::new(),
            interface_index: HashMap::new(),
            modules: Vec::new(),
            module_index: HashMap::new(),
            consts: HashMap::new(),
            extern_fns: HashMap::new(),
            call_args: HashMap::new(),
            fn_value_calls: Default::default(),
            fn_value_sigs: Default::default(),
            closures: HashMap::new(),
            in_closure: false,
            generic_index: HashMap::new(),
            class_generic_index: HashMap::new(),
            generic_decl_class: Vec::new(),
            generic_decls: Vec::new(),
            class_ctor_calls: HashMap::new(),
            enum_ctor_calls: HashMap::new(),
            enum_field_reads: HashMap::new(),
            generic_class_index: HashMap::new(),
            generic_classes: Vec::new(),
            instances: Vec::new(),
            next_expr_id: program.expr_count + 1,
            bodies: Vec::new(),
            checked_bodies: 0,
            generic_calls: HashMap::new(),
            direct_throw: Vec::new(),
            calls: Vec::new(),
            skip_bodies: Vec::new(),
            cached_throws: HashMap::new(),
            scopes: Scopes::new(),
            narrowed: Vec::new(),
            narrowed_variants: Vec::new(),
            ret_type: Type::Unit,
            in_fn: false,
            loop_depth: 0,
            cur_class: None,
            cur_fn: None,
            weak_fields: HashMap::new(),
        }
    }

    pub(crate) fn pop_scope(&mut self) {
        let mut warnings = std::mem::take(&mut self.warnings);
        self.scopes.pop(&mut warnings);
        self.warnings = warnings;
        let depth = self.scopes.depth();
        self.narrowed.retain(|(d, _, _)| *d <= depth);
        self.narrowed_variants.retain(|(d, _, _, _)| *d <= depth);
    }

    /// Remember that `name` is a `ty` (not `none`) until this block ends or the
    /// variable is assigned.
    pub(crate) fn narrow(&mut self, name: &str, ty: Type) {
        let depth = self.scopes.depth();
        self.narrowed
            .retain(|(d, n, _)| !(*d == depth && n == name));
        self.narrowed.push((depth, name.to_string(), ty));
    }

    /// Remember that `name` holds `variant` of `enum_name` until this block ends
    /// or the variable is assigned.
    pub(crate) fn narrow_variant(&mut self, name: &str, enum_name: &str, vi: usize) {
        let depth = self.scopes.depth();
        self.narrowed_variants
            .retain(|(d, n, _, _)| !(*d == depth && n == name));
        self.narrowed_variants
            .push((depth, name.to_string(), enum_name.to_string(), vi));
    }

    /// The variant a local was narrowed to, if any.
    pub(crate) fn narrowed_variant(&self, name: &str) -> Option<(String, usize)> {
        self.narrowed_variants
            .iter()
            .rev()
            .find(|(_, n, _, _)| n == name)
            .map(|(_, _, e, vi)| (e.clone(), *vi))
    }

    /// The narrowed type of a local, if a check proved it is not `none`.
    pub(crate) fn narrowed_type(&self, name: &str) -> Option<Type> {
        self.narrowed
            .iter()
            .rev()
            .find(|(_, n, _)| n == name)
            .map(|(_, _, t)| t.clone())
    }

    /// Check every body not checked yet, including ones instantiated by a body
    /// checked in this pass.
    fn check_bodies(&mut self) {
        while self.checked_bodies < self.bodies.len() {
            let index = self.checked_bodies;
            if self.skip_bodies.get(index).copied().unwrap_or(false) {
                let name = self.fns[index].name.clone();
                if let Some(&thrown) = self.cached_throws.get(&name) {
                    self.direct_throw[index] = thrown;
                    self.checked_bodies += 1;
                    continue;
                }
                // No cached answer: checking is safer than guessing.
                self.skip_bodies[index] = false;
            }
            let body = self.bodies[index].clone();
            let class = self.fns[index].class.clone();
            self.check_fn(&body, index, class.as_deref());
            if body.is_const {
                let diags = const_eval::check_const_body(&body, &self.fns, &self.fn_index);
                for d in diags {
                    // The evaluator also stops at the same construct when a
                    // constant calls this function; report it once.
                    if !self
                        .errors
                        .iter()
                        .any(|e| e.code == d.code && e.span == d.span)
                    {
                        self.errors.push(d);
                    }
                }
            }
            self.checked_bodies += 1;
        }
    }

    pub(crate) fn reset_context(&mut self) {
        self.scopes = Scopes::new();
        self.scopes.push();
        self.narrowed.clear();
        self.ret_type = Type::Unit;
        self.in_fn = false;
        self.loop_depth = 0;
        self.cur_class = None;
        self.cur_fn = None;
    }
}

/// The result of a check that may have skipped cached bodies.
#[derive(Debug)]
pub struct CheckOutcome {
    pub errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
    /// Function name (including `Class.method`) -> does it throw?
    pub throws: HashMap<String, bool>,
    /// True when the whole program was checked rather than a selected subset.
    pub full: bool,
}

fn finalize_check(c: Checker) -> CheckOutcome {
    let mut throws = c.direct_throw.clone();
    loop {
        let mut changed = false;
        for i in 0..throws.len() {
            if !throws[i] && c.calls[i].iter().any(|&j| throws[j]) {
                throws[i] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let throw_map = c
        .fns
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.clone(), throws.get(i).copied().unwrap_or(false)))
        .collect();
    CheckOutcome {
        errors: c.errors,
        warnings: c.warnings,
        throws: throw_map,
        full: false,
    }
}

pub fn check(program: &Program, modules: &[ModuleInfo]) -> Result<Checked, Vec<Diagnostic>> {
    let mut c = Checker::new(program);
    c.modules = modules.to_vec();
    c.collect(program);

    // Function and method bodies. A generic call appends an instantiation to
    // `bodies` while a body is being checked, so each pass keeps going until no
    // new instantiation appears.
    c.check_bodies();
    c.check_field_defaults(program, &|_| true);
    c.check_bodies();

    // Test bodies.
    for item in &program.items {
        if let Item::Test(t) = item {
            c.reset_context();
            c.in_fn = true;
            for s in &t.body {
                c.stmt(s);
            }
            c.pop_scope();
        }
    }
    c.check_bodies();

    // The top-level script.
    c.reset_context();
    for item in &program.items {
        if let Item::Stmt(s) = item {
            c.stmt(s);
        }
    }
    c.pop_scope();
    // Top-level calls may instantiate a generic function too.
    c.check_bodies();

    if !c.errors.is_empty() {
        return Err(c.errors);
    }

    // A function throws if it throws directly or calls one that does.
    let mut throws = c.direct_throw.clone();
    loop {
        let mut changed = false;
        for i in 0..throws.len() {
            if !throws[i] && c.calls[i].iter().any(|&j| throws[j]) {
                throws[i] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    Ok(Checked {
        expr_types: c.expr_types,
        fns: c.fns,
        fn_index: c.fn_index,
        classes: c.classes,
        class_index: c.class_index,
        cstructs: c.cstructs,
        cstruct_index: c.cstruct_index,
        enums: c.enums,
        enum_index: c.enum_index,
        interfaces: c.interfaces,
        interface_index: c.interface_index,
        modules: c.modules,
        module_index: c.module_index,
        consts: c.consts,
        extern_fns: c.extern_fns,
        call_args: c.call_args,
        fn_value_calls: c.fn_value_calls,
        fn_value_sigs: c.fn_value_sigs,
        closures: c.closures,
        bodies: c.bodies,
        generic_calls: c.generic_calls,
        class_ctor_calls: c.class_ctor_calls,
        enum_field_reads: c.enum_field_reads,
        enum_ctor_calls: c.enum_ctor_calls,
        throws,
        warnings: c.warnings,
        weak_fields: c.weak_fields,
    })
}

/// Check the whole program (or, when `should_check` is selective, only the
/// bodies belonging to the selected files). `check_top_level` selects the
/// script statements; tests and field defaults follow `should_check`.
///
/// A skipped body gets its throw status from `cached_throws`; if a declaration
/// error exists or a skipped body has no cached status, the whole program is
/// checked instead so the result is never a partial lie.
pub fn check_selective(
    program: &Program,
    modules: &[ModuleInfo],
    should_check: &dyn Fn(Span) -> bool,
    check_top_level: bool,
    cached_throws: &HashMap<String, bool>,
    full: bool,
) -> CheckOutcome {
    let mut c = Checker::new(program);
    c.modules = modules.to_vec();
    c.cached_throws = cached_throws.clone();
    c.collect(program);

    let mut run_full = full || !c.errors.is_empty();
    if !run_full {
        c.skip_bodies = c.bodies.iter().map(|b| !should_check(b.span)).collect();
        for (i, skip) in c.skip_bodies.iter().enumerate() {
            if *skip && !cached_throws.contains_key(&c.fns[i].name) {
                run_full = true;
                break;
            }
        }
    }
    if run_full {
        c.skip_bodies = vec![false; c.bodies.len()];
    }

    c.check_bodies();
    c.check_field_defaults(program, if run_full { &|_| true } else { should_check });
    c.check_bodies();

    for item in &program.items {
        if let Item::Test(t) = item {
            if run_full || should_check(t.name_span) {
                c.reset_context();
                c.in_fn = true;
                for s in &t.body {
                    c.stmt(s);
                }
                c.pop_scope();
            }
        }
    }
    c.check_bodies();

    if run_full || check_top_level {
        c.reset_context();
        for item in &program.items {
            if let Item::Stmt(s) = item {
                c.stmt(s);
            }
        }
        c.pop_scope();
        c.check_bodies();
    }

    let mut out = finalize_check(c);
    out.full = run_full;
    out
}

/// Check everything and return the outcome, including warnings even when there
/// are errors (the CLI check cache needs both).
pub fn check_outcome(program: &Program, modules: &[ModuleInfo]) -> CheckOutcome {
    check_selective(program, modules, &|_| true, true, &HashMap::new(), true)
}
