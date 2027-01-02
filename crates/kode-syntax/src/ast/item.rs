use kode_diagnostics::Span;

use super::expr::Expr;
use super::stmt::{Block, Stmt, TypeAnn};

#[derive(Debug, Clone)]
pub struct Program {
    pub items: Vec<Item>,
    pub expr_count: u32,
}

#[derive(Debug, Clone)]
pub enum Item {
    Fn(FnDecl),
    /// `extern fn puts(s: int) -> int`: a C function, called through the C ABI.
    ExternFn(ExternFnDecl),
    /// `extern struct Color { r: u8 }`: a C struct passed by value.
    ExternStruct(ExternStructDecl),
    Const(ConstDecl),
    Class(ClassDecl),
    Interface(InterfaceDecl),
    Enum(EnumDecl),
    Import(ImportDecl),
    Test(TestDecl),
    /// Top-level statements run in order, like a script.
    Stmt(Stmt),
}

#[derive(Debug, Clone)]
pub struct FnDecl {
    pub name: String,
    pub name_span: Span,
    pub is_pub: bool,
    /// `const fn name(...)`: evaluated at compile time (ADR 0061).
    pub is_const: bool,
    /// `fn first<T>(...)`: the type parameters, in declaration order.
    pub type_params: Vec<(String, Span)>,
    pub params: Vec<Param>,
    pub ret: Option<TypeAnn>,
    pub body: FnBody,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum FnBody {
    Block(Block),
    /// `fn double(x: int) -> int => x * 2`
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub struct ExternFnDecl {
    pub name: String,
    pub name_span: Span,
    pub is_pub: bool,
    pub params: Vec<Param>,
    pub ret: Option<TypeAnn>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ExternStructDecl {
    pub name: String,
    pub name_span: Span,
    pub is_pub: bool,
    pub fields: Vec<FieldDecl>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub name_span: Span,
    pub ty: TypeAnn,
}

#[derive(Debug, Clone)]
pub struct ConstDecl {
    pub name: String,
    pub name_span: Span,
    pub is_pub: bool,
    pub ty: Option<TypeAnn>,
    pub value: Expr,
}

#[derive(Debug, Clone)]
pub struct FieldDecl {
    pub name: String,
    pub name_span: Span,
    pub ty: TypeAnn,
    pub default: Option<Expr>,
    pub is_weak: bool,
}

#[derive(Debug, Clone)]
pub struct ClassDecl {
    pub name: String,
    pub name_span: Span,
    pub is_pub: bool,
    /// `class Box<T>`: the type parameters, in declaration order (ADR 0040).
    pub type_params: Vec<(String, Span)>,
    pub implements: Vec<(String, Span)>,
    pub fields: Vec<FieldDecl>,
    pub methods: Vec<FnDecl>,
}

#[derive(Debug, Clone)]
pub struct InterfaceDecl {
    pub name: String,
    pub name_span: Span,
    pub is_pub: bool,
    pub methods: Vec<IfaceMethod>,
}

/// A method signature inside an interface: no body, no defaults.
#[derive(Debug, Clone)]
pub struct IfaceMethod {
    pub name: String,
    pub name_span: Span,
    pub params: Vec<Param>,
    pub ret: Option<TypeAnn>,
    pub span: Span,
}

/// One variant of an enum: its name, and the fields it carries when the enum
/// has payloads (ADR 0039). A bare variant like `Empty` has no fields.
#[derive(Debug, Clone)]
pub struct EnumVariant {
    pub name: String,
    pub name_span: Span,
    /// `Circle(radius: float)` — empty for `Empty`.
    pub fields: Vec<Param>,
}

#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub name: String,
    pub name_span: Span,
    pub is_pub: bool,
    pub variants: Vec<EnumVariant>,
}

#[derive(Debug, Clone)]
pub struct ImportDecl {
    pub path: String,
    pub path_span: Span,
    /// `from "x" import a, b` lists names; `import "x"` has none.
    pub names: Vec<(String, Span)>,
    /// `import "x" as name` gives the module a qualified name.
    pub alias: Option<(String, Span)>,
}

#[derive(Debug, Clone)]
pub struct TestDecl {
    pub name: String,
    pub name_span: Span,
    pub body: Block,
}

impl Program {
    /// Every function in one fixed order: free functions and class methods,
    /// in source order. The type checker and the MIR lowering both rely on it.
    pub fn fn_decls(&self) -> Vec<(Option<&ClassDecl>, &FnDecl)> {
        let mut out = Vec::new();
        for item in &self.items {
            match item {
                Item::Fn(f) => out.push((None, f)),
                Item::Class(c) => {
                    for m in &c.methods {
                        out.push((Some(c), m));
                    }
                }
                _ => {}
            }
        }
        out
    }
}
