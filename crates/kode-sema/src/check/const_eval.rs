//! Compile-time evaluation of `const fn` and constant initialisers (ADR 0061).
//!
//! The evaluator works on the typed AST and produces a [`ConstVal`]. It is
//! deliberately small: scalars, checked integer arithmetic, strings, `if`,
//! `while`, `return` and calls to other `const fn`s. Everything else is a
//! diagnostic, never a silent wrong answer. A step limit and a depth limit make
//! every evaluation terminate.

use std::collections::{HashMap, HashSet};

use kode_diagnostics::{Diagnostic, Span};
use kode_syntax::ast::*;

use super::{ConstVal, FnSig};
use crate::types::Type;

/// Total expression steps one constant may use. Large enough for small lookup
/// tables, small enough that a runaway loop fails in milliseconds.
const MAX_STEPS: u32 = 100_000;
/// Maximum nested `const fn` calls.
const MAX_DEPTH: u32 = 64;

/// A checked `const fn` signature, ready for a call site.
pub(crate) struct ConstFnInfo<'a> {
    pub decl: &'a FnDecl,
    pub params: Vec<(String, Type)>,
    pub ret: Type,
}

/// The scalar types a constant can have.
pub(crate) fn scalar_type(ann: &TypeAnn) -> Option<Type> {
    match &ann.kind {
        TypeAnnKind::Name(n) => match n.as_str() {
            "int" => Some(Type::Int),
            "float" => Some(Type::Float),
            "bool" => Some(Type::Bool),
            "string" => Some(Type::Str),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn value_type(v: &ConstVal) -> Type {
    match v {
        ConstVal::Int(_) => Type::Int,
        ConstVal::Float(_) => Type::Float,
        ConstVal::Bool(_) => Type::Bool,
        ConstVal::Str(_) => Type::Str,
    }
}

/// Check a `const fn` declaration's signature. Returns its parameter types and
/// return type when every annotation is a scalar, or one diagnostic otherwise.
pub(crate) fn check_const_signature(f: &FnDecl) -> Result<(Vec<(String, Type)>, Type), Diagnostic> {
    let mut params = Vec::new();
    for p in &f.params {
        let Some(ty) = scalar_type(&p.ty) else {
            return Err(Diagnostic::error(
                "E0424",
                format!(
                    "the parameter `{}` of a const function must be int, float, bool or string",
                    p.name
                ),
                p.ty.span,
            )
            .with_help(
                "use a scalar type; classes, lists and maps are not available at compile time",
            ));
        };
        params.push((p.name.clone(), ty));
    }
    let ret = match &f.ret {
        Some(ann) => match scalar_type(ann) {
            Some(ty) => ty,
            None => {
                return Err(Diagnostic::error(
                    "E0424",
                    "a const function must return int, float, bool or string",
                    ann.span,
                )
                .with_help("give it a scalar return type"));
            }
        },
        None => {
            return Err(Diagnostic::error(
                "E0424",
                format!("the const function `{}` must return a value", f.name),
                f.name_span,
            )
            .with_help("add `-> int`, `-> float`, `-> bool` or `-> string`"));
        }
    };
    Ok((params, ret))
}

pub(crate) struct ConstEval<'a> {
    fns: &'a HashMap<String, ConstFnInfo<'a>>,
    consts: &'a HashMap<String, (Type, ConstVal)>,
    steps: u32,
    depth: u32,
    top: bool,
}

enum Flow {
    Normal,
    Return(ConstVal),
    Break,
    Continue,
}

impl<'a> ConstEval<'a> {
    pub(crate) fn new(
        fns: &'a HashMap<String, ConstFnInfo<'a>>,
        consts: &'a HashMap<String, (Type, ConstVal)>,
    ) -> Self {
        ConstEval {
            fns,
            consts,
            steps: 0,
            depth: 0,
            top: true,
        }
    }

    /// Evaluate the initialiser of a `const` declaration.
    pub(crate) fn eval_const(&mut self, e: &Expr) -> Result<(Type, ConstVal), Diagnostic> {
        self.top = true;
        let v = self.expr(e, &HashMap::new())?;
        Ok((value_type(&v), v))
    }

    fn tick(&mut self, span: Span) -> Result<(), Diagnostic> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Err(Diagnostic::error(
                "E0425",
                "constant evaluation ran past its step limit",
                span,
            )
            .with_help("shorten the loop or split the work into smaller constants"));
        }
        Ok(())
    }

    fn not_const(&self, span: Span, what: &str) -> Diagnostic {
        if self.top {
            Diagnostic::error("E0307", "a constant must be a plain value or a const fn call", span)
                .with_help(format!(
                    "{what} is not available at compile time; use a number, true, false, a string, or a const fn"
                ))
        } else {
            Diagnostic::error(
                "E0424",
                format!("{what} is not allowed in a const function"),
                span,
            )
            .with_help(
                "const functions use scalars, if, while, return and calls to other const functions",
            )
        }
    }

    fn expr(&mut self, e: &Expr, env: &HashMap<String, ConstVal>) -> Result<ConstVal, Diagnostic> {
        self.tick(e.span)?;
        match &e.kind {
            ExprKind::Int(v) => Ok(ConstVal::Int(*v)),
            ExprKind::Float(v) => Ok(ConstVal::Float(*v)),
            ExprKind::Bool(v) => Ok(ConstVal::Bool(*v)),
            ExprKind::Str(s) => Ok(ConstVal::Str(s.clone())),
            ExprKind::Ident(name) => {
                if let Some(v) = env.get(name) {
                    return Ok(v.clone());
                }
                if let Some((_, v)) = self.consts.get(name) {
                    return Ok(v.clone());
                }
                Err(Diagnostic::error(
                    "E0201",
                    format!("unknown name `{name}`"),
                    e.span,
                )
                .with_help("only constants, parameters and local variables are available at compile time"))
            }
            ExprKind::Unary { op, expr } => {
                let v = self.expr(expr, env)?;
                match (op, v) {
                    (UnOp::Neg, ConstVal::Int(v)) => {
                        v.checked_neg().map(ConstVal::Int).ok_or_else(|| {
                            Diagnostic::error("E0315", "integer overflow in unary `-`", e.span)
                                .with_help("the smallest int cannot be negated")
                        })
                    }
                    (UnOp::Neg, ConstVal::Float(v)) => Ok(ConstVal::Float(-v)),
                    (UnOp::Not, ConstVal::Bool(v)) => Ok(ConstVal::Bool(!v)),
                    (UnOp::BitNot, ConstVal::Int(v)) => Ok(ConstVal::Int(!v)),
                    _ => Err(Diagnostic::error(
                        "E0203",
                        "this unary operator cannot be used on that constant",
                        e.span,
                    )),
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                if matches!(op, BinOp::And | BinOp::Or) {
                    let l = self.expr(lhs, env)?;
                    let ConstVal::Bool(l) = l else {
                        return Err(Diagnostic::error(
                            "E0203",
                            "`and` and `or` need two bools",
                            e.span,
                        ));
                    };
                    if (*op == BinOp::And && !l) || (*op == BinOp::Or && l) {
                        return Ok(ConstVal::Bool(l));
                    }
                    let ConstVal::Bool(r) = self.expr(rhs, env)? else {
                        return Err(Diagnostic::error(
                            "E0203",
                            "`and` and `or` need two bools",
                            e.span,
                        ));
                    };
                    return Ok(ConstVal::Bool(r));
                }
                let l = self.expr(lhs, env)?;
                let r = self.expr(rhs, env)?;
                self.binary(*op, l, r, e.span)
            }
            ExprKind::Call {
                callee,
                callee_span,
                args,
            } => {
                let Some(info) = self.fns.get(callee) else {
                    return Err(if self.top {
                        Diagnostic::error(
                            "E0307",
                            format!("`{callee}` is not a const function"),
                            *callee_span,
                        )
                        .with_help(
                            "mark it `const fn` if it only uses scalars, if, while and return",
                        )
                    } else {
                        Diagnostic::error(
                            "E0424",
                            format!("`{callee}` is not a const function"),
                            *callee_span,
                        )
                        .with_help("a const function may call only other const functions")
                    });
                };
                let vals = self.call_args(info, args, e.span, env)?;
                self.call(info, vals, e.span)
            }
            _ => Err(self.not_const(e.span, "this expression")),
        }
    }

    fn call_args(
        &mut self,
        info: &ConstFnInfo<'a>,
        args: &[Arg],
        span: Span,
        env: &HashMap<String, ConstVal>,
    ) -> Result<Vec<ConstVal>, Diagnostic> {
        let mut slots: Vec<Option<ConstVal>> = vec![None; info.params.len()];
        let mut positional = 0;
        for a in args {
            let idx = match &a.name {
                Some((name, nspan)) => {
                    let Some(i) = info.params.iter().position(|(p, _)| p == name) else {
                        return Err(Diagnostic::error(
                            "E0217",
                            format!("`{}` has no parameter `{name}`", info.decl.name),
                            *nspan,
                        ));
                    };
                    i
                }
                None => {
                    let i = positional;
                    positional += 1;
                    if i >= info.params.len() {
                        return Err(Diagnostic::error(
                            "E0207",
                            format!(
                                "`{}` takes {} argument{}, found more",
                                info.decl.name,
                                info.params.len(),
                                if info.params.len() == 1 { "" } else { "s" }
                            ),
                            span,
                        ));
                    }
                    i
                }
            };
            if slots[idx].is_some() {
                return Err(Diagnostic::error(
                    "E0207",
                    format!("the argument `{}` is given twice", info.params[idx].0),
                    a.value.span,
                ));
            }
            let v = self.expr(&a.value, env)?;
            let (_, want) = &info.params[idx];
            if value_type(&v) != *want {
                return Err(Diagnostic::error(
                    "E0208",
                    format!(
                        "argument `{}` of `{}` should be {}, found {}",
                        info.params[idx].0,
                        info.decl.name,
                        want.article(),
                        value_type(&v).article()
                    ),
                    a.value.span,
                ));
            }
            slots[idx] = Some(v);
        }
        let mut out = Vec::with_capacity(slots.len());
        for (i, slot) in slots.into_iter().enumerate() {
            match slot {
                Some(v) => out.push(v),
                None => {
                    return Err(Diagnostic::error(
                        "E0207",
                        format!(
                            "`{}` needs an argument for `{}`",
                            info.decl.name, info.params[i].0
                        ),
                        span,
                    ));
                }
            }
        }
        Ok(out)
    }

    fn call(
        &mut self,
        info: &ConstFnInfo<'a>,
        args: Vec<ConstVal>,
        span: Span,
    ) -> Result<ConstVal, Diagnostic> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            self.depth -= 1;
            return Err(Diagnostic::error(
                "E0425",
                format!(
                    "const evaluation of `{}` is nested more than {MAX_DEPTH} calls deep",
                    info.decl.name
                ),
                span,
            )
            .with_help(
                "remove the recursion or add a base case that returns before the next call",
            ));
        }
        let mut env = HashMap::new();
        for ((name, _), v) in info.params.iter().zip(args) {
            env.insert(name.clone(), v);
        }
        let top = self.top;
        self.top = false;
        let result = match &info.decl.body {
            FnBody::Expr(e) => self.expr(e, &env),
            FnBody::Block(stmts) => {
                let (flow, value) = self.block(stmts, &mut env)?;
                match flow {
                    Flow::Return(v) => Ok(v),
                    Flow::Normal => value.ok_or_else(|| {
                        Diagnostic::error(
                            "E0425",
                            format!(
                                "the const function `{}` ended without a value",
                                info.decl.name
                            ),
                            info.decl.name_span,
                        )
                        .with_help("add `return` or end the block with an expression")
                    }),
                    Flow::Break | Flow::Continue => Err(Diagnostic::error(
                        "E0424",
                        "`break` or `continue` is outside a loop",
                        span,
                    )),
                }
            }
        };
        self.top = top;
        self.depth -= 1;
        let v = result?;
        if value_type(&v) != info.ret {
            return Err(Diagnostic::error(
                "E0208",
                format!(
                    "the const function `{}` should return {}, found {}",
                    info.decl.name,
                    info.ret.article(),
                    value_type(&v).article()
                ),
                span,
            ));
        }
        Ok(v)
    }

    fn block(
        &mut self,
        stmts: &[Stmt],
        env: &mut HashMap<String, ConstVal>,
    ) -> Result<(Flow, Option<ConstVal>), Diagnostic> {
        let mut last = None;
        for s in stmts {
            self.tick(stmt_span(s))?;
            match s {
                Stmt::Assign {
                    target: Target::Var(name, _),
                    value,
                    ..
                } => {
                    let v = self.expr(value, env)?;
                    env.insert(name.clone(), v);
                    last = None;
                }
                Stmt::Assign { span, .. } => {
                    return Err(self.not_const(*span, "this assignment target"));
                }
                Stmt::Expr(e) => {
                    last = Some(self.expr(e, env)?);
                }
                Stmt::If { cond, then, else_ } => {
                    let ConstVal::Bool(c) = self.expr(cond, env)? else {
                        return Err(Diagnostic::error(
                            "E0209",
                            "the condition of `if` must be a bool",
                            cond.span,
                        ));
                    };
                    let out = if c {
                        self.block(then, env)?
                    } else if let Some(b) = else_ {
                        self.block(b, env)?
                    } else {
                        (Flow::Normal, None)
                    };
                    match out.0 {
                        Flow::Normal => last = out.1,
                        flow => return Ok((flow, None)),
                    }
                }
                Stmt::While { cond, body } => loop {
                    self.tick(cond.span)?;
                    let ConstVal::Bool(c) = self.expr(cond, env)? else {
                        return Err(Diagnostic::error(
                            "E0209",
                            "the condition of `while` must be a bool",
                            cond.span,
                        ));
                    };
                    if !c {
                        break;
                    }
                    let (flow, _) = self.block(body, env)?;
                    match flow {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        Flow::Return(v) => return Ok((Flow::Return(v), None)),
                    }
                },
                Stmt::Return { value, .. } => {
                    let Some(e) = value else {
                        return Err(Diagnostic::error(
                            "E0424",
                            "a const function must return a value",
                            stmt_span(s),
                        ));
                    };
                    return Ok((Flow::Return(self.expr(e, env)?), None));
                }
                Stmt::Break(_) => return Ok((Flow::Break, None)),
                Stmt::Continue(_) => return Ok((Flow::Continue, None)),
                other => return Err(self.not_const(stmt_span(other), "this statement")),
            }
        }
        Ok((Flow::Normal, last))
    }

    fn binary(
        &self,
        op: BinOp,
        l: ConstVal,
        r: ConstVal,
        span: Span,
    ) -> Result<ConstVal, Diagnostic> {
        let mismatch = || {
            Diagnostic::error(
                "E0203",
                format!(
                    "`{}` cannot be used on {} and {}",
                    op.symbol(),
                    value_type(&l).article(),
                    value_type(&r).article()
                ),
                span,
            )
        };
        match (&l, &r) {
            (ConstVal::Int(a), ConstVal::Int(b)) => Ok(ConstVal::Int(match op {
                BinOp::Add => a.checked_add(*b).ok_or_else(|| int_overflow("+", span))?,
                BinOp::Sub => a.checked_sub(*b).ok_or_else(|| int_overflow("-", span))?,
                BinOp::Mul => a.checked_mul(*b).ok_or_else(|| int_overflow("*", span))?,
                BinOp::Div | BinOp::Rem => {
                    if *b == 0 {
                        return Err(Diagnostic::error(
                            "E0425",
                            "division by zero in constant evaluation",
                            span,
                        )
                        .with_help("check the divisor before dividing"));
                    }
                    if *a == i64::MIN && *b == -1 {
                        return Err(int_overflow(if op == BinOp::Div { "/" } else { "%" }, span));
                    }
                    if op == BinOp::Div {
                        a / b
                    } else {
                        a % b
                    }
                }
                BinOp::BitAnd => a & b,
                BinOp::BitOr => a | b,
                BinOp::BitXor => a ^ b,
                BinOp::Shl => {
                    if *b < 0 || *b >= 64 {
                        0
                    } else {
                        a.wrapping_shl(*b as u32)
                    }
                }
                BinOp::Shr => {
                    if *b < 0 || *b >= 64 {
                        0
                    } else {
                        a >> (*b as u32)
                    }
                }
                BinOp::Eq => return Ok(ConstVal::Bool(a == b)),
                BinOp::Ne => return Ok(ConstVal::Bool(a != b)),
                BinOp::Lt => return Ok(ConstVal::Bool(a < b)),
                BinOp::Le => return Ok(ConstVal::Bool(a <= b)),
                BinOp::Gt => return Ok(ConstVal::Bool(a > b)),
                BinOp::Ge => return Ok(ConstVal::Bool(a >= b)),
                _ => return Err(mismatch()),
            })),
            (ConstVal::Float(a), ConstVal::Float(b)) => match op {
                BinOp::Add => Ok(ConstVal::Float(a + b)),
                BinOp::Sub => Ok(ConstVal::Float(a - b)),
                BinOp::Mul => Ok(ConstVal::Float(a * b)),
                BinOp::Div => Ok(ConstVal::Float(a / b)),
                BinOp::Eq => Ok(ConstVal::Bool(a == b)),
                BinOp::Ne => Ok(ConstVal::Bool(a != b)),
                BinOp::Lt => Ok(ConstVal::Bool(a < b)),
                BinOp::Le => Ok(ConstVal::Bool(a <= b)),
                BinOp::Gt => Ok(ConstVal::Bool(a > b)),
                BinOp::Ge => Ok(ConstVal::Bool(a >= b)),
                _ => Err(mismatch()),
            },
            (ConstVal::Bool(a), ConstVal::Bool(b)) => match op {
                BinOp::Eq => Ok(ConstVal::Bool(a == b)),
                BinOp::Ne => Ok(ConstVal::Bool(a != b)),
                BinOp::And => Ok(ConstVal::Bool(*a && *b)),
                BinOp::Or => Ok(ConstVal::Bool(*a || *b)),
                _ => Err(mismatch()),
            },
            (ConstVal::Str(a), ConstVal::Str(b)) => match op {
                BinOp::Add => Ok(ConstVal::Str(format!("{a}{b}"))),
                BinOp::Eq => Ok(ConstVal::Bool(a == b)),
                BinOp::Ne => Ok(ConstVal::Bool(a != b)),
                _ => Err(mismatch()),
            },
            _ => Err(mismatch()),
        }
    }
}

