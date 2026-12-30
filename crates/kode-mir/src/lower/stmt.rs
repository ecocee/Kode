use kode_sema::Type;
use kode_syntax::ast::{Arm, Expr, ExprKind, Pattern, Stmt, Target};

use super::data::{list_rt, wide_opt};
use super::{default_operand, Lowerer, V};
use crate::ir::*;

impl<'a> Lowerer<'a> {
    fn block(&mut self, stmts: &[Stmt]) {
        self.push_scope();
        for s in stmts {
            self.stmt(s);
        }
        self.pop_scope();
    }

    /// Lower every pending `finally` block, innermost first, before leaving a
    /// function. The stack is restored so later code on other paths still sees
    /// the cleanup.
    fn run_cleanups(&mut self) {
        let saved = std::mem::take(&mut self.cleanups);
        for (block, _) in saved.iter().rev() {
            self.block(block);
        }
        self.cleanups = saved;
    }

    /// Lower the `finally` blocks that sit inside the loop being left.
    fn run_loop_cleanups(&mut self) {
        let depth = self.loops.len();
        let saved = std::mem::take(&mut self.cleanups);
        for (block, loops) in saved.iter().rev() {
            if *loops >= depth {
                self.block(block);
            }
        }
        self.cleanups = saved;
    }

    /// Store `v` into a local variable. Heap values take ownership and release the old one.
    fn store_local(&mut self, target: LocalId, v: V, ty: Ty) {
        if ty == Ty::Ref {
            let op = self.own(v);
            self.emit(Inst::Release(Operand::Local(target)));
            self.emit(Inst::Assign {
                dst: target,
                rv: Rvalue::Use(op),
            });
        } else {
            self.emit(Inst::Assign {
                dst: target,
                rv: Rvalue::Use(v.op),
            });
        }
    }

    /// Store into an optional number: keep the value and the `present` flag in
    /// step. `none` clears the flag; anything else sets it.
    pub(crate) fn store_opt(&mut self, value_id: LocalId, flag_id: LocalId, scalar: Ty, v: V) {
        let flag = match v.present.clone() {
            Some(f) => f,
            None => Operand::Bool(!matches!(v.op, Operand::NullRef)),
        };
        let value = if matches!(v.op, Operand::NullRef) {
            default_operand(scalar)
        } else {
            v.op.clone()
        };
        self.emit(Inst::Assign {
            dst: value_id,
            rv: Rvalue::Use(value),
        });
        self.emit(Inst::Assign {
            dst: flag_id,
            rv: Rvalue::Use(flag),
        });
    }

    fn store_field(&mut self, base: Operand, offset: i32, ty: Ty, v: V) {
        if ty == Ty::Ref {
            let new = self.own(v);
            let old = self.new_temp(Ty::Ref);
            self.emit(Inst::Load {
                dst: old,
                base: base.clone(),
                offset,
                ty: Ty::Ref,
            });
            self.emit(Inst::Store {
                base,
                offset,
                value: new,
            });
            self.emit(Inst::Release(Operand::Local(old)));
        } else {
            self.emit(Inst::Store {
                base,
                offset,
                value: v.op,
            });
        }
    }

