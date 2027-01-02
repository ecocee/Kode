//! Lowering of lists, maps, class instances, optionals and errors.

use kode_syntax::ast::{Arg, Expr, ExprKind, Stmt};

use kode_sema::types::CFieldKind;
use kode_sema::Type;

use super::{default_operand, mir_ty, Lowerer, V};
use crate::ir::*;

fn strip_opt(t: &Type) -> &Type {
    match t {
        Type::Opt(i) => i,
        t => t,
    }
}

/// Lists of `bool` are stored with one byte per item.
pub(crate) fn packed(el: &Type) -> bool {
    *el == Type::Bool
}

/// Lists of optional scalars are stored with two u64 slots per item.
pub(crate) fn wide_opt(el: &Type) -> bool {
    matches!(el, Type::Opt(i) if matches!(**i, Type::Int | Type::Float | Type::Bool))
}

/// The runtime function for a list operation, depending on the item type.
pub(crate) fn list_rt(el: &Type, base: RtFn) -> RtFn {
    if packed(el) {
        return match base {
            RtFn::ListPush => RtFn::ListPush8,
            RtFn::ListGet => RtFn::ListGet8,
            RtFn::ListSet => RtFn::ListSet8,
            RtFn::ListSlice => RtFn::ListSlice8,
            other => other,
        };
    }
    if wide_opt(el) {
        return match base {
            RtFn::ListPush => RtFn::ListPushWide,
            RtFn::ListSet => RtFn::ListSetWide,
            RtFn::ListSlice => RtFn::ListSliceWide,
            other => other,
        };
    }
    base
}

impl<'a> Lowerer<'a> {
    /// Store a value in a 64-bit slot (list item, map value).
    pub fn raw_value(&mut self, op: Operand, ty: &Type) -> Operand {
        let kind = match self.mty(ty) {
            Ty::Bool => CastKind::BoolToInt,
            Ty::Float => CastKind::FloatToBits,
            _ => return op,
        };
        let t = self.new_temp(Ty::Int);
        self.emit(Inst::Assign {
            dst: t,
            rv: Rvalue::Cast(kind, op),
        });
        Operand::Local(t)
    }

    /// Call a runtime function that returns a 64-bit slot, and convert it to `ty`.
    pub fn call_raw(&mut self, rt: RtFn, args: Vec<Operand>, ty: &Type) -> Operand {
        let m = self.mty(ty);
        let raw_ty = if matches!(m, Ty::Int | Ty::Ref) {
            m
        } else {
            Ty::Int
        };
        let t = self.new_temp(raw_ty);
        self.emit(Inst::Call {
            dst: Some(t),
            callee: Callee::Rt(rt),
            args,
        });
        let kind = match m {
            Ty::Bool => CastKind::IntToBool,
            Ty::Float => CastKind::BitsToFloat,
            _ => return Operand::Local(t),
        };
        let c = self.new_temp(m);
        self.emit(Inst::Assign {
            dst: c,
            rv: Rvalue::Cast(kind, Operand::Local(t)),
        });
        Operand::Local(c)
    }

    /// The result `result` was read out of `base`. If `base` was a temporary we
    /// own, keep the result alive past the release of `base`.
    pub fn borrow_result(&mut self, base: V, result: Operand, ty: &Type) -> V {
        if !base.owned {
            return V::val(result);
        }
        if self.mty(ty) == Ty::Ref {
            self.emit(Inst::Retain(result.clone()));
            self.release_if_owned(base);
            self.owned(result)
        } else {
            self.release_if_owned(base);
            V::val(result)
        }
    }

    pub fn make_error(&mut self, message: Operand) -> Operand {
        let p = self.new_temp(Ty::Ref);
        self.emit(Inst::Call {
            dst: Some(p),
            callee: Callee::Rt(RtFn::ObjNew),
            args: vec![Operand::Int(2), Operand::Int(1)],
        });
        self.emit(Inst::Store {
            base: Operand::Local(p),
            offset: 40,
            value: message,
        });
        Operand::Local(p)
    }

    /// Raise an error object (the runtime takes ownership) and jump to the handler.
    pub fn raise(&mut self, obj: Operand) {
        self.emit(Inst::Call {
            dst: None,
            callee: Callee::Rt(RtFn::ErrThrow),
            args: vec![obj],
        });
        self.goto_error();
    }

    pub(crate) fn list_lit(&mut self, items: &[Expr], e: &Expr) -> V {
        let Type::List(el) = self.expr_type(e) else {
            unreachable!("a list literal has a list type")
        };
        let el: &Type = el;
        let t = self.new_temp(Ty::Ref);
        let is_wide = wide_opt(el);
        self.emit(Inst::Call {
            dst: Some(t),
            callee: Callee::Rt(if packed(el) {
                RtFn::ListNewPacked
            } else if is_wide {
                RtFn::ListNewWide
            } else {
                RtFn::ListNew
            }),
            args: if packed(el) || is_wide {
                vec![]
            } else {
                vec![Operand::Int(
                    (self.mty(el) == Ty::Ref && *el != Type::NoneT) as i64,
                )]
            },
        });
        let lv = self.owned(Operand::Local(t));
        for x in items {
            let v = self.expr(x);
            if is_wide {
                let Type::Opt(inner) = el else { unreachable!() };
                let scalar_ty = self.mty(inner);
                // Convert item (which may be `none`) into a (value, flag) pair.
                let flag = match v.present.clone() {
                    Some(f) => f,
                    None => Operand::Bool(!matches!(v.op, Operand::NullRef)),
                };
                let value = if matches!(v.op, Operand::NullRef) {
                    default_operand(scalar_ty)
                } else {
                    v.op.clone()
                };
                let value = self.raw_value(value, inner);
                self.emit(Inst::Call {
                    dst: None,
                    callee: Callee::Rt(RtFn::ListPushWide),
                    args: vec![Operand::Local(t), value, flag],
                });
                self.release_if_owned(v);
                continue;
            }
            let op = if self.mty(el) == Ty::Ref {
                self.own(v)
            } else {
                v.op
            };
            let raw = self.raw_value(op, el);
            self.emit(Inst::Call {
                dst: None,
                callee: Callee::Rt(list_rt(el, RtFn::ListPush)),
                args: vec![Operand::Local(t), raw],
            });
        }
        lv
    }

    pub(crate) fn map_lit(&mut self, pairs: &[(Expr, Expr)], e: &Expr) -> V {
        let Type::Map(el) = self.expr_type(e) else {
            unreachable!("a map literal has a map type")
        };
        let el: &Type = el;
        let is_wide = wide_opt(el);
        let t = self.new_temp(Ty::Ref);
        self.emit(Inst::Call {
            dst: Some(t),
            callee: Callee::Rt(if is_wide {
                RtFn::MapNewWide
            } else {
                RtFn::MapNew
            }),
            args: if is_wide {
                vec![]
            } else {
                vec![Operand::Int(
                    (self.mty(el) == Ty::Ref && *el != Type::NoneT) as i64,
                )]
            },
        });
        let mv = self.owned(Operand::Local(t));
        for (k, v) in pairs {
            let kv = self.expr(k);
            let vv = self.expr(v);
            let owned_key = kv.owned;
            let key_op = if owned_key {
                self.own(kv)
            } else {
                let op = kv.op.clone();
                self.release_if_owned(kv);
                op
            };
            if is_wide {
                let Type::Opt(inner) = el else { unreachable!() };
                let scalar_ty = self.mty(inner);
                let flag = match vv.present.clone() {
                    Some(f) => f,
                    None => Operand::Bool(!matches!(vv.op, Operand::NullRef)),
                };
                let value = if matches!(vv.op, Operand::NullRef) {
                    default_operand(scalar_ty)
                } else {
                    vv.op.clone()
                };
                let raw = self.raw_value(value, inner);
                self.release_if_owned(vv);
                let rt = if owned_key {
                    RtFn::MapSetWideOwned
                } else {
                    RtFn::MapSetWide
                };
                self.emit(Inst::Call {
                    dst: None,
                    callee: Callee::Rt(rt),
                    args: vec![Operand::Local(t), key_op, raw, flag],
                });
                continue;
            }
            let op = if self.mty(el) == Ty::Ref {
                self.own(vv)
            } else {
                vv.op
            };
            let raw = self.raw_value(op, el);
            let rt = if owned_key {
                RtFn::MapSetOwned
            } else {
                RtFn::MapSet
            };
            self.emit(Inst::Call {
                dst: None,
                callee: Callee::Rt(rt),
                args: vec![Operand::Local(t), key_op, raw],
            });
        }
        mv
    }