fn int_overflow(op: &str, span: Span) -> Diagnostic {
    Diagnostic::error(
        "E0315",
        format!("integer overflow in `{op}` during constant evaluation"),
        span,
    )
    .with_help("constant evaluation uses checked int arithmetic")
}

fn stmt_span(s: &Stmt) -> Span {
    match s {
        Stmt::Assign { span, .. } => *span,
        Stmt::Expr(e) => e.span,
        Stmt::If { cond, .. } => cond.span,
        Stmt::While { cond, .. } => cond.span,
        Stmt::For { var_span, .. } => *var_span,
        Stmt::ForIn { vars, .. } => vars.first().map(|(_, s)| *s).unwrap_or_default(),
        Stmt::Match { span, .. } => *span,
        Stmt::Throw { span, .. } => *span,
        Stmt::Try { body, .. } => body.first().map(stmt_span).unwrap_or_default(),
        Stmt::Break(s) | Stmt::Continue(s) => *s,
        Stmt::Return { span, .. } => *span,
    }
}

/// Walk a `const fn` body and report every construct the evaluator cannot run.
/// This runs on every declaration, not only the ones called from a constant, so
/// an unusable `const fn` is an error at its definition.
pub(crate) fn check_const_body(
    f: &FnDecl,
    fns: &[FnSig],
    fn_index: &HashMap<String, usize>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut const_names = HashSet::new();
    for (name, &idx) in fn_index {
        if fns[idx].is_const {
            const_names.insert(name.clone());
        }
    }
    let mut w = Walk {
        const_names,
        out: &mut out,
    };
    match &f.body {
        FnBody::Expr(e) => w.expr(e),
        FnBody::Block(stmts) => w.stmts(stmts),
    }
    out
}