    pub(crate) fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Expr(e) => {
                let v = self.expr(e);
                self.release_if_owned(v);
            }
            Stmt::Assign {
                target, ty, value, ..
            } => self.assign(target, ty.as_ref(), value),
            Stmt::If { cond, then, else_ } => {
                let c = self.expr(cond);
                let then_bb = self.new_block();
                let join = self.new_block();
                let else_bb = if else_.is_some() {
                    self.new_block()
                } else {
                    join
                };
                self.term(Terminator::Branch {
                    cond: c.op,
                    then_bb,
                    else_bb,
                });
                self.switch(then_bb);
                self.block(then);
                self.term(Terminator::Goto(join));
                if let Some(e) = else_ {
                    self.switch(else_bb);
                    self.block(e);
                    self.term(Terminator::Goto(join));
                }
                self.switch(join);
            }
            Stmt::While { cond, body } => {
                let header = self.new_block();
                let body_bb = self.new_block();
                let exit = self.new_block();
                self.term(Terminator::Goto(header));
                self.switch(header);
                let c = self.expr(cond);
                self.term(Terminator::Branch {
                    cond: c.op,
                    then_bb: body_bb,
                    else_bb: exit,
                });
                self.switch(body_bb);
                self.loops.push((header, exit));
                self.block(body);
                self.loops.pop();
                self.term(Terminator::Goto(header));
                self.switch(exit);
            }
            Stmt::For {
                var,
                start,
                end,
                inclusive,
                body,
                ..
            } => self.lower_for(var, start, end, *inclusive, body),
            Stmt::ForIn { vars, iter, body } => self.lower_for_in(vars, iter, body),
            Stmt::Match {
                scrutinee, arms, ..
            } => self.lower_match(scrutinee, arms),
            Stmt::Throw { value, .. } => {
                let ty = self.expr_type(value);
                let v = self.expr(value);
                let obj = if *ty == Type::Str {
                    let msg = self.own(v);
                    self.make_error(msg)
                } else {
                    self.own(v)
                };
                self.raise(obj);
                self.start_dead_block();
            }
            Stmt::Try {
                body,
                var,
                handler,
                finally,
            } => {
                let join = self.new_block();
                if let Some(f) = finally {
                    self.cleanups.push((f.clone(), self.loops.len()));
                }
                let Some(handler) = handler else {
                    // `try { } finally { }`: an error still runs `finally`, then keeps going.
                    let escape = self.new_block();
                    self.push_handler(escape);
                    self.block(body);
                    self.handlers.pop();
                    self.term(Terminator::Goto(join));
                    // Inside `finally` itself the cleanup must not run again.
                    self.cleanups.pop();
                    self.switch(escape);
                    if let Some(f) = finally {
                        self.block(f);
                    }
                    self.goto_error();
                    self.start_dead_block();
                    self.switch(join);
                    if let Some(f) = finally {
                        self.block(f);
                    }
                    return;
                };
                let (name, _) = var.as_ref().expect("checked: `catch` names the error");
                let handler_bb = self.new_block();
                self.push_handler(handler_bb);
                self.block(body);
                self.handlers.pop();
                self.term(Terminator::Goto(join));

                self.switch(handler_bb);
                self.push_scope();
                let ev = self.declare_var(name, Ty::Ref);
                self.emit(Inst::Release(Operand::Local(ev)));
                self.emit(Inst::Call {
                    dst: Some(ev),
                    callee: Callee::Rt(RtFn::ErrTake),
                    args: vec![],
                });
                match finally {
                    Some(f) => {
                        // The handler may throw again; `finally` still runs, then the
                        // new error travels to the enclosing handler.
                        let rethrow = self.new_block();
                        self.push_handler(rethrow);
                        for s in handler {
                            self.stmt(s);
                        }
                        self.handlers.pop();
                        self.pop_scope();
                        self.term(Terminator::Goto(join));
                        // Inside `finally` itself the cleanup must not run again.
                        self.cleanups.pop();
                        self.switch(rethrow);
                        self.block(f);
                        self.goto_error();
                        self.start_dead_block();
                    }
                    None => {
                        for s in handler {
                            self.stmt(s);
                        }
                        self.pop_scope();
                        self.term(Terminator::Goto(join));
                    }
                }
                self.switch(join);
                if let Some(f) = finally {
                    self.block(f);
                }
            }
            Stmt::Break(_) => {
                let (_, exit) = *self.loops.last().expect("checked: inside a loop");
                self.run_loop_cleanups();
                self.term(Terminator::Goto(exit));
                self.start_dead_block();
            }
            Stmt::Continue(_) => {
                let (cont, _) = *self.loops.last().expect("checked: inside a loop");
                self.run_loop_cleanups();
                self.term(Terminator::Goto(cont));
                self.start_dead_block();
            }
            Stmt::Return { value, .. } => {
                match value {
                    Some(e) => {
                        let v = self.expr(e);
                        let ret = self.ret;
                        self.run_cleanups();
                        self.return_value(v, ret);
                    }
                    None => {
                        self.run_cleanups();
                        self.goto_exit();
                    }
                }
                self.start_dead_block();
            }
        }
    }

    fn assign(&mut self, target: &Target, ty: Option<&kode_syntax::ast::TypeAnn>, value: &Expr) {
        match target {
            Target::Var(name, _) => {
                // Assigning to a local that is already an optional pair keeps it one.
                if let Some(id) = self.lookup(name) {
                    if let Some(&flag) = self.opt_flags.get(&id) {
                        let scalar = self.locals[id].ty;
                        let v = self.expr(value);
                        self.store_opt(id, flag, scalar, v);
                        return;
                    }
                }
                // A declaration with an optional number/bool annotation.
                if let Some(inner) = ty
                    .and_then(|a| kode_sema::types::ann_type(a, self.checked))
                    .and_then(|t| kode_sema::types::is_opt_scalar(&t))
                {
                    let scalar = self.mty(&inner);
                    let v = self.expr(value);
                    let id = self.declare_var_opt(name, scalar);
                    let flag = self.opt_flags[&id];
                    self.store_opt(id, flag, scalar, v);
                    return;
                }
                let vty = self.expr_type(value).clone();
                // `x = maybe(1)`: the value's own type is the pair, so the new
                // local is one too (ADR 0041).
                if let Some(inner) = kode_sema::types::is_opt_scalar(&vty) {
                    let scalar = self.mty(&inner);
                    let v = self.expr(value);
                    let id = self.declare_var_opt(name, scalar);
                    let flag = self.opt_flags[&id];
                    self.store_opt(id, flag, scalar, v);
                    return;
                }
                let ty = self.mty(&vty);
                let v = self.expr(value);
                if let Some(id) = self.lookup(name) {
                    self.store_local(id, v, ty);
                } else if let Some((offset, fty, is_weak)) = self.this_field(name) {
                    let this = Operand::Local(self.this_local.unwrap());
                    if is_weak {
                        let value = v.op.clone();
                        self.emit(Inst::Call {
                            dst: None,
                            callee: Callee::Rt(RtFn::WeakSet),
                            args: vec![this, Operand::Int(offset as i64), value],
                        });
                        self.release_if_owned(v);
                    } else if let Some(scalar) = kode_sema::types::is_opt_scalar(&fty) {
                        let st = self.mty(&scalar);
                        self.emit(Inst::Store {
                            base: this.clone(),
                            offset,
                            value: Lowerer::opt_value(&v.op, st),
                        });
                        let flag = Self::opt_field_flag(value, &v);
                        self.emit(Inst::Store {
                            base: this,
                            offset: offset + 8,
                            value: flag,
                        });
                    } else {
                        self.store_field(this, offset, self.mty(&fty), v);
                    }
                } else {
                    let id = self.declare_var(name, ty);
                    self.store_local(id, v, ty);
                }
            }
            Target::Index { obj, index } => {
                let ot = self.expr_type(obj);
                let ov = self.expr(obj);
                let iv = self.expr(index);
                let v = self.expr(value);
                let line = Operand::Int(self.line_of(value.span.start));
                let (el, rt) = match ot {
                    Type::Map(el) => (el, RtFn::MapSet),
                    // Lists of `bool` keep one byte per item, so they need the
                    // packed accessors ("list_rt").
                    Type::List(el) => (el, list_rt(el, RtFn::ListSet)),
                    _ => unreachable!("checked: a list or map"),
                };
                let is_wide = wide_opt(el);
                let is_map = matches!(ot, Type::Map(_));
                let mut owned_key = false;
                let args = if is_map {
                    owned_key = iv.owned;
                    let key_op = if owned_key {
                        self.own(iv.clone())
                    } else {
                        let op = iv.op.clone();
                        self.release_if_owned(iv.clone());
                        op
                    };
                    if is_wide {
                        let inner = match el.as_ref() {
                            Type::Opt(b) => b.as_ref(),
                            _ => unreachable!(),
                        };
                        let flag = match v.present.clone() {
                            Some(f) => f,
                            None => Operand::Bool(!matches!(v.op, Operand::NullRef)),
                        };
                        let value = if matches!(v.op, Operand::NullRef) {
                            default_operand(self.mty(inner))
                        } else {
                            v.op.clone()
                        };
                        let raw = self.raw_value(value, inner);
                        self.release_if_owned(v);
                        vec![ov.op.clone(), key_op, raw, flag]
                    } else {
                        vec![ov.op.clone(), key_op, {
                            let op = if self.mty(el) == Ty::Ref {
                                self.own(v)
                            } else {
                                v.op
                            };
                            self.raw_value(op, el)
                        }]
                    }
                } else if is_wide {
                    let inner = match el.as_ref() {
                        Type::Opt(b) => b.as_ref(),
                        _ => unreachable!(),
                    };
                    let flag = match v.present.clone() {
                        Some(f) => f,
                        None => Operand::Bool(!matches!(v.op, Operand::NullRef)),
                    };
                    let value = if matches!(v.op, Operand::NullRef) {
                        default_operand(self.mty(inner))
                    } else {
                        v.op.clone()
                    };
                    let value = self.raw_value(value, inner);
                    vec![ov.op.clone(), iv.op.clone(), value, flag, line]
                } else {
                    let op = if self.mty(el) == Ty::Ref {
                        self.own(v)
                    } else {
                        v.op
                    };
                    let raw = self.raw_value(op, el);
                    vec![ov.op.clone(), iv.op.clone(), raw, line]
                };
                let rt = if is_map {
                    match (is_wide, owned_key) {
                        (true, true) => RtFn::MapSetWideOwned,
                        (true, false) => RtFn::MapSetWide,
                        (false, true) => RtFn::MapSetOwned,
                        (false, false) => RtFn::MapSet,
                    }
                } else {
                    rt
                };
                self.emit(Inst::Call {
                    dst: None,
                    callee: Callee::Rt(rt),
                    args,
                });
                if !is_map {
                    self.release_if_owned(iv);
                }
                self.release_if_owned(ov);
            }
            Target::Field { obj, name, .. } => {
                let ot = self.expr_type(obj);
                let Type::Class(cn) = ot else {
                    unreachable!("checked: a class value")
                };
                let ci = self.checked.class_index[cn];
                let fields = self.checked.classes[ci].fields.clone();
                let fi = fields.iter().position(|f| f.name == *name).unwrap();
                let fty = self.mty(&fields[fi].ty);
                let offset = self.field_offsets(ci).0[fi];
                let ov = self.expr(obj);
                let v = self.expr(value);
                if let Some(scalar) = kode_sema::types::is_opt_scalar(&fields[fi].ty) {
                    // `p.n = none`: both slots, so the flag always moves with
                    // the value (ADR 0041 §2).
                    let st = self.mty(&scalar);
                    self.emit(Inst::Store {
                        base: ov.op.clone(),
                        offset,
                        value: Lowerer::opt_value(&v.op, st),
                    });
                    let flag = Self::opt_field_flag(value, &v);
                    self.emit(Inst::Store {
                        base: ov.op.clone(),
                        offset: offset + 8,
                        value: flag,
                    });
                } else if fields[fi].is_weak {
                    let value = v.op.clone();
                    self.emit(Inst::Call {
                        dst: None,
                        callee: Callee::Rt(RtFn::WeakSet),
                        args: vec![ov.op.clone(), Operand::Int(offset as i64), value],
                    });
                    self.release_if_owned(v);
                } else {
                    self.store_field(ov.op.clone(), offset, fty, v);
                }
                self.release_if_owned(ov);
            }
        }
    }

    fn lower_for(&mut self, var: &str, start: &Expr, end: &Expr, inclusive: bool, body: &[Stmt]) {
        let s = self.expr(start);
        let en = self.expr(end);

        self.push_scope();
        let i = self.declare_var(var, Ty::Int);
        // The end of the range is evaluated once.
        let end_local = self.new_temp(Ty::Int);
        self.emit(Inst::Assign {
            dst: i,
            rv: Rvalue::Use(s.op),
        });
        self.emit(Inst::Assign {
            dst: end_local,
            rv: Rvalue::Use(en.op),
        });

        let header = self.new_block();
        let body_bb = self.new_block();
        let step = self.new_block();
        let exit = self.new_block();

        self.term(Terminator::Goto(header));
        self.switch(header);
        let cond = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: cond,
            rv: Rvalue::Binary(
                if inclusive { BinOp::Le } else { BinOp::Lt },
                Operand::Local(i),
                Operand::Local(end_local),
            ),
        });
        self.term(Terminator::Branch {
            cond: Operand::Local(cond),
            then_bb: body_bb,
            else_bb: exit,
        });

        self.switch(body_bb);
        self.loops.push((step, exit));
        self.block(body);
        self.loops.pop();
        self.term(Terminator::Goto(step));

        self.switch(step);
        self.emit(Inst::Assign {
            dst: i,
            rv: Rvalue::Binary(BinOp::Add, Operand::Local(i), Operand::Int(1)),
        });
        self.term(Terminator::Goto(header));

        self.switch(exit);
        self.pop_scope();
    }

    /// `for x in list`, `for i, x in list`, `for k, v in map`
    fn lower_for_in(
        &mut self,
        vars: &[(String, kode_diagnostics::Span)],
        iter: &Expr,
        body: &[Stmt],
    ) {
        let it_ty = self.expr_type(iter);
        let is_map = matches!(it_ty, Type::Map(_));
        let iv = self.expr(iter);

        // Keep the collection alive for the whole loop.
        let holder = self.hidden_ref();
        let op = self.own(iv);
        self.emit(Inst::Release(Operand::Local(holder)));
        self.emit(Inst::Assign {
            dst: holder,
            rv: Rvalue::Use(op),
        });
        let h = Operand::Local(holder);

        let n = self.new_temp(Ty::Int);
        self.emit(Inst::Call {
            dst: Some(n),
            callee: Callee::Rt(if is_map { RtFn::MapLen } else { RtFn::ListLen }),
            args: vec![h.clone()],
        });
        let idx = self.new_temp(Ty::Int);
        self.emit(Inst::Assign {
            dst: idx,
            rv: Rvalue::Use(Operand::Int(0)),
        });

        let header = self.new_block();
        let body_bb = self.new_block();
        let step = self.new_block();
        let exit = self.new_block();
        self.term(Terminator::Goto(header));
        self.switch(header);
        let cond = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: cond,
            rv: Rvalue::Binary(BinOp::Lt, Operand::Local(idx), Operand::Local(n)),
        });
        self.term(Terminator::Branch {
            cond: Operand::Local(cond),
            then_bb: body_bb,
            else_bb: exit,
        });

        self.switch(body_bb);
        self.push_scope();
        let line = Operand::Int(self.line_of(iter.span.start));
        match it_ty {
            Type::List(el) => {
                if wide_opt(el) {
                    let scalar = match el.as_ref() {
                        Type::Opt(i) => i.as_ref().clone(),
                        _ => unreachable!(),
                    };
                    let val = self.call_raw(
                        RtFn::ListGetWideVal,
                        vec![h.clone(), Operand::Local(idx), line.clone()],
                        &scalar,
                    );
                    let flag = self.call_raw(
                        RtFn::ListGetWideFlag,
                        vec![h.clone(), Operand::Local(idx), line],
                        &Type::Bool,
                    );
                    if vars.len() == 2 {
                        let iv = self.declare_var(&vars[0].0, Ty::Int);
                        self.emit(Inst::Assign {
                            dst: iv,
                            rv: Rvalue::Use(Operand::Local(idx)),
                        });
                    }
                    let name = &vars[vars.len() - 1].0;
                    let scalar = match el.as_ref() {
                        Type::Opt(i) => i.as_ref().clone(),
                        _ => unreachable!(),
                    };
                    let scalar_ty = self.mty(&scalar);
                    let var = self.declare_var_opt(name, scalar_ty);
                    let flag_id = self.opt_flags[&var];
                    self.store_opt(var, flag_id, scalar_ty, V::opt(val, flag));
                } else {
                    let item = self.call_raw(
                        list_rt(el, RtFn::ListGet),
                        vec![h.clone(), Operand::Local(idx), line],
                        el,
                    );
                    if vars.len() == 2 {
                        let iv = self.declare_var(&vars[0].0, Ty::Int);
                        self.emit(Inst::Assign {
                            dst: iv,
                            rv: Rvalue::Use(Operand::Local(idx)),
                        });
                    }
                    let name = &vars[vars.len() - 1].0;
                    let ety = self.mty(el);
                    let var = self.declare_var(name, ety);
                    self.store_local(var, V::val(item), ety);
                }
            }
            Type::Map(el) => {
                let key = self.new_temp(Ty::Ref);
                self.emit(Inst::Call {
                    dst: Some(key),
                    callee: Callee::Rt(RtFn::MapKeyAt),
                    args: vec![h.clone(), Operand::Local(idx)],
                });
                let kv = self.declare_var(&vars[0].0, Ty::Ref);
                self.store_local(kv, V::val(Operand::Local(key)), Ty::Ref);
                if vars.len() == 2 {
                    if wide_opt(el) {
                        let scalar = match el.as_ref() {
                            Type::Opt(i) => i.as_ref().clone(),
                            _ => unreachable!(),
                        };
                        let val = self.call_raw(
                            RtFn::MapValAtWideVal,
                            vec![h.clone(), Operand::Local(idx)],
                            &scalar,
                        );
                        let flag = self.call_raw(
                            RtFn::MapValAtWideFlag,
                            vec![h.clone(), Operand::Local(idx)],
                            &Type::Bool,
                        );
                        let scalar_ty = self.mty(&scalar);
                        let vv = self.declare_var_opt(&vars[1].0, scalar_ty);
                        let flag_id = self.opt_flags[&vv];
                        self.store_opt(vv, flag_id, scalar_ty, V::opt(val, flag));
                    } else {
                        let val =
                            self.call_raw(RtFn::MapValAt, vec![h.clone(), Operand::Local(idx)], el);
                        let ety = self.mty(el);
                        let vv = self.declare_var(&vars[1].0, ety);
                        self.store_local(vv, V::val(val), ety);
                    }
                }
            }
            _ => unreachable!("checked: a list or map"),
        }
        self.loops.push((step, exit));
        for s in body {
            self.stmt(s);
        }
        self.loops.pop();
        self.pop_scope();
        self.term(Terminator::Goto(step));

        self.switch(step);
        self.emit(Inst::Assign {
            dst: idx,
            rv: Rvalue::Binary(BinOp::Add, Operand::Local(idx), Operand::Int(1)),
        });
        self.term(Terminator::Goto(header));
        self.switch(exit);
    }

    /// `Shape.Circle(r)` in a pattern: the variant index and the binding names,
    /// in field order.
    fn binding_pattern(&self, p: &Expr, ei: usize) -> Option<(usize, Vec<String>)> {
        let ExprKind::MethodCall {
            obj, name, args, ..
        } = &p.kind
        else {
            return None;
        };
        let ExprKind::Ident(vn) = &obj.kind else {
            return None;
        };
        if self.checked.enum_index.get(vn) != Some(&ei) {
            return None;
        }
        let info = &self.checked.enums[ei];
        let vi = info.variant_index(name)?;
        let fields = &info.fields[vi];
        if fields.is_empty() || fields.len() != args.len() {
            return None;
        }
        let names: Vec<String> = args
            .iter()
            .map(|a| match &a.value.kind {
                ExprKind::Ident(n) => n.clone(),
                _ => String::new(),
            })
            .collect();
        Some((vi, names))
    }

    /// `Shape.Circle` in a pattern position: the tag, not a value.
    fn pattern_tag(&self, e: &Expr, ei: usize) -> Option<Operand> {
        let ExprKind::Member { obj, name, .. } = &e.kind else {
            return None;
        };
        let ExprKind::Ident(n) = &obj.kind else {
            return None;
        };
        if self.checked.enum_index.get(n) != Some(&ei) {
            return None;
        }
        self.checked.enums[ei]
            .variant_index(name)
            .map(|v| Operand::Int(v as i64))
    }

    fn lower_match(&mut self, scrutinee: &Expr, arms: &[Arm]) {
        let st = self.expr_type(scrutinee);
        let sv = self.expr(scrutinee);
        // A payload enum is a heap object, so a `match` on one compares tags.
        let payload_ei = match st {
            Type::Enum(n) => {
                let ei = self.checked.enum_index[n];
                self.checked.enums[ei].has_payloads().then_some(ei)
            }
            _ => None,
        };
        let mut obj_holder: Option<LocalId> = None;
        // A string scrutinee is kept alive in a hidden variable.
        let sop = if *st == Type::Str {
            let holder = self.hidden_ref();
            let op = self.own(sv);
            self.emit(Inst::Release(Operand::Local(holder)));
            self.emit(Inst::Assign {
                dst: holder,
                rv: Rvalue::Use(op),
            });
            Operand::Local(holder)
        } else if payload_ei.is_some() {
            // The object stays alive for field bindings; `sop` is only the tag.
            let holder = self.hidden_ref();
            let op = self.own(sv);
            self.emit(Inst::Release(Operand::Local(holder)));
            self.emit(Inst::Assign {
                dst: holder,
                rv: Rvalue::Use(op),
            });
            obj_holder = Some(holder);
            let tag = self.new_temp(Ty::Int);
            self.emit(Inst::Call {
                dst: Some(tag),
                callee: Callee::Rt(RtFn::EnumTag),
                args: vec![Operand::Local(holder)],
            });
            Operand::Local(tag)
        } else {
            sv.op
        };

        let join = self.new_block();
        for arm in arms {
            match &arm.pattern {
                Pattern::Wildcard => {
                    self.block(&arm.body);
                    self.term(Terminator::Goto(join));
                    self.switch(join);
                    return;
                }
                Pattern::Value(p) => {
                    // A variant pattern names a tag; constructing the variant
                    // here would compare a pointer with an int. `Shape.Circle(r)`
                    // additionally binds the fields (ADR 0039 §4.3).
                    let binding = payload_ei.and_then(|ei| self.binding_pattern(p, ei));
                    let pv = match &binding {
                        Some((vi, _)) => V::val(Operand::Int(*vi as i64)),
                        None => match payload_ei.and_then(|ei| self.pattern_tag(p, ei)) {
                            Some(tag) => V::val(tag),
                            None => self.expr(p),
                        },
                    };
                    let cond = self.new_temp(Ty::Bool);
                    if *st == Type::Str {
                        self.emit(Inst::Call {
                            dst: Some(cond),
                            callee: Callee::Rt(RtFn::StrEq),
                            args: vec![sop.clone(), pv.op.clone()],
                        });
                    } else {
                        self.emit(Inst::Assign {
                            dst: cond,
                            rv: Rvalue::Binary(BinOp::Eq, sop.clone(), pv.op.clone()),
                        });
                    }
                    self.release_if_owned(pv);
                    let arm_bb = self.new_block();
                    let next = self.new_block();
                    self.term(Terminator::Branch {
                        cond: Operand::Local(cond),
                        then_bb: arm_bb,
                        else_bb: next,
                    });
                    self.switch(arm_bb);
                    if let (Some((vi, names)), Some(ei), Some(holder)) =
                        (&binding, payload_ei, obj_holder)
                    {
                        let fields = self.checked.enums[ei].fields[*vi].clone();
                        for (i, ((_, fty), name)) in fields.iter().zip(names.iter()).enumerate() {
                            let load_ty = self.mty(fty);
                            let f = self.new_temp(load_ty);
                            self.emit(Inst::Load {
                                dst: f,
                                base: Operand::Local(holder),
                                offset: 40 + 8 * i as i32,
                                ty: load_ty,
                            });
                            let id = self.declare_var(name, load_ty);
                            self.store_local(id, V::val(Operand::Local(f)), load_ty);
                        }
                    }
                    self.block(&arm.body);
                    self.term(Terminator::Goto(join));
                    self.switch(next);
                }
            }
        }
        // No arm matched (the checker made sure this cannot happen for enums and bools).
        self.term(Terminator::Goto(join));
        self.switch(join);
    }
}