    /// `xs[a..b]`: a new list holding a copy of the range.
    pub(crate) fn slice(
        &mut self,
        obj: &Expr,
        start: Option<&Expr>,
        end: Option<&Expr>,
        inclusive: bool,
    ) -> V {
        let ot = self.expr_type(obj);
        let Type::List(el) = ot else {
            unreachable!("checked: a list")
        };
        let ov = self.expr(obj);
        let s = match start {
            Some(x) => {
                let v = self.expr(x);
                let op = v.op.clone();
                self.release_if_owned(v);
                op
            }
            None => Operand::Int(0),
        };
        let e = match end {
            Some(x) => {
                let v = self.expr(x);
                let mut op = v.op.clone();
                self.release_if_owned(v);
                if inclusive {
                    let t = self.new_temp(Ty::Int);
                    self.emit(Inst::Assign {
                        dst: t,
                        rv: Rvalue::Binary(BinOp::Add, op, Operand::Int(1)),
                    });
                    op = Operand::Local(t);
                }
                op
            }
            // The runtime clamps a bound past the end to the length.
            None => Operand::Int(i64::MAX),
        };
        let t = self.new_temp(Ty::Ref);
        self.emit(Inst::Call {
            dst: Some(t),
            callee: Callee::Rt(list_rt(el, RtFn::ListSlice)),
            args: vec![ov.op.clone(), s, e],
        });
        self.release_if_owned(ov);
        self.owned(Operand::Local(t))
    }