struct Walk<'a> {
    const_names: HashSet<String>,
    out: &'a mut Vec<Diagnostic>,
}

impl Walk<'_> {
    fn bad(&mut self, span: Span, what: &str) {
        self.out.push(
            Diagnostic::error(
                "E0424",
                format!("{what} is not allowed in a const function"),
                span,
            )
            .with_help(
                "const functions use scalars, if, while, return and calls to other const functions",
            ),
        );
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Assign {
                target: Target::Var(_, _),
                value,
                ..
            } => self.expr(value),
            Stmt::Assign { span, .. } => self.bad(*span, "this assignment target"),
            Stmt::Expr(e) => self.expr(e),
            Stmt::If { cond, then, else_ } => {
                self.expr(cond);
                self.stmts(then);
                if let Some(b) = else_ {
                    self.stmts(b);
                }
            }
            Stmt::While { cond, body } => {
                self.expr(cond);
                self.stmts(body);
            }
            Stmt::Return { value, .. } => {
                if let Some(e) = value {
                    self.expr(e);
                } else {
                    self.bad(stmt_span(s), "`return` without a value");
                }
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
            other => self.bad(stmt_span(other), "this statement"),
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Ident(_) => {}
            ExprKind::Unary { expr, .. } => self.expr(expr),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::Call { callee, args, .. } => {
                if !self.const_names.contains(callee.as_str()) {
                    self.bad(
                        e.span,
                        &format!("calling `{callee}` (only calls to const functions are allowed)"),
                    );
                }
                for a in args {
                    self.expr(&a.value);
                }
            }
            _ => self.bad(e.span, "this expression"),
        }
    }
}