    /// `xs.map(f)` / `xs.filter(f)`: one inline loop, so the runtime never has to
    /// call back into user code. The source and the closure stay alive for it.
    pub(crate) fn list_map_filter(&mut self, e: &Expr, obj: &Expr, name: &str, cb: &Expr) -> V {
        let Type::List(el) = self.expr_type(obj).clone() else {
            unreachable!("checked: a list")
        };
        let Type::List(out_el) = self.expr_type(e).clone() else {
            unreachable!("checked: map and filter return a list")
        };
        // Keep the source and the closure alive across the loop, and clear them at
        // the end so the function exit does not release them twice.
        let src = self.hidden_ref();
        let sv = self.expr(obj);
        let sop = self.own(sv);
        self.emit(Inst::Assign {
            dst: src,
            rv: Rvalue::Use(sop),
        });
        let fun = self.hidden_ref();
        let fv = self.expr(cb);
        let fop = self.own(fv);
        self.emit(Inst::Assign {
            dst: fun,
            rv: Rvalue::Use(fop),
        });

        let out = self.new_temp(Ty::Ref);
        let out_wide = wide_opt(&out_el);
        self.emit(Inst::Call {
            dst: Some(out),
            callee: Callee::Rt(if packed(&out_el) {
                RtFn::ListNewPacked
            } else if out_wide {
                RtFn::ListNewWide
            } else {
                RtFn::ListNew
            }),
            args: if packed(&out_el) || out_wide {
                vec![]
            } else {
                vec![Operand::Int(
                    (self.mty(&out_el) == Ty::Ref && *out_el != Type::NoneT) as i64,
                )]
            },
        });
        let result = self.owned(Operand::Local(out));

        let i = self.new_temp(Ty::Int);
        self.emit(Inst::Assign {
            dst: i,
            rv: Rvalue::Use(Operand::Int(0)),
        });
        let len = self.new_temp(Ty::Int);
        self.emit(Inst::Call {
            dst: Some(len),
            callee: Callee::Rt(RtFn::ListLen),
            args: vec![Operand::Local(src)],
        });

        let head = self.new_block();
        let body = self.new_block();
        let done = self.new_block();
        self.term(Terminator::Goto(head));
        self.switch(head);
        let cond = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: cond,
            rv: Rvalue::Binary(BinOp::Lt, Operand::Local(i), Operand::Local(len)),
        });
        self.term(Terminator::Branch {
            cond: Operand::Local(cond),
            then_bb: body,
            else_bb: done,
        });

        self.switch(body);
        let line = Operand::Int(self.line_of(e.span.start));
        let item = self.call_raw(
            list_rt(&el, RtFn::ListGet),
            vec![Operand::Local(src), Operand::Local(i), line],
            &el,
        );
        // `map` returns the element type, `filter` takes a predicate and gets a
        // `bool` back. The destination has to have the type the closure really
        // returns: a wider slot leaves the upper bits of a `bool` result
        // undefined, and the branch below then reads garbage and keeps every
        // item.
        let res_ty = if name == "filter" {
            Ty::Bool
        } else {
            self.mty(&out_el)
        };
        let dst = (res_ty != Ty::Unit).then(|| self.new_temp(res_ty));
        self.emit(Inst::CallIndirect {
            dst,
            callee: Operand::Local(fun),
            args: vec![item.clone()],
        });
        if name == "filter" {
            // Keep the original item when the function says so.
            let keep = self.new_block();
            let skip = self.new_block();
            self.term(Terminator::Branch {
                cond: Operand::Local(dst.expect("filter returns a bool")),
                then_bb: keep,
                else_bb: skip,
            });
            self.switch(keep);
            let kept = if self.mty(&el) == Ty::Ref {
                self.own(V::val(item))
            } else {
                item
            };
            let raw = self.raw_value(kept, &el);
            self.emit(Inst::Call {
                dst: None,
                callee: Callee::Rt(list_rt(&el, RtFn::ListPush)),
                args: vec![Operand::Local(out), raw],
            });
            self.term(Terminator::Goto(skip));
            self.switch(skip);
        } else {
            // The call produced the only reference to this value, and the list
            // takes it over, so there is nothing to retain or release here.
            let d = dst.expect("map returns a value");
            let raw = self.raw_value(Operand::Local(d), &out_el);
            self.emit(Inst::Call {
                dst: None,
                callee: Callee::Rt(list_rt(&out_el, RtFn::ListPush)),
                args: vec![Operand::Local(out), raw],
            });
        }
        self.emit(Inst::Assign {
            dst: i,
            rv: Rvalue::Binary(BinOp::Add, Operand::Local(i), Operand::Int(1)),
        });
        self.term(Terminator::Goto(head));

        self.switch(done);
        for local in [src, fun] {
            self.emit(Inst::Release(Operand::Local(local)));
            self.emit(Inst::Assign {
                dst: local,
                rv: Rvalue::Use(Operand::NullRef),
            });
        }
        result
    }

    fn list_get_v(&mut self, list: Operand, idx: Operand, line: Operand, el: &Type) -> V {
        if wide_opt(el) {
            let scalar = match el {
                Type::Opt(i) => i.as_ref().clone(),
                _ => unreachable!(),
            };
            let val = self.call_raw(
                RtFn::ListGetWideVal,
                vec![list.clone(), idx.clone(), line.clone()],
                &scalar,
            );
            let flag = self.call_raw(RtFn::ListGetWideFlag, vec![list, idx, line], &Type::Bool);
            V::opt(val, flag)
        } else {
            let op = self.call_raw(list_rt(el, RtFn::ListGet), vec![list, idx, line], el);
            V::val(op)
        }
    }

    fn list_set_v(&mut self, list: Operand, idx: Operand, v: V, line: Operand, el: &Type) {
        if wide_opt(el) {
            let inner = match el {
                Type::Opt(b) => b.as_ref(),
                _ => unreachable!(),
            };
            let flag = v
                .present
                .unwrap_or(Operand::Bool(!matches!(v.op, Operand::NullRef)));
            let val = if matches!(v.op, Operand::NullRef) {
                default_operand(self.mty(inner))
            } else {
                v.op
            };
            let raw = self.raw_value(val, inner);
            self.emit(Inst::Call {
                dst: None,
                callee: Callee::Rt(RtFn::ListSetWide),
                args: vec![list, idx, raw, flag, line],
            });
        } else {
            let op = if self.mty(el) == Ty::Ref {
                self.own(v)
            } else {
                v.op
            };
            let raw = self.raw_value(op, el);
            self.emit(Inst::Call {
                dst: None,
                callee: Callee::Rt(list_rt(el, RtFn::ListSet)),
                args: vec![list, idx, raw, line],
            });
        }
    }

    fn list_push_v(&mut self, list: Operand, v: V, el: &Type) {
        if wide_opt(el) {
            let inner = match el {
                Type::Opt(b) => b.as_ref(),
                _ => unreachable!(),
            };
            let flag = v
                .present
                .unwrap_or(Operand::Bool(!matches!(v.op, Operand::NullRef)));
            let val = if matches!(v.op, Operand::NullRef) {
                default_operand(self.mty(inner))
            } else {
                v.op
            };
            let raw = self.raw_value(val, inner);
            self.emit(Inst::Call {
                dst: None,
                callee: Callee::Rt(RtFn::ListPushWide),
                args: vec![list, raw, flag],
            });
        } else {
            let op = if self.mty(el) == Ty::Ref {
                self.own(v)
            } else {
                v.op
            };
            let raw = self.raw_value(op, el);
            self.emit(Inst::Call {
                dst: None,
                callee: Callee::Rt(list_rt(el, RtFn::ListPush)),
                args: vec![list, raw],
            });
        }
    }

    /// `xs.sort(cmp)`: stable in-place bottom-up merge sort using a scratch list.
    pub(crate) fn list_sort_cmp(&mut self, e: &Expr, obj: &Expr, cb: &Expr) -> V {
        let Type::List(el) = self.expr_type(obj).clone() else {
            unreachable!("checked: a list")
        };
        let line = Operand::Int(self.line_of(e.span.start));

        let src = self.hidden_ref();
        let sv = self.expr(obj);
        let sop = self.own(sv);
        self.emit(Inst::Assign {
            dst: src,
            rv: Rvalue::Use(sop),
        });

        let fun = self.hidden_ref();
        let fv = self.expr(cb);
        let fop = self.own(fv);
        self.emit(Inst::Assign {
            dst: fun,
            rv: Rvalue::Use(fop),
        });

        let tmp = self.hidden_ref();
        self.emit(Inst::Assign {
            dst: tmp,
            rv: Rvalue::Use(Operand::NullRef),
        });

        let len = self.new_temp(Ty::Int);
        self.emit(Inst::Call {
            dst: Some(len),
            callee: Callee::Rt(RtFn::ListLen),
            args: vec![Operand::Local(src)],
        });

        let needs_sort = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: needs_sort,
            rv: Rvalue::Binary(BinOp::Gt, Operand::Local(len), Operand::Int(1)),
        });

        let alloc_tmp = self.new_block();
        let fill_head = self.new_block();
        let fill_body = self.new_block();
        let sort_start = self.new_block();
        let pass_head = self.new_block();
        let pass_body = self.new_block();
        let chunk_head = self.new_block();
        let chunk_body = self.new_block();
        let clamp_r = self.new_block();
        let merge_start = self.new_block();
        let merge_head = self.new_block();
        let merge_step = self.new_block();
        let check_j = self.new_block();
        let cmp_bb = self.new_block();
        let take_left = self.new_block();
        let take_right = self.new_block();
        let copy_init = self.new_block();
        let copy_head = self.new_block();
        let copy_body = self.new_block();
        let chunk_next = self.new_block();
        let pass_next = self.new_block();
        let done = self.new_block();

        self.term(Terminator::Branch {
            cond: Operand::Local(needs_sort),
            then_bb: alloc_tmp,
            else_bb: done,
        });

        // Allocate scratch list `tmp` and populate it with `src[0..len]`.
        self.switch(alloc_tmp);
        let tmp_raw = self.new_temp(Ty::Ref);
        let is_wide = wide_opt(&el);
        self.emit(Inst::Call {
            dst: Some(tmp_raw),
            callee: Callee::Rt(if packed(&el) {
                RtFn::ListNewPacked
            } else if is_wide {
                RtFn::ListNewWide
            } else {
                RtFn::ListNew
            }),
            args: if packed(&el) || is_wide {
                vec![]
            } else {
                vec![Operand::Int(
                    (self.mty(&el) == Ty::Ref && *el != Type::NoneT) as i64,
                )]
            },
        });
        self.emit(Inst::Assign {
            dst: tmp,
            rv: Rvalue::Use(Operand::Local(tmp_raw)),
        });
        let k = self.new_temp(Ty::Int);
        self.emit(Inst::Assign {
            dst: k,
            rv: Rvalue::Use(Operand::Int(0)),
        });
        self.term(Terminator::Goto(fill_head));

        self.switch(fill_head);
        let fill_cond = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: fill_cond,
            rv: Rvalue::Binary(BinOp::Lt, Operand::Local(k), Operand::Local(len)),
        });
        self.term(Terminator::Branch {
            cond: Operand::Local(fill_cond),
            then_bb: fill_body,
            else_bb: sort_start,
        });

        self.switch(fill_body);
        let init_v = self.list_get_v(Operand::Local(src), Operand::Local(k), line.clone(), &el);
        self.list_push_v(Operand::Local(tmp), init_v, &el);
        self.emit(Inst::Assign {
            dst: k,
            rv: Rvalue::Binary(BinOp::Add, Operand::Local(k), Operand::Int(1)),
        });
        self.term(Terminator::Goto(fill_head));

        // Bottom-up merge sort passes: width = 1, 2, 4, ...
        self.switch(sort_start);
        let width = self.new_temp(Ty::Int);
        self.emit(Inst::Assign {
            dst: width,
            rv: Rvalue::Use(Operand::Int(1)),
        });
        self.term(Terminator::Goto(pass_head));

        self.switch(pass_head);
        let w_cond = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: w_cond,
            rv: Rvalue::Binary(BinOp::Lt, Operand::Local(width), Operand::Local(len)),
        });
        self.term(Terminator::Branch {
            cond: Operand::Local(w_cond),
            then_bb: pass_body,
            else_bb: done,
        });

        self.switch(pass_body);
        let left = self.new_temp(Ty::Int);
        self.emit(Inst::Assign {
            dst: left,
            rv: Rvalue::Use(Operand::Int(0)),
        });
        self.term(Terminator::Goto(chunk_head));

        self.switch(chunk_head);
        let mid = self.new_temp(Ty::Int);
        self.emit(Inst::Assign {
            dst: mid,
            rv: Rvalue::Binary(BinOp::Add, Operand::Local(left), Operand::Local(width)),
        });
        let mid_cond = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: mid_cond,
            rv: Rvalue::Binary(BinOp::Lt, Operand::Local(mid), Operand::Local(len)),
        });
        self.term(Terminator::Branch {
            cond: Operand::Local(mid_cond),
            then_bb: chunk_body,
            else_bb: pass_next,
        });

        self.switch(chunk_body);
        let right = self.new_temp(Ty::Int);
        self.emit(Inst::Assign {
            dst: right,
            rv: Rvalue::Binary(BinOp::Add, Operand::Local(mid), Operand::Local(width)),
        });
        let r_over = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: r_over,
            rv: Rvalue::Binary(BinOp::Gt, Operand::Local(right), Operand::Local(len)),
        });
        self.term(Terminator::Branch {
            cond: Operand::Local(r_over),
            then_bb: clamp_r,
            else_bb: merge_start,
        });

        self.switch(clamp_r);
        self.emit(Inst::Assign {
            dst: right,
            rv: Rvalue::Use(Operand::Local(len)),
        });
        self.term(Terminator::Goto(merge_start));

        self.switch(merge_start);
        let i = self.new_temp(Ty::Int);
        self.emit(Inst::Assign {
            dst: i,
            rv: Rvalue::Use(Operand::Local(left)),
        });
        let j = self.new_temp(Ty::Int);
        self.emit(Inst::Assign {
            dst: j,
            rv: Rvalue::Use(Operand::Local(mid)),
        });
        self.emit(Inst::Assign {
            dst: k,
            rv: Rvalue::Use(Operand::Local(left)),
        });
        self.term(Terminator::Goto(merge_head));

        self.switch(merge_head);
        let k_cond = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: k_cond,
            rv: Rvalue::Binary(BinOp::Lt, Operand::Local(k), Operand::Local(right)),
        });
        self.term(Terminator::Branch {
            cond: Operand::Local(k_cond),
            then_bb: merge_step,
            else_bb: copy_init,
        });

        self.switch(merge_step);
        let i_lt_mid = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: i_lt_mid,
            rv: Rvalue::Binary(BinOp::Lt, Operand::Local(i), Operand::Local(mid)),
        });
        self.term(Terminator::Branch {
            cond: Operand::Local(i_lt_mid),
            then_bb: check_j,
            else_bb: take_right,
        });

        self.switch(check_j);
        let j_lt_right = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: j_lt_right,
            rv: Rvalue::Binary(BinOp::Lt, Operand::Local(j), Operand::Local(right)),
        });
        self.term(Terminator::Branch {
            cond: Operand::Local(j_lt_right),
            then_bb: cmp_bb,
            else_bb: take_left,
        });

        self.switch(cmp_bb);
        let va = self.list_get_v(Operand::Local(src), Operand::Local(i), line.clone(), &el);
        let vb = self.list_get_v(Operand::Local(src), Operand::Local(j), line.clone(), &el);
        let mut boxes = Vec::new();
        let cmp_params = [
            (String::new(), (*el).clone()),
            (String::new(), (*el).clone()),
        ];
        let cmp_args = self.pass_vals(&cmp_params, &[va, vb], &mut boxes);
        let cmp_res = self.new_temp(Ty::Int);
        self.emit(Inst::CallIndirect {
            dst: Some(cmp_res),
            callee: Operand::Local(fun),
            args: cmp_args,
        });
        for b in boxes {
            self.emit(Inst::Release(b));
        }
        let le_zero = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: le_zero,
            rv: Rvalue::Binary(BinOp::Le, Operand::Local(cmp_res), Operand::Int(0)),
        });
        self.term(Terminator::Branch {
            cond: Operand::Local(le_zero),
            then_bb: take_left,
            else_bb: take_right,
        });

        self.switch(take_left);
        let lv = self.list_get_v(Operand::Local(src), Operand::Local(i), line.clone(), &el);
        self.list_set_v(
            Operand::Local(tmp),
            Operand::Local(k),
            lv,
            line.clone(),
            &el,
        );
        self.emit(Inst::Assign {
            dst: i,
            rv: Rvalue::Binary(BinOp::Add, Operand::Local(i), Operand::Int(1)),
        });
        self.emit(Inst::Assign {
            dst: k,
            rv: Rvalue::Binary(BinOp::Add, Operand::Local(k), Operand::Int(1)),
        });
        self.term(Terminator::Goto(merge_head));

        self.switch(take_right);
        let rv_item = self.list_get_v(Operand::Local(src), Operand::Local(j), line.clone(), &el);
        self.list_set_v(
            Operand::Local(tmp),
            Operand::Local(k),
            rv_item,
            line.clone(),
            &el,
        );
        self.emit(Inst::Assign {
            dst: j,
            rv: Rvalue::Binary(BinOp::Add, Operand::Local(j), Operand::Int(1)),
        });
        self.emit(Inst::Assign {
            dst: k,
            rv: Rvalue::Binary(BinOp::Add, Operand::Local(k), Operand::Int(1)),
        });
        self.term(Terminator::Goto(merge_head));

        // Copy merged range `tmp[left..right]` back to `src[left..right]`.
        self.switch(copy_init);
        self.emit(Inst::Assign {
            dst: k,
            rv: Rvalue::Use(Operand::Local(left)),
        });
        self.term(Terminator::Goto(copy_head));

        self.switch(copy_head);
        let c_cond = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: c_cond,
            rv: Rvalue::Binary(BinOp::Lt, Operand::Local(k), Operand::Local(right)),
        });
        self.term(Terminator::Branch {
            cond: Operand::Local(c_cond),
            then_bb: copy_body,
            else_bb: chunk_next,
        });

        self.switch(copy_body);
        let cv = self.list_get_v(Operand::Local(tmp), Operand::Local(k), line.clone(), &el);
        self.list_set_v(Operand::Local(src), Operand::Local(k), cv, line, &el);
        self.emit(Inst::Assign {
            dst: k,
            rv: Rvalue::Binary(BinOp::Add, Operand::Local(k), Operand::Int(1)),
        });
        self.term(Terminator::Goto(copy_head));

        self.switch(chunk_next);
        self.emit(Inst::Assign {
            dst: left,
            rv: Rvalue::Use(Operand::Local(right)),
        });
        self.term(Terminator::Goto(chunk_head));

        self.switch(pass_next);
        self.emit(Inst::Assign {
            dst: width,
            rv: Rvalue::Binary(BinOp::Add, Operand::Local(width), Operand::Local(width)),
        });
        self.term(Terminator::Goto(pass_head));

        self.switch(done);
        for local in [src, fun, tmp] {
            self.emit(Inst::Release(Operand::Local(local)));
            self.emit(Inst::Assign {
                dst: local,
                rv: Rvalue::Use(Operand::NullRef),
            });
        }
        V::val(Operand::Int(0))
    }

    pub(crate) fn index(&mut self, obj: &Expr, index: &Expr, e: &Expr) -> V {
        let ot = self.expr_type(obj);
        let res_ty = self.expr_type(e);
        let ov = self.expr(obj);
        let iv = self.expr(index);
        let line = Operand::Int(self.line_of(e.span.start));
        // `json["key"]` and `json[i]`: the runtime returns a value owned by the parent.
        if matches!(ot, Type::Class(name) if name == "Json") {
            let (sym, params) = match self.expr_type(index) {
                Type::Str => ("kode_json_index_key", vec![Ty::Ref, Ty::Ref, Ty::Int]),
                Type::Int => ("kode_json_index_at", vec![Ty::Ref, Ty::Int, Ty::Int]),
                _ => unreachable!("checked: a Json index is a string or an int"),
            };
            let sig = self.std_sig(sym, params, Ty::Ref);
            let t = self.new_temp(Ty::Ref);
            self.emit(Inst::Call {
                dst: Some(t),
                callee: Callee::Std(sig),
                args: vec![ov.op.clone(), iv.op.clone(), line],
            });
            self.error_check();
            self.release_if_owned(iv);
            return self.borrow_result(ov, Operand::Local(t), res_ty);
        }
        if let Type::List(el) = ot {
            if wide_opt(el) {
                let scalar = match el.as_ref() {
                    Type::Opt(i) => i.as_ref().clone(),
                    _ => unreachable!(),
                };
                let line2 = line.clone();
                let val_raw = self.call_raw(
                    RtFn::ListGetWideVal,
                    vec![ov.op.clone(), iv.op.clone(), line.clone()],
                    &scalar,
                );
                let flag_raw = self.call_raw(
                    RtFn::ListGetWideFlag,
                    vec![ov.op.clone(), iv.op.clone(), line2],
                    &Type::Bool,
                );
                self.release_if_owned(iv);
                if ov.owned {
                    self.release_if_owned(ov);
                }
                return V::opt(val_raw, flag_raw);
            }
        }
        if let Type::Map(el) = ot {
            if wide_opt(el) {
                let scalar = match el.as_ref() {
                    Type::Opt(i) => i.as_ref().clone(),
                    _ => unreachable!(),
                };
                let line2 = line.clone();
                let val_raw = self.call_raw(
                    RtFn::MapGetWideVal,
                    vec![ov.op.clone(), iv.op.clone(), line.clone()],
                    &scalar,
                );
                let flag_raw = self.call_raw(
                    RtFn::MapGetWideFlag,
                    vec![ov.op.clone(), iv.op.clone(), line2],
                    &Type::Bool,
                );
                self.release_if_owned(iv);
                if ov.owned {
                    self.release_if_owned(ov);
                }
                return V::opt(val_raw, flag_raw);
            }
        }
        let rt = match ot {
            Type::Map(_) => RtFn::MapGet,
            Type::List(el) => list_rt(el, RtFn::ListGet),
            _ => unreachable!("checked: a list or map"),
        };
        let result = self.call_raw(rt, vec![ov.op.clone(), iv.op.clone(), line], res_ty);
        self.release_if_owned(iv);
        self.borrow_result(ov, result, res_ty)
    }

    pub(crate) fn member(&mut self, e: &Expr, obj: &Expr, name: &str, safe: bool) -> V {
        // `if s is Shape.Circle { s.radius }`: the checker resolved the field
        // and proved the variant (ADR 0039 §4.4).
        if let Some(&(ei, vi, fi)) = self.checked.enum_field_reads.get(&e.id) {
            let fty = self.checked.enums[ei].fields[vi][fi].1.clone();
            let ov = self.expr(obj);
            let ty = self.mty(&fty);
            let dst = self.new_temp(ty);
            let slots = self.checked.enums[ei].fields[vi].len() as i32;
            self.emit(Inst::Load {
                dst,
                base: ov.op.clone(),
                offset: Self::payload_base(slots) + 8 * fi as i32,
                ty,
            });
            return self.borrow_result(ov, Operand::Local(dst), &fty);
        }
        // `util.TAX`: a public constant from an imported module.
        if let ExprKind::Ident(n) = &obj.kind {
            if self.lookup(n).is_none()
                && !self.checked.consts.contains_key(n)
                && self.this_field(n).is_none()
            {
                if let Some(mi) = self.checked.module_index.get(n) {
                    if self.checked.modules[*mi].exports.iter().any(|e| e == name) {
                        if let Some(op) = self.const_operand(name) {
                            return V::val(op);
                        }
                    }
                }
            }
        }
        // `math.pi` and other module constants.
        if let ExprKind::Ident(n) = &obj.kind {
            if self.lookup(n).is_none()
                && !self.checked.consts.contains_key(n)
                && self.this_field(n).is_none()
            {
                if let Some(v) = kode_sema::modules::constant(n, name) {
                    return V::val(Operand::Float(v));
                }
            }
        }
        // `Color.Red`
        if let ExprKind::Ident(n) = &obj.kind {
            if self.lookup(n).is_none()
                && !self.checked.consts.contains_key(n)
                && self.this_field(n).is_none()
            {
                if let Some(&ei) = self.checked.enum_index.get(n) {
                    let info = self.checked.enums[ei].clone();
                    let tag = info.variant_index(name).unwrap();
                    // In an enum with payloads every variant is an object, even
                    // the ones without fields (ADR 0039 §2).
                    if info.has_payloads() {
                        let p = self.new_temp(Ty::Ref);
                        self.emit(Inst::Call {
                            dst: Some(p),
                            callee: Callee::Rt(RtFn::ObjNewClass),
                            args: vec![
                                Operand::Int(0),
                                Operand::Int(0),
                                Operand::Int(tag as i64),
                                Operand::Int(0),
                            ],
                        });
                        return self.owned(Operand::Local(p));
                    }
                    return V::val(Operand::Int(tag as i64));
                }
            }
        }
        let obj_ty = strip_opt(self.expr_type(obj));
        if let Type::CStruct(cname) = obj_ty {
            let si = self.checked.cstruct_index[cname];
            let info = &self.checked.cstructs[si];
            let fi = info.fields.iter().position(|(f, _)| f == name).unwrap();
            let kind = info.fields[fi].1;
            let ov = self.expr(obj);
            let result_ty = match kind {
                CFieldKind::I8
                | CFieldKind::U8
                | CFieldKind::I16
                | CFieldKind::U16
                | CFieldKind::I32
                | CFieldKind::U32
                | CFieldKind::I64
                | CFieldKind::U64 => Type::Int,
                CFieldKind::Bool => Type::Bool,
                CFieldKind::F32 | CFieldKind::F64 => Type::Float,
                CFieldKind::Ptr => Type::Ptr,
                CFieldKind::CStruct(i) => Type::CStruct(self.checked.cstructs[i].name.clone()),
            };
            let dst = self.new_temp(self.mty(&result_ty));
            self.emit(Inst::Assign {
                dst,
                rv: Rvalue::CField(si, fi, ov.op.clone()),
            });
            self.release_if_owned(ov);
            return V::val(Operand::Local(dst));
        }
        let Type::Class(cn) = obj_ty else {
            unreachable!("checked: a class value")
        };
        let class = &self.checked.classes[self.checked.class_index[cn]];
        let ci = self.checked.class_index[cn];
        let fi = class.fields.iter().position(|f| f.name == name).unwrap();
        let fty = &class.fields[fi].ty;
        let ci_offsets = self.field_offsets(ci);
        let offset = ci_offsets.0[fi];
        let ov = self.expr(obj);

        // Weak field: upgrade through the weak reference protocol instead of
        // loading the raw pointer, so a freed referent reads as `none`.
        if class.fields[fi].is_weak {
            if safe {
                let t = self.new_temp(Ty::Ref);
                self.emit(Inst::Assign {
                    dst: t,
                    rv: Rvalue::Use(Operand::NullRef),
                });
                let isnull = self.new_temp(Ty::Bool);
                self.emit(Inst::Assign {
                    dst: isnull,
                    rv: Rvalue::Binary(BinOp::Eq, ov.op.clone(), Operand::NullRef),
                });
                let load_bb = self.new_block();
                let join = self.new_block();
                self.term(Terminator::Branch {
                    cond: Operand::Local(isnull),
                    then_bb: join,
                    else_bb: load_bb,
                });
                self.switch(load_bb);
                self.emit(Inst::Call {
                    dst: Some(t),
                    callee: Callee::Rt(RtFn::WeakGet),
                    args: vec![ov.op.clone(), Operand::Int(offset as i64)],
                });
                self.term(Terminator::Goto(join));
                self.switch(join);
                self.release_if_owned(ov);
                return self.owned(Operand::Local(t));
            }
            let dst = self.new_temp(Ty::Ref);
            self.emit(Inst::Call {
                dst: Some(dst),
                callee: Callee::Rt(RtFn::WeakGet),
                args: vec![ov.op.clone(), Operand::Int(offset as i64)],
            });
            self.release_if_owned(ov);
            return self.owned(Operand::Local(dst));
        }

        // `p.n` where `n` is `int?`: the value and its flag (ADR 0041 §2).
        if let Some(scalar) = kode_sema::types::is_opt_scalar(fty) {
            if safe {
                return self.safe_opt_field(ov, offset, &scalar, fty);
            }
            let vty = self.mty(&scalar);
            let value = self.new_temp(vty);
            let flag = self.new_temp(Ty::Bool);
            self.emit(Inst::Load {
                dst: value,
                base: ov.op.clone(),
                offset,
                ty: vty,
            });
            self.emit(Inst::Load {
                dst: flag,
                base: ov.op.clone(),
                offset: offset + 8,
                ty: Ty::Bool,
            });
            self.release_if_owned(ov);
            return V::opt(Operand::Local(value), Operand::Local(flag));
        }

        if !safe {
            let dst = self.new_temp(self.mty(fty));
            self.emit(Inst::Load {
                dst,
                base: ov.op.clone(),
                offset,
                ty: self.mty(fty),
            });
            return self.borrow_result(ov, Operand::Local(dst), fty);
        }

        // `obj?.field`: none when `obj` is none.
        let t = self.new_temp(Ty::Ref);
        self.emit(Inst::Assign {
            dst: t,
            rv: Rvalue::Use(Operand::NullRef),
        });
        let isnull = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: isnull,
            rv: Rvalue::Binary(BinOp::Eq, ov.op.clone(), Operand::NullRef),
        });
        let load_bb = self.new_block();
        let join = self.new_block();
        self.term(Terminator::Branch {
            cond: Operand::Local(isnull),
            then_bb: join,
            else_bb: load_bb,
        });
        self.switch(load_bb);
        self.emit(Inst::Load {
            dst: t,
            base: ov.op.clone(),
            offset,
            ty: Ty::Ref,
        });
        self.emit(Inst::Retain(Operand::Local(t)));
        self.term(Terminator::Goto(join));
        self.switch(join);
        self.release_if_owned(ov);
        self.owned(Operand::Local(t))
    }

    /// `p?.n` on an `int?` field: none when `p` is none, otherwise the field's
    /// value and flag (ADR 0041 §2).
    fn safe_opt_field(&mut self, ov: V, offset: i32, scalar: &Type, fty: &Type) -> V {
        let vty = self.mty(scalar);
        let value = self.new_temp(vty);
        self.emit(Inst::Assign {
            dst: value,
            rv: Rvalue::Use(super::default_operand(vty)),
        });
        let flag = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: flag,
            rv: Rvalue::Use(Operand::Int(0)),
        });
        let isnull = self.new_temp(Ty::Bool);
        self.emit(Inst::Assign {
            dst: isnull,
            rv: Rvalue::Binary(BinOp::Eq, ov.op.clone(), Operand::NullRef),
        });
        let load_bb = self.new_block();
        let join = self.new_block();
        self.term(Terminator::Branch {
            cond: Operand::Local(isnull),
            then_bb: join,
            else_bb: load_bb,
        });
        self.switch(load_bb);
        self.emit(Inst::Load {
            dst: value,
            base: ov.op.clone(),
            offset,
            ty: vty,
        });
        self.emit(Inst::Load {
            dst: flag,
            base: ov.op.clone(),
            offset: offset + 8,
            ty: Ty::Bool,
        });
        self.term(Terminator::Goto(join));
        self.switch(join);
        self.release_if_owned(ov);
        let _ = fty;
        V::opt(Operand::Local(value), Operand::Local(flag))
    }

    pub(crate) fn method_call(&mut self, e: &Expr, obj: &Expr, name: &str, args: &[Arg]) -> V {
        // `Shape.Circle(radius: 1.5)`: a class instance whose class id is the
        // variant tag (ADR 0039 §3).
        if let Some(&(ei, vi)) = self.checked.enum_ctor_calls.get(&e.id) {
            return self.construct_enum(e, ei, vi, args);
        }
        // `util.add(...)`: a public function or class from an imported module.
        let module_method = match &obj.kind {
            ExprKind::Ident(n) => {
                self.lookup(n).is_none()
                    && !self.checked.consts.contains_key(n)
                    && self.this_field(n).is_none()
                    && self.checked.module_index.get(n).is_some_and(|&mi| {
                        self.checked.modules[mi].exports.iter().any(|x| x == name)
                    })
            }
            _ => false,
        };
        if module_method {
            return self.call(e, name, args);
        }
        // `Response.json(value)` / `Response.text(text)`
        if let ExprKind::Ident(n) = &obj.kind {
            if n == "Response"
                && self.lookup(n).is_none()
                && !self.checked.consts.contains_key(n)
                && self.this_field(n).is_none()
            {
                let f = match name {
                    "json" => kode_sema::std_fns::find_free("response_json"),
                    "text" => kode_sema::std_fns::find_free("response_text"),
                    _ => None,
                }
                .expect("the type checker validated the static method");
                return self.std_call(f, None, args);
            }
        }
        // `json.parse(...)`, `math.sqrt(...)`: standard-library namespaces.
        if let ExprKind::Ident(n) = &obj.kind {
            if self.lookup(n).is_none()
                && !self.checked.consts.contains_key(n)
                && self.this_field(n).is_none()
            {
                if let Some(f) = kode_sema::modules::function(n, name) {
                    return self.std_call(f, None, args);
                }
            }
        }
        if matches!(self.expr_type(obj), Type::List(_)) && (name == "map" || name == "filter") {
            return self.list_map_filter(e, obj, name, &args[0].value);
        }
        if matches!(self.expr_type(obj), Type::List(_)) && name == "sort" && args.len() == 1 {
            return self.list_sort_cmp(e, obj, &args[0].value);
        }
        let ot = self.expr_type(obj);
        if let Type::Interface(iname) = ot {
            let ii = self.checked.interface_index[iname];
            let sig = self.checked.interfaces[ii]
                .methods
                .iter()
                .find(|m| m.name == name)
                .expect("the type checker checked the method")
                .clone();
            let idx = *self
                .iface_dispatch
                .get(&(iname.clone(), name.to_string()))
                .expect("dispatch was generated");
            let ov = self.expr(obj);
            let vals = self.call_vals(e.id, args, Some(ov), sig.params.len());
            let ret = self.mty(&sig.ret);
            let mut boxes = Vec::new();
            let ops = self.pass_vals(&sig.params, &vals, &mut boxes);
            let dst = (ret != Ty::Unit).then(|| self.new_temp(ret));
            self.emit(Inst::Call {
                dst,
                callee: Callee::User(idx),
                args: ops,
            });
            self.error_check();
            for b in boxes {
                self.emit(Inst::Release(b));
            }
            for v in vals {
                self.release_if_owned(v);
            }
            return self.decode_ret(&sig.ret, dst);
        }
        if matches!(ot, Type::Class(n) if n == "Router") {
            return self.router_add(obj, name, args);
        }
        if let Some(f) = kode_sema::std_fns::find_method(ot, name) {
            return self.std_call(f, Some(obj), args);
        }
        let ov = self.expr(obj);
        match (ot, name) {
            (Type::Str, "len") | (Type::List(_), "len") | (Type::Map(_), "len") => {
                let rt = match ot {
                    Type::Str => RtFn::StrLen,
                    Type::List(_) => RtFn::ListLen,
                    _ => RtFn::MapLen,
                };
                let t = self.new_temp(Ty::Int);
                self.emit(Inst::Call {
                    dst: Some(t),
                    callee: Callee::Rt(rt),
                    args: vec![ov.op.clone()],
                });
                self.release_if_owned(ov);
                V::val(Operand::Local(t))
            }
            (Type::List(el), "add") => {
                if wide_opt(el) {
                    let inner = match el.as_ref() {
                        Type::Opt(b) => b.as_ref(),
                        _ => unreachable!(),
                    };
                    let v = self.expr(&args[0].value);
                    let scalar_ty = self.mty(inner);
                    let flag = match v.present.clone() {
                        Some(f) => f,
                        None => Operand::Bool(!matches!(v.op, Operand::NullRef)),
                    };
                    let value = if matches!(v.op, Operand::NullRef) {
                        default_operand(scalar_ty)
                    } else {
                        v.op.clone()
                    };
                    let value = self.raw_value(value, inner);
                    self.emit(Inst::Call {
                        dst: None,
                        callee: Callee::Rt(RtFn::ListPushWide),
                        args: vec![ov.op.clone(), value, flag],
                    });
                    self.release_if_owned(v);
                    self.release_if_owned(ov);
                    V::unit()
                } else {
                    let v = self.expr(&args[0].value);
                    let op = if self.mty(el) == Ty::Ref {
                        self.own(v)
                    } else {
                        v.op
                    };
                    let raw = self.raw_value(op, el);
                    self.emit(Inst::Call {
                        dst: None,
                        callee: Callee::Rt(list_rt(el, RtFn::ListPush)),
                        args: vec![ov.op.clone(), raw],
                    });
                    self.release_if_owned(ov);
                    V::unit()
                }
            }
            (Type::Map(_), "has") => {
                let k = self.expr(&args[0].value);
                let t = self.new_temp(Ty::Bool);
                self.emit(Inst::Call {
                    dst: Some(t),
                    callee: Callee::Rt(RtFn::MapHas),
                    args: vec![ov.op.clone(), k.op.clone()],
                });
                self.release_if_owned(k);
                self.release_if_owned(ov);
                V::val(Operand::Local(t))
            }
            (Type::Map(_), "keys") => {
                let t = self.new_temp(Ty::Ref);
                self.emit(Inst::Call {
                    dst: Some(t),
                    callee: Callee::Rt(RtFn::MapKeys),
                    args: vec![ov.op.clone()],
                });
                self.release_if_owned(ov);
                self.owned(Operand::Local(t))
            }
            (Type::Bytes, "size") => {
                let t = self.new_temp(Ty::Int);
                self.emit(Inst::Call {
                    dst: Some(t),
                    callee: Callee::Rt(RtFn::ListLen),
                    args: vec![ov.op.clone()],
                });
                self.release_if_owned(ov);
                V::val(Operand::Local(t))
            }
            (Type::Bytes, "get") => {
                let i = self.expr(&args[0].value);
                let line = Operand::Int(self.line_of(e.span.start));
                let t = self.new_temp(Ty::Int);
                self.emit(Inst::Call {
                    dst: Some(t),
                    callee: Callee::Rt(RtFn::ListGet8),
                    args: vec![ov.op.clone(), i.op.clone(), line],
                });
                self.release_if_owned(i);
                self.release_if_owned(ov);
                V::val(Operand::Local(t))
            }
            (Type::Bytes, "set") => {
                let i = self.expr(&args[0].value);
                let v = self.expr(&args[1].value);
                let line = Operand::Int(self.line_of(e.span.start));
                self.emit(Inst::Call {
                    dst: None,
                    callee: Callee::Rt(RtFn::BytesSet),
                    args: vec![ov.op.clone(), i.op.clone(), v.op.clone(), line],
                });
                self.release_if_owned(v);
                self.release_if_owned(i);
                self.release_if_owned(ov);
                V::unit()
            }
            (Type::Builder, "push") => {
                let s = self.expr(&args[0].value);
                self.emit(Inst::Call {
                    dst: None,
                    callee: Callee::Rt(RtFn::BufferPush),
                    args: vec![ov.op.clone(), s.op.clone()],
                });
                self.release_if_owned(s);
                self.release_if_owned(ov);
                V::unit()
            }
            (Type::Builder, "build") => {
                let t = self.new_temp(Ty::Ref);
                self.emit(Inst::Call {
                    dst: Some(t),
                    callee: Callee::Rt(RtFn::BufferBuild),
                    args: vec![ov.op.clone()],
                });
                self.release_if_owned(ov);
                self.owned(Operand::Local(t))
            }
            (Type::Class(cn), m) => {
                let checked = self.checked;
                // `u.id(1)` resolved to one instance of a generic method
                // (ADR 0040 slice 1c): it is an ordinary method with `this`.
                if let Some(&idx) = checked.generic_calls.get(&e.id) {
                    let n = checked.fns[idx].params.len() - 1;
                    let vals = self.call_vals(e.id, args, Some(ov), n);
                    return self.emit_call(idx, vals);
                }
                let mi = checked.classes[checked.class_index[cn]].methods[m];
                let n = checked.fns[mi].params.len() - 1;
                let vals = self.call_vals(e.id, args, Some(ov), n);
                self.emit_call(mi, vals)
            }
            _ => unreachable!("the type checker rejects this"),
        }
    }

    /// `router.get("/users/:id", handler)`
    fn router_add(&mut self, obj: &Expr, name: &str, args: &[Arg]) -> V {
        let checked = self.checked;
        let ExprKind::Ident(handler) = &args[1].value.kind else {
            unreachable!("the type checker made sure the handler is a function name")
        };
        let idx = checked.fn_index[handler];
        let method = match name {
            "get" => "GET",
            "post" => "POST",
            "put" => "PUT",
            "patch" => "PATCH",
            "delete" => "DELETE",
            _ => unreachable!("the type checker checked the method"),
        };
        let router = self.expr(obj);
        let path = self.expr(&args[0].value);
        let m = Operand::Str(self.intern(method));
        let sig = self.std_sig(
            "kode_router_add",
            vec![Ty::Ref, Ty::Ref, Ty::Ref, Ty::Int],
            Ty::Unit,
        );
        self.emit(Inst::Call {
            dst: None,
            callee: Callee::Std(sig),
            args: vec![
                router.op.clone(),
                m,
                path.op.clone(),
                Operand::FuncAddr(idx),
            ],
        });
        self.release_if_owned(path);
        self.release_if_owned(router);
        V::unit()
    }

    /// `ClassName(field: value, ...)`
    /// The `present` flag a value gets in an optional-scalar field: the
    /// argument's own flag, `false` for `none`, and `true` for a plain value
    /// the checker widened (ADR 0041 §2).
    pub(crate) fn opt_field_flag(e: &Expr, v: &V) -> Operand {
        if let Some(p) = &v.present {
            return p.clone();
        }
        if matches!(e.kind, ExprKind::None) {
            return Operand::Int(0);
        }
        Operand::Int(1)
    }

    /// Byte offset of each field and the class's slot count. A field is one
    /// 8-byte slot, except an optional scalar: the value and its `present`
    /// flag are two slots (ADR 0041 §2).
    pub(crate) fn field_offsets(&self, ci: usize) -> (Vec<i32>, i32) {
        let fields = &self.checked.classes[ci].fields;
        let slots_total: i32 = fields
            .iter()
            .map(|f| {
                if kode_sema::types::is_opt_scalar(&f.ty).is_some() {
                    2
                } else {
                    1
                }
            })
            .sum();
        let base = Self::payload_base(slots_total);
        let mut at = base;
        let mut offsets = Vec::new();
        for f in fields {
            offsets.push(at);
            at += if kode_sema::types::is_opt_scalar(&f.ty).is_some() {
                16
            } else {
                8
            };
        }
        (offsets, slots_total)
    }

    /// Byte offset of the first field. Up to 64 slots the object is unchanged:
    /// a 40-byte header, one reference mask and one weak mask. Each further 64
    /// slots adds one reference and one weak mask word after the weak count.
    pub(crate) fn payload_base(slots: i32) -> i32 {
        let words = (slots as usize).max(1).div_ceil(64);
        40 + 16 * (words as i32 - 1)
    }

    /// Allocate an object with the scalable mask layout (ADR 0050). Word 0 is
    /// passed to `kode_obj_new_class`; later mask words are stored after the
    /// header, reference words first, exactly as `construct` does for classes.
    pub(crate) fn alloc_masked_object(
        &mut self,
        slots: i32,
        ref_words: &[i64],
        weak_words: &[i64],
        class_id: i64,
    ) -> LocalId {
        let words = (slots as usize).max(1).div_ceil(64);
        debug_assert!(ref_words.len() >= words && weak_words.len() >= words);
        let p = self.new_temp(Ty::Ref);
        self.emit(Inst::Call {
            dst: Some(p),
            callee: Callee::Rt(RtFn::ObjNewClass),
            args: vec![
                Operand::Int(slots as i64),
                Operand::Int(ref_words[0]),
                Operand::Int(class_id),
                Operand::Int(weak_words[0]),
            ],
        });
        for w in 1..words {
            self.emit(Inst::Store {
                base: Operand::Local(p),
                offset: 40 + 8 * (w as i32 - 1),
                value: Operand::Int(ref_words[w]),
            });
            self.emit(Inst::Store {
                base: Operand::Local(p),
                offset: 40 + 8 * ((words - 1) as i32) + 8 * (w as i32 - 1),
                value: Operand::Int(weak_words[w]),
            });
        }
        p
    }

    pub(crate) fn construct_cstruct(&mut self, e: &Expr, si: usize, args: &[Arg]) -> V {
        let checked = self.checked;
        let info = &checked.cstructs[si];
        let fields = info.fields.clone();
        let slots = checked.call_args[&e.id].clone();
        let mut ops: Vec<Operand> = Vec::new();
        for (i, _) in fields.iter().enumerate() {
            let ai = slots[i].expect("the type checker made sure every field is given");
            let arg = &args[ai].value;
            let v = self.expr(arg);
            ops.push(v.op);
            // C struct fields are not reference-counted Kode values.
        }
        let ty = Ty::CStruct(si);
        let dst = self.new_temp(ty);
        self.emit(Inst::Assign {
            dst,
            rv: Rvalue::CStruct(si, ops),
        });
        V::val(Operand::Local(dst))
    }

    pub(crate) fn construct(&mut self, e: &Expr, ci: usize, args: &[Arg]) -> V {
        let checked = self.checked;
        let fields = &checked.classes[ci].fields;
        let (offsets, slots_total) = self.field_offsets(ci);
        let base = Self::payload_base(slots_total);
        let words = (slots_total as usize).max(1).div_ceil(64);
        let mut ref_words = vec![0i64; words];
        let mut weak_words = vec![0i64; words];
        for (i, f) in fields.iter().enumerate() {
            let slot = ((offsets[i] - base) / 8) as usize;
            let bit = 1i64 << (slot % 64);
            if f.is_weak {
                weak_words[slot / 64] |= bit;
            } else if self.mty(&f.ty) == Ty::Ref && kode_sema::types::is_opt_scalar(&f.ty).is_none()
            {
                ref_words[slot / 64] |= bit;
            }
        }
        let p = self.new_temp(Ty::Ref);
        self.emit(Inst::Call {
            dst: Some(p),
            callee: Callee::Rt(RtFn::ObjNewClass),
            args: vec![
                Operand::Int(slots_total as i64),
                Operand::Int(ref_words[0]),
                Operand::Int(ci as i64),
                Operand::Int(weak_words[0]),
            ],
        });
        // Extra mask words live after the weak count; the runtime derives where
        // from the slot count in `kind`.
        #[allow(clippy::needless_range_loop)]
        for w in 1..words {
            self.emit(Inst::Store {
                base: Operand::Local(p),
                offset: 40 + 8 * (w as i32 - 1),
                value: Operand::Int(ref_words[w]),
            });
            self.emit(Inst::Store {
                base: Operand::Local(p),
                offset: 40 + 8 * ((words - 1) as i32) + 8 * (w as i32 - 1),
                value: Operand::Int(weak_words[w]),
            });
        }
        let obj = self.owned(Operand::Local(p));
        let slots = checked.call_args[&e.id].clone();
        for (i, f) in fields.iter().enumerate() {
            let arg = match slots[i] {
                Some(ai) => &args[ai].value,
                None => f
                    .default
                    .as_ref()
                    .expect("the type checker made sure a default exists"),
            };
            let v = self.expr(arg);
            if let Some(scalar) = kode_sema::types::is_opt_scalar(&f.ty) {
                let st = self.mty(&scalar);
                self.emit(Inst::Store {
                    base: Operand::Local(p),
                    offset: offsets[i],
                    value: Lowerer::opt_value(&v.op, st),
                });
                let flag = Self::opt_field_flag(arg, &v);
                self.emit(Inst::Store {
                    base: Operand::Local(p),
                    offset: offsets[i] + 8,
                    value: flag,
                });
                continue;
            }
            if f.is_weak {
                let op = self.expr(arg);
                let value = if matches!(op.op, Operand::NullRef) {
                    Operand::NullRef
                } else {
                    op.op.clone()
                };
                self.emit(Inst::Call {
                    dst: None,
                    callee: Callee::Rt(RtFn::WeakSet),
                    args: vec![Operand::Local(p), Operand::Int(offsets[i] as i64), value],
                });
                self.release_if_owned(op);
                continue;
            }
            let op = if self.mty(&f.ty) == Ty::Ref {
                self.own(v)
            } else {
                v.op
            };
            self.emit(Inst::Store {
                base: Operand::Local(p),
                offset: offsets[i],
                value: op,
            });
        }
        obj
    }

    pub(crate) fn construct_enum(&mut self, e: &Expr, ei: usize, vi: usize, args: &[Arg]) -> V {
        let checked = self.checked;
        let fields = checked.enums[ei].fields[vi].clone();
        let base = Self::payload_base(fields.len() as i32);
        let words = fields.len().max(1).div_ceil(64);
        let mut ref_words = vec![0i64; words];
        for (i, (_, t)) in fields.iter().enumerate() {
            if mir_ty(checked, t) == Ty::Ref {
                ref_words[i / 64] |= 1i64 << (i % 64);
            }
        }
        let p = self.new_temp(Ty::Ref);
        self.emit(Inst::Call {
            dst: Some(p),
            callee: Callee::Rt(RtFn::ObjNewClass),
            args: vec![
                Operand::Int(fields.len() as i64),
                Operand::Int(ref_words[0]),
                Operand::Int(vi as i64),
                Operand::Int(0),
            ],
        });
        #[allow(clippy::needless_range_loop)]
        for w in 1..words {
            self.emit(Inst::Store {
                base: Operand::Local(p),
                offset: 40 + 8 * (w as i32 - 1),
                value: Operand::Int(ref_words[w]),
            });
        }
        let obj = self.owned(Operand::Local(p));
        let slots = checked.call_args[&e.id].clone();
        for (i, (_, ty)) in fields.iter().enumerate() {
            let ai = slots[i].expect("the type checker made sure every field is given");
            let v = self.expr(&args[ai].value);
            let op = if mir_ty(checked, ty) == Ty::Ref {
                self.own(v)
            } else {
                v.op
            };
            self.emit(Inst::Store {
                base: Operand::Local(p),
                offset: base + 8 * i as i32,
                value: op,
            });
        }
        obj
    }

    /// `expr catch err { ... }`
    pub(crate) fn catch_expr(&mut self, inner: &Expr, var: &str, block: &[Stmt]) -> V {
        let inner_ty = self.expr_type(inner).clone();
        let opt_scalar = kode_sema::types::is_opt_scalar(&inner_ty);
        let ty = self.ety(inner);
        let scalar_ty = opt_scalar.as_ref().map(|s| self.mty(s));
        let res = if opt_scalar.is_none() {
            (ty != Ty::Unit).then(|| self.new_temp(ty))
        } else {
            None
        };
        let res_opt = scalar_ty.map(|st| (self.new_temp(st), self.new_temp(Ty::Bool)));
        let handler = self.new_block();
        let join = self.new_block();

        self.push_handler(handler);
        let v = self.expr(inner);
        self.handlers.pop();
        if let Some((rv, rf)) = res_opt {
            self.store_opt(rv, rf, scalar_ty.unwrap(), v);
        } else {
            match res {
                Some(r) => {
                    let op = if ty == Ty::Ref { self.own(v) } else { v.op };
                    self.emit(Inst::Assign {
                        dst: r,
                        rv: Rvalue::Use(op),
                    });
                }
                None => self.release_if_owned(v),
            }
        }
        self.term(Terminator::Goto(join));

        self.switch(handler);
        self.push_scope();
        let ev = self.declare_var(var, Ty::Ref);
        self.emit(Inst::Release(Operand::Local(ev)));
        self.emit(Inst::Call {
            dst: Some(ev),
            callee: Callee::Rt(RtFn::ErrTake),
            args: vec![],
        });
        let n = block.len();
        for (i, s) in block.iter().enumerate() {
            if i + 1 == n {
                if let (Stmt::Expr(x), Some((rv, rf))) = (s, res_opt) {
                    let v = self.expr(x);
                    self.store_opt(rv, rf, scalar_ty.unwrap(), v);
                    continue;
                }
                if let (Stmt::Expr(x), Some(dst)) = (s, res) {
                    let v = self.expr(x);
                    let op = if ty == Ty::Ref { self.own(v) } else { v.op };
                    self.emit(Inst::Assign {
                        dst,
                        rv: Rvalue::Use(op),
                    });
                    continue;
                }
            }
            self.stmt(s);
        }
        self.pop_scope();
        self.term(Terminator::Goto(join));
        self.switch(join);
        if let Some((rv, rf)) = res_opt {
            V::opt(Operand::Local(rv), Operand::Local(rf))
        } else {
            match res {
                Some(r) if ty == Ty::Ref => self.owned(Operand::Local(r)),
                Some(r) => V::val(Operand::Local(r)),
                None => V::unit(),
            }
        }
    }
}
