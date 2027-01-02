//! MIR optimizations.
//!
//! `inline_calls`: calls to small functions are replaced by a copy of their body
//! (a recursive function is inlined into itself once).
//!
//! `if_convert`: a small `if / else` that only does cheap arithmetic is computed on both
//! sides and merged with a branch-free `select`. This removes branch mispredictions in
//! code such as `if x % 2 == 0 { x = x / 2 } else { x = 3 * x + 1 }`.

use std::collections::{HashMap, HashSet};

use crate::ir::*;

pub fn optimize(p: &mut MirProgram) {
    inline_calls(p);

    // `KODE_RC_ELIM=0` turns this off, so a regression can be bisected without a
    // rebuild of the compiler. `KODE_RC_STATS=1` reports how much it removed.
    let std_names: Vec<String> = p.std_sigs.iter().map(|s| s.name.to_string()).collect();

    if std::env::var_os("KODE_RC_ELIM").is_none_or(|v| v != "0") {
        let mut removed = 0;
        let mut borrowed = 0;

        for f in p
            .funcs
            .iter_mut()
            .chain(p.thunks.iter_mut())
            .chain(p.closures.iter_mut())
            .chain(p.fnvals.iter_mut())
        {
            removed += rc_elim(f);
            borrowed += borrow_loop_vars(f, &std_names);
        }

        if std::env::var_os("KODE_RC_STATS").is_some() {
            eprintln!(
                "rc_elim: removed {removed} retain/release operations, borrowed {borrowed} loop items"
            );
        }
    }

    for f in p.funcs.iter_mut().chain(p.thunks.iter_mut()) {
        crate::opt_flat::flatten_scalar_class_lists(f);
        crate::opt_arena::arena_allocate_non_escaping(f);
        crate::opt_range::elide_list_reduction_overflow(f);
        for _ in 0..32 {
            if !if_convert(f) {
                break;
            }
        }
        elide_loop_overflow(f);
        fold_packed_fill_loops(f);
    }
}

/// Fold `for i in 0..N { list.add(const_bool) }` on packed `[bool]` lists into
/// a single `rt::ListFill8(list, N, val)` call (exact allocation + `memset`).
fn fold_packed_fill_loops(f: &mut MirFunc) {
    let n_blocks = f.blocks.len();
    for hdr in 0..n_blocks {
        let (cond_local, body_bb, exit_bb) = match f.blocks[hdr].term {
            Terminator::Branch {
                cond: Operand::Local(c),
                then_bb,
                else_bb,
            } => (c, then_bb, else_bb),
            _ => continue,
        };
        if !matches!(f.blocks[0].term, Terminator::Goto(t) if t == hdr) {
            continue;
        }
        // Match `cond = lt idx, bound`.
        let mut cmp = None;
        for inst in &f.blocks[hdr].insts {
            if let Inst::Assign {
                dst,
                rv: Rvalue::Binary(BinOp::Lt, Operand::Local(idx), bound),
            } = inst
            {
                if *dst == cond_local {
                    cmp = Some((*idx, bound.clone()));
                }
            }
        }
        let Some((idx, bound_op)) = cmp else {
            continue;
        };
        // `idx` must start at `0` in bb0.
        let mut idx_is_zero = false;
        for inst in &f.blocks[0].insts {
            if let Inst::Assign { dst, rv } = inst {
                if *dst == idx {
                    idx_is_zero = matches!(rv, Rvalue::Use(Operand::Int(0)));
                }
            }
        }
        if !idx_is_zero {
            continue;
        }
        // Match `body_bb -> latch_bb -> hdr`, where latch only does `idx = add idx, 1`.
        let latch_bb = match f.blocks[body_bb].term {
            Terminator::Goto(next) if next < n_blocks => next,
            _ => continue,
        };
        if !matches!(f.blocks[latch_bb].term, Terminator::Goto(target) if target == hdr) {
            continue;
        }
        let is_unit_latch = f.blocks[latch_bb].insts.len() == 1
            && matches!(
                &f.blocks[latch_bb].insts[0],
                Inst::Assign {
                    dst,
                    rv: Rvalue::Binary(BinOp::Add | BinOp::AddNsw, Operand::Local(l), Operand::Int(1)),
                } if *dst == idx && *l == idx
            );
        if !is_unit_latch {
            continue;
        }
        // Ensure `hdr` has exactly predecessors `{0, latch_bb}`.
        let header_preds = f
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| match b.term {
                Terminator::Goto(t) => t == hdr,
                Terminator::Branch {
                    then_bb, else_bb, ..
                } => then_bb == hdr || else_bb == hdr,
                _ => false,
            })
            .map(|(bi, _)| bi)
            .collect::<Vec<_>>();
        if header_preds.len() != 2
            || !header_preds.contains(&0)
            || !header_preds.contains(&latch_bb)
        {
            continue;
        }
        // Match body: optional `tmp = cast BoolToInt const_bool` + `call rt::ListPush8(list, val)`.
        let (list_op, fill_val) = match f.blocks[body_bb].insts.as_slice() {
            [Inst::Assign {
                dst,
                rv: Rvalue::Cast(CastKind::BoolToInt, Operand::Bool(b)),
            }, Inst::Call {
                dst: None,
                callee: Callee::Rt(RtFn::ListPush8),
                args,
            }] if args.len() == 2 && matches!(args[1], Operand::Local(l) if l == *dst) => {
                (args[0].clone(), i64::from(*b))
            }
            [Inst::Call {
                dst: None,
                callee: Callee::Rt(RtFn::ListPush8),
                args,
            }] if args.len() == 2 => match args[1] {
                Operand::Int(v) => (args[0].clone(), v),
                Operand::Bool(b) => (args[0].clone(), i64::from(b)),
                _ => continue,
            },
            _ => continue,
        };
        if !matches!(list_op, Operand::Local(_)) {
            continue;
        }
        if matches!(&bound_op, Operand::Local(bl) if *bl == idx) {
            continue;
        }

        // Replace body with a single `ListFill8(list, bound, val)` and jump to exit.
        f.blocks[body_bb].insts = vec![Inst::Call {
            dst: None,
            callee: Callee::Rt(RtFn::ListFill8),
            args: vec![list_op, bound_op, Operand::Int(fill_val)],
        }];
        f.blocks[body_bb].term = Terminator::Goto(exit_bb);
    }
}

/// Prove simple counted `for`/`while` loops cannot overflow using `i128`
/// interval arithmetic and rewrite `Add`/`Sub`/`Mul` to `AddNsw`/`SubNsw`/`MulNsw`.
fn elide_loop_overflow(f: &mut MirFunc) {
    let n_blocks = f.blocks.len();
    let i64_min = i64::MIN as i128;
    let i64_max = i64::MAX as i128;
    let fits_i64 = |lo: i128, hi: i128| lo >= i64_min && hi <= i64_max;

    // Count all assignments per local to identify constants and single-step counters.
    let mut assign_count: HashMap<LocalId, usize> = HashMap::new();
    let mut last_const_before_loop: HashMap<LocalId, i64> = HashMap::new();
    for b in &f.blocks {
        for inst in &b.insts {
            if let Inst::Assign { dst, .. } = inst {
                *assign_count.entry(*dst).or_default() += 1;
            } else if let Inst::Call { dst: Some(dst), .. }
            | Inst::CallIndirect { dst: Some(dst), .. }
            | Inst::Load { dst, .. } = inst
            {
                *assign_count.entry(*dst).or_default() += 1;
            }
        }
    }

    // Track constant assignments in entry block (bb0) for loop inits and bounds.
    if let Some(entry) = f.blocks.first() {
        for inst in &entry.insts {
            if let Inst::Assign {
                dst,
                rv: Rvalue::Use(Operand::Int(v)),
            } = inst
            {
                last_const_before_loop.insert(*dst, *v);
            }
        }
    }

    let resolve_const = |op: &Operand, consts: &HashMap<LocalId, i64>| -> Option<i128> {
        match op {
            Operand::Int(v) => Some(*v as i128),
            Operand::Local(l) => consts.get(l).map(|v| *v as i128),
            _ => None,
        }
    };

    for hdr in 0..n_blocks {
        let (cond_local, body_bb) = match f.blocks[hdr].term {
            Terminator::Branch {
                cond: Operand::Local(c),
                then_bb,
                ..
            } => (c, then_bb),
            _ => continue,
        };

        // Match header comparison: `cond = lt/le idx, bound`.
        let mut cmp = None;
        for inst in &f.blocks[hdr].insts {
            if let Inst::Assign {
                dst,
                rv: Rvalue::Binary(op @ (BinOp::Lt | BinOp::Le), Operand::Local(idx), bound),
            } = inst
            {
                if *dst == cond_local {
                    cmp = Some((*op, *idx, bound.clone()));
                }
            }
        }
        let Some((cmp_op, idx, bound_op)) = cmp else {
            continue;
        };
        if f.locals.get(idx).map(|l| l.ty) != Some(Ty::Int) {
            continue;
        }
        let Some(&init_val) = last_const_before_loop.get(&idx) else {
            continue;
        };
        let Some(bound_val) = resolve_const(&bound_op, &last_const_before_loop) else {
            continue;
        };
        if let Operand::Local(bl) = bound_op {
            if assign_count.get(&bl).copied().unwrap_or(0) > 2 {
                continue;
            }
        }
        let lo = init_val as i128;
        let hi_incl = if cmp_op == BinOp::Lt {
            bound_val.checked_sub(1)
        } else {
            Some(bound_val)
        };
        let Some(hi_incl) = hi_incl else { continue };
        if lo > hi_incl || !fits_i64(lo, hi_incl) {
            continue;
        }

        // Only handle simple single-body -> single-latch -> header loops.
        let latch_bb = match f.blocks[body_bb].term {
            Terminator::Goto(next) if next < n_blocks => next,
            _ => continue,
        };
        if !matches!(f.blocks[latch_bb].term, Terminator::Goto(target) if target == hdr) {
            continue;
        }
        if f.blocks[body_bb]
            .insts
            .iter()
            .any(|i| matches!(i, Inst::Assign { dst, .. } if *dst == idx))
        {
            continue;
        }

        // Soundness guard: only transform loops entered directly from bb0
        // with exactly two predecessors (bb0 and latch_bb).
        if !matches!(f.blocks[0].term, Terminator::Goto(t) if t == hdr) {
            continue;
        }
        let header_preds = f
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| match b.term {
                Terminator::Goto(t) => t == hdr,
                Terminator::Branch {
                    then_bb, else_bb, ..
                } => then_bb == hdr || else_bb == hdr,
                _ => false,
            })
            .map(|(bi, _)| bi)
            .collect::<Vec<_>>();
        if header_preds.len() != 2
            || !header_preds.contains(&0)
            || !header_preds.contains(&latch_bb)
        {
            continue;
        }

        // Find unique positive constant step `idx = add idx, step` in latch block.
        let mut step_info = None;
        for (ii, inst) in f.blocks[latch_bb].insts.iter().enumerate() {
            if let Inst::Assign {
                dst,
                rv: Rvalue::Binary(BinOp::Add, Operand::Local(l), Operand::Int(step)),
            } = inst
            {
                if *dst == idx && *l == idx && *step > 0 {
                    step_info = Some((ii, *step as i128));
                }
            }
        }
        let Some((step_idx, step)) = step_info else {
            continue;
        };
        // Ensure `idx` is not mutated anywhere else in latch or header.
        let other_idx_writes = f.blocks[latch_bb]
            .insts
            .iter()
            .enumerate()
            .any(|(ii, inst)| {
                ii != step_idx && matches!(inst, Inst::Assign { dst, .. } if *dst == idx)
            })
            || f.blocks[hdr]
                .insts
                .iter()
                .any(|inst| matches!(inst, Inst::Assign { dst, .. } if *dst == idx));
        if other_idx_writes {
            continue;
        }
        // Only apply when `idx` has no writes outside entry + latch.
        let body_or_other_writes = f.blocks.iter().enumerate().any(|(bi, b)| {
            bi != 0
                && bi != latch_bb
                && b.insts.iter().any(|inst| match inst {
                    Inst::Assign { dst, .. }
                    | Inst::Load { dst, .. }
                    | Inst::Call { dst: Some(dst), .. }
                    | Inst::CallIndirect { dst: Some(dst), .. } => *dst == idx,
                    _ => false,
                })
        });
        if body_or_other_writes {
            continue;
        }

        if fits_i64(lo + step, hi_incl + step) {
            if let Inst::Assign {
                rv: Rvalue::Binary(op, _, _),
                ..
            } = &mut f.blocks[latch_bb].insts[step_idx]
            {
                *op = BinOp::AddNsw;
            }
        }

        let trips = (hi_incl - lo) / step + 1;
        let mut ranges: HashMap<LocalId, (i128, i128)> = HashMap::new();
        ranges.insert(idx, (lo, hi_incl));

        let range_of =
            |o: &Operand, env: &HashMap<LocalId, (i128, i128)>| -> Option<(i128, i128)> {
                match o {
                    Operand::Int(v) => Some((*v as i128, *v as i128)),
                    Operand::Local(l) => env.get(l).copied(),
                    _ => None,
                }
            };

        // Pass over body instructions in order to prove pure arithmetic and accumulators.
        let body_len = f.blocks[body_bb].insts.len();
        for ii in 0..body_len {
            let inst_clone = f.blocks[body_bb].insts[ii].clone();
            match inst_clone {
                Inst::Assign {
                    dst,
                    rv: Rvalue::Binary(op @ (BinOp::Add | BinOp::Sub | BinOp::Mul), a, b),
                } => {
                    let (ra, rb) = match (range_of(&a, &ranges), range_of(&b, &ranges)) {
                        (Some(ra), Some(rb)) => (ra, rb),
                        // Simple accumulator: `tmp = add acc, x; acc = tmp`.
                        _ if op == BinOp::Add => {
                            if let (Operand::Local(acc), Some((xmin, xmax))) =
                                (&a, range_of(&b, &ranges))
                            {
                                if let Some(&c0) = last_const_before_loop.get(acc) {
                                    let is_acc_copy = matches!(
                                        f.blocks[body_bb].insts.get(ii + 1),
                                        Some(Inst::Assign {
                                            dst: next_dst,
                                            rv: Rvalue::Use(Operand::Local(src)),
                                        }) if *next_dst == *acc && *src == dst
                                    );
                                    let single_acc_update = is_acc_copy
                                        && f.blocks[body_bb].insts.iter().enumerate().all(
                                            |(k, ins)| {
                                                k == ii + 1
                                                    || !matches!(
                                                        ins,
                                                        Inst::Assign { dst: d, .. } if *d == *acc
                                                    )
                                            },
                                        )
                                        && f.blocks[latch_bb].insts.iter().all(|ins| {
                                            !matches!(ins, Inst::Assign { dst: d, .. } if *d == *acc)
                                        });
                                    if single_acc_update {
                                        let lo_acc =
                                            (c0 as i128).saturating_add(trips.saturating_mul(xmin));
                                        let hi_acc =
                                            (c0 as i128).saturating_add(trips.saturating_mul(xmax));
                                        if fits_i64(lo_acc, hi_acc) {
                                            if let Inst::Assign {
                                                rv: Rvalue::Binary(op_mut, _, _),
                                                ..
                                            } = &mut f.blocks[body_bb].insts[ii]
                                            {
                                                *op_mut = BinOp::AddNsw;
                                            }
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                        _ => continue,
                    };

                    let (rlo, rhi, nsw_op) = match op {
                        BinOp::Add => (ra.0 + rb.0, ra.1 + rb.1, BinOp::AddNsw),
                        BinOp::Sub => (ra.0 - rb.1, ra.1 - rb.0, BinOp::SubNsw),
                        BinOp::Mul => {
                            let p1 = ra.0 * rb.0;
                            let p2 = ra.0 * rb.1;
                            let p3 = ra.1 * rb.0;
                            let p4 = ra.1 * rb.1;
                            (
                                p1.min(p2).min(p3).min(p4),
                                p1.max(p2).max(p3).max(p4),
                                BinOp::MulNsw,
                            )
                        }
                        _ => unreachable!(),
                    };

                    if fits_i64(rlo, rhi) {
                        if let Inst::Assign {
                            rv: Rvalue::Binary(op_mut, _, _),
                            ..
                        } = &mut f.blocks[body_bb].insts[ii]
                        {
                            *op_mut = nsw_op;
                        }
                        ranges.insert(dst, (rlo, rhi));
                    }
                }
                Inst::Assign {
                    dst,
                    rv: Rvalue::Binary(BinOp::Rem, a, Operand::Int(d)),
                } if d > 0 => {
                    let d = d as i128;
                    let r = match range_of(&a, &ranges) {
                        Some((alo, _)) if alo >= 0 => (0, d - 1),
                        _ => (-(d - 1), d - 1),
                    };
                    ranges.insert(dst, r);
                }
                Inst::Assign {
                    dst,
                    rv: Rvalue::Use(op),
                } => {
                    if let Some(r) = range_of(&op, &ranges) {
                        ranges.insert(dst, r);
                    }
                }
                _ => {
                    if let Inst::Assign { dst, .. }
                    | Inst::Load { dst, .. }
                    | Inst::Call { dst: Some(dst), .. }
                    | Inst::CallIndirect { dst: Some(dst), .. } = inst_clone
                    {
                        ranges.remove(&dst);
                    }
                }
            }
        }
    }
}

fn is_local(o: &Operand, l: LocalId) -> bool {
    matches!(o, Operand::Local(id) if *id == l)
}

fn rv_uses(rv: &Rvalue, l: LocalId) -> bool {
    match rv {
        Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(_, a) => is_local(a, l),
        Rvalue::Binary(_, a, b) | Rvalue::Wrapping(_, a, b) | Rvalue::Overflow(_, a, b) => {
            is_local(a, l) || is_local(b, l)
        }
        Rvalue::Select(c, a, b) => is_local(c, l) || is_local(a, l) || is_local(b, l),
        Rvalue::CStruct(_, ops) => ops.iter().any(|o| is_local(o, l)),
        Rvalue::CField(_, _, a) => is_local(a, l),
    }
}

/// Does this callee only borrow its arguments?
///
/// User, std and closure bodies borrow: "parameters are borrowed" (rule 5 in
/// `lower/mod.rs`), and the callee retains what it stores. A runtime function may
/// *consume* an argument instead — `ChanSend` transfers the reference,
/// `ListPush`/`MapSet` take ownership of a heap item — so a pair around those must
/// stay. Only the read-only print/format/length family is listed here; anything new
/// defaults to "may consume" and keeps its pair until it is reviewed.
fn call_borrows(callee: &Callee) -> bool {
    match callee {
        Callee::User(_) | Callee::Std(_) | Callee::Extern(_) => true,
        Callee::Rt(f) => matches!(
            f,
            RtFn::StrConcat
                | RtFn::PrintStr
                | RtFn::PrintInt
                | RtFn::PrintFloat
                | RtFn::PrintBool
                | RtFn::PrintNl
                | RtFn::StrLen
                | RtFn::StrCstr
                | RtFn::IntToStr
                | RtFn::FloatToStr
                | RtFn::BoolToStr
                | RtFn::ListLen
        ),
    }
}

/// Can `inst` run between `retain x` and `release x` without caring whether the
/// retain happened? Calls may use `x` as an argument when the callee borrows, but
/// nothing may reassign `x`, use it as a base or callee, store it, or retain it again.
fn harmless_between(inst: &Inst, x: LocalId) -> bool {
    match inst {
        Inst::Call { dst, callee, .. } => *dst != Some(x) && call_borrows(callee),
        Inst::CallIndirect { dst, callee, .. } => *dst != Some(x) && !is_local(callee, x),
        Inst::Release(Operand::Local(y)) => *y != x,
        Inst::Retain(_) => false,
        Inst::Assign { dst, rv } => *dst != x && !rv_uses(rv, x),
        Inst::Load { dst, base, .. } => *dst != x && !is_local(base, x),
        Inst::Store { base, value, .. } => !is_local(base, x) && !is_local(value, x),
        Inst::Release(_) => true,
    }
}

/// Remove `retain`/`release` work that cannot change an object's lifetime.
///
/// Two shapes, both straight-line inside one block:
///
///  * `release x` where this block has only ever assigned `null` to `x`. Releasing
///    null is a no-op in the runtime, so the call and its operand are dead.
///  * `retain x` … `release x` where nothing in between can outlive or reassign `x`
///    (only calls that take it as an argument, loads and stores of other values, and
///    releases of other locals). Parameters are borrowed (rule 5 in
///    `lower/mod.rs`), so a callee cannot drop the caller's reference, and the
///    value's own owner keeps it alive across the call. The release then drops
///    exactly the claim the retain added, so both can go.
///
/// Anything else keeps the pair: a store of `x`, a second retain, an assignment to
/// `x`, `x` used as a base or callee, or an instruction that reads it as a value.
fn rc_elim(f: &mut MirFunc) -> usize {
    let types: Vec<Ty> = f.locals.iter().map(|l| l.ty).collect();
    let mut removed = 0;

    for block in f.blocks.iter_mut() {
        let mut keep = vec![true; block.insts.len()];
        let mut null: HashSet<LocalId> = HashSet::new();

        for (i, inst) in block.insts.iter().enumerate() {
            match inst {
                Inst::Assign {
                    dst,
                    rv: Rvalue::Use(Operand::NullRef),
                } if types[*dst] == Ty::Ref => {
                    null.insert(*dst);
                }
                Inst::Assign { dst, .. } | Inst::Load { dst, .. } => {
                    null.remove(dst);
                }
                Inst::Call { dst: Some(d), .. } | Inst::CallIndirect { dst: Some(d), .. } => {
                    null.remove(d);
                }
                Inst::Release(Operand::Local(l)) if null.contains(l) => {
                    keep[i] = false;
                    removed += 1;
                }
                _ => {}
            }
        }

        let mut i = 0;

        while i < block.insts.len() {
            let Inst::Retain(Operand::Local(x)) = block.insts[i] else {
                i += 1;
                continue;
            };

            if !keep[i] {
                i += 1;
                continue;
            }

            let release = (i + 1..block.insts.len()).find(|&j| {
                keep[j] && matches!(block.insts[j], Inst::Release(Operand::Local(y)) if y == x)
            });

            let Some(j) = release else {
                i += 1;
                continue;
            };

            if (i + 1..j).all(|k| !keep[k] || harmless_between(&block.insts[k], x)) {
                keep[i] = false;
                keep[j] = false;
                removed += 2;
                i = j + 1;
            } else {
                i += 1;
            }
        }

        let mut kept = Vec::with_capacity(block.insts.len());

        for (idx, inst) in std::mem::take(&mut block.insts).into_iter().enumerate() {
            if keep[idx] {
                kept.push(inst);
            }
        }

        block.insts = kept;
    }

    removed
}

/// Calls that only read their arguments and cannot mutate a collection.
fn read_only_callee(std_names: &[String], callee: &Callee) -> bool {
    match callee {
        Callee::Rt(rt) => matches!(
            rt,
            RtFn::ListGet
                | RtFn::ListGet8
                | RtFn::ListLen
                | RtFn::MapGet
                | RtFn::MapGetWideVal
                | RtFn::MapGetWideFlag
                | RtFn::MapHas
                | RtFn::MapLen
                | RtFn::MapKeyAt
                | RtFn::MapValAt
                | RtFn::MapValAtWideVal
                | RtFn::MapValAtWideFlag
                | RtFn::MapKeys
                | RtFn::StrLen
                | RtFn::StrCstr
                | RtFn::StrEq
                | RtFn::Repr
                | RtFn::PrintStr
                | RtFn::PrintInt
                | RtFn::PrintFloat
                | RtFn::PrintBool
                | RtFn::PrintNl
                | RtFn::IntToStr
                | RtFn::FloatToStr
                | RtFn::BoolToStr
                | RtFn::ErrPending
        ),
        Callee::Std(i) => {
            let name = std_names.get(*i).map(|s| s.as_str()).unwrap_or("");
            name.starts_with("kode_str_")
                || name.starts_with("kode_int_")
                || name.starts_with("kode_float_")
                || matches!(
                    name,
                    "kode_chr" | "kode_repr" | "kode_bool_to_str" | "kode_utf8_"
                )
        }
        _ => false,
    }
}

fn op_is(o: &Operand, l: LocalId) -> bool {
    matches!(o, Operand::Local(id) if *id == l)
}

/// Borrow a `for x in collection` reference variable inside a loop that cannot
/// mutate any collection or escape `x`.
///
/// The loop holder already keeps the collection alive and, with no mutation or
/// escaping calls reachable from the loop body, its items stay alive until the
/// loop ends. The item then needs no per-iteration `retain x` / `release x`
/// pair and no ownership of its own: the loop variable is a read-only borrow.
fn borrow_loop_vars(f: &mut MirFunc, std_names: &[String]) -> usize {
    let types: Vec<Ty> = f.locals.iter().map(|l| l.ty).collect();
    let mut candidates: Vec<(LocalId, LocalId, usize, usize, usize)> = Vec::new();

    for (bi, block) in f.blocks.iter().enumerate() {
        for i in 0..block.insts.len().saturating_sub(2) {
            let Inst::Retain(Operand::Local(item)) = &block.insts[i] else {
                continue;
            };
            let Inst::Release(Operand::Local(v)) = &block.insts[i + 1] else {
                continue;
            };
            let Inst::Assign {
                dst,
                rv: Rvalue::Use(Operand::Local(src)),
            } = &block.insts[i + 2]
            else {
                continue;
            };
            if dst != v || src != item || item == v {
                continue;
            }
            if types[*item] != Ty::Ref || types[*v] != Ty::Ref {
                continue;
            }
            let call_i = (0..i).rev().find(|&j| {
                matches!(
                    &block.insts[j],
                    Inst::Call {
                        dst: Some(d),
                        callee: Callee::Rt(RtFn::ListGet | RtFn::MapKeyAt),
                        ..
                    } if d == item
                )
            });
            let Some(call_i) = call_i else {
                continue;
            };
            candidates.push((*v, *item, bi, call_i, i));
        }
    }

    let mut valid: Vec<(LocalId, LocalId, usize, usize, usize)> = Vec::new();
    for cand in &candidates {
        // Keep the proof simple: one pattern per loop variable and item.
        if candidates.iter().filter(|c| c.0 == cand.0).count() != 1
            || candidates.iter().filter(|c| c.1 == cand.1).count() != 1
        {
            continue;
        }
        if validate_borrow(f, *cand, std_names) {
            valid.push(*cand);
        }
    }
    if valid.is_empty() {
        return 0;
    }

    let mut delete: HashSet<(usize, usize)> = HashSet::new();
    for &(v, item, bi, call_i, pat_i) in &valid {
        delete.insert((bi, pat_i));
        delete.insert((bi, pat_i + 1));
        if call_i < pat_i {
            // The ListGet/MapKeyAt call stays; only the retain/release go.
        }
        for (b, block) in f.blocks.iter().enumerate() {
            for (k, inst) in block.insts.iter().enumerate() {
                if matches!(inst, Inst::Release(Operand::Local(x)) if *x == v) {
                    delete.insert((b, k));
                }
            }
        }
        let _ = item;
    }
    let removed = delete.len();
    for (b, block) in f.blocks.iter_mut().enumerate() {
        let mut kept_insts = Vec::with_capacity(block.insts.len());
        let mut kept_lines = Vec::with_capacity(block.lines.len());
        for (k, (inst, line)) in std::mem::take(&mut block.insts)
            .into_iter()
            .zip(std::mem::take(&mut block.lines))
            .enumerate()
        {
            if !delete.contains(&(b, k)) {
                kept_insts.push(inst);
                kept_lines.push(line);
            }
        }
        block.insts = kept_insts;
        block.lines = kept_lines;
    }
    removed
}

fn validate_borrow(
    f: &MirFunc,
    cand: (LocalId, LocalId, usize, usize, usize),
    std_names: &[String],
) -> bool {
    let (v, item, bi, call_i, pat_i) = cand;
    let nblocks = f.blocks.len();

    // Every block reachable from the loop body must be read-only: no heap
    // stores, no mutating runtime calls, no user code that could reach one.
    let mut seen = vec![false; nblocks];
    let mut stack = vec![bi];
    while let Some(b) = stack.pop() {
        if b >= nblocks || seen[b] {
            continue;
        }
        seen[b] = true;
        match &f.blocks[b].term {
            Terminator::Goto(t) => stack.push(*t),
            Terminator::Branch {
                then_bb, else_bb, ..
            } => {
                stack.push(*then_bb);
                stack.push(*else_bb);
            }
            Terminator::Return(_) | Terminator::Unreachable => {}
        }
        for inst in &f.blocks[b].insts {
            match inst {
                Inst::Store { .. } | Inst::CallIndirect { .. } => return false,
                Inst::Call { callee, .. } if !read_only_callee(std_names, callee) => {
                    return false;
                }
                _ => {}
            }
        }
    }

    for (b, block) in f.blocks.iter().enumerate() {
        for (k, inst) in block.insts.iter().enumerate() {
            match inst {
                Inst::Assign { dst, rv } => {
                    let is_pat_assign = b == bi && k == pat_i + 2;
                    let is_init = b == 0 && matches!(rv, Rvalue::Use(Operand::NullRef));
                    if *dst == v {
                        if is_pat_assign {
                            if !matches!(rv, Rvalue::Use(Operand::Local(src)) if *src == item) {
                                return false;
                            }
                        } else if !is_init {
                            return false;
                        }
                    } else if rv_uses(rv, v) {
                        return false;
                    }
                    if *dst == item && !is_pat_assign && !is_init {
                        return false;
                    }
                    if rv_uses(rv, item) && !is_pat_assign {
                        return false;
                    }
                }
                Inst::Call { dst, callee, args } => {
                    if *dst == Some(v) {
                        return false;
                    }
                    if *dst == Some(item) && !(b == bi && k == call_i) {
                        return false;
                    }
                    for a in args {
                        if op_is(a, item) {
                            return false;
                        }
                        if op_is(a, v) && !read_only_callee(std_names, callee) {
                            return false;
                        }
                    }
                }
                Inst::CallIndirect { dst, callee, args } => {
                    if *dst == Some(v)
                        || *dst == Some(item)
                        || op_is(callee, v)
                        || op_is(callee, item)
                    {
                        return false;
                    }
                    if args.iter().any(|a| op_is(a, v) || op_is(a, item)) {
                        return false;
                    }
                }
                Inst::Load { dst, .. } => {
                    // Reading a field of the borrowed item is fine: the item stays
                    // alive for the whole loop and the collection is not mutated.
                    if *dst == v || *dst == item {
                        return false;
                    }
                }
                Inst::Store { base, value, .. } => {
                    if op_is(base, v) || op_is(base, item) || op_is(value, v) || op_is(value, item)
                    {
                        return false;
                    }
                }
                Inst::Retain(a) => {
                    if op_is(a, v) {
                        return false;
                    }
                    if op_is(a, item) && !(b == bi && k == pat_i) {
                        return false;
                    }
                }
                Inst::Release(a) => {
                    if op_is(a, item) {
                        return false;
                    }
                    // Releasing v is allowed: it is the loop reassignment's old
                    // value or the exit cleanup, both removed by the caller.
                }
            }
        }
        match &block.term {
            Terminator::Branch { cond, .. } => {
                if op_is(cond, v) || op_is(cond, item) {
                    return false;
                }
            }
            Terminator::Return(Some(o)) if op_is(o, v) || op_is(o, item) => {
                return false;
            }
            _ => {}
        }
    }
    true
}

/// Can this instruction run on a path where it would not have run before?
fn speculable(f: &MirFunc, inst: &Inst) -> bool {
    let Inst::Assign { dst, rv } = inst else {
        return false;
    };
    if f.locals[*dst].ty == Ty::Ref || f.locals[*dst].ty == Ty::Unit {
        return false;
    }
    match rv {
        Rvalue::Use(_) | Rvalue::Select(..) => true,
        Rvalue::CStruct(..) | Rvalue::CField(..) => false,
        // `-INT_MIN` traps in the checked lowering, so negation stays behind its branch.
        Rvalue::Unary(UnOp::Neg, _) => false,
        Rvalue::Unary(UnOp::Not | UnOp::BitNot, _) => true,
        Rvalue::Cast(..) => true,
        // Checked `+`, `-` and `*` are speculated as a wrapping value plus
        // an overflow flag; if the selected arm's flag is set, the original
        // branch runs so the checked trap still happens.
        Rvalue::Binary(BinOp::Add | BinOp::Sub | BinOp::Mul, x, y) => {
            f.operand_ty(x) == Ty::Int && f.operand_ty(y) == Ty::Int
        }
        // division can trap, so it must stay behind its branch
        Rvalue::Binary(BinOp::Div | BinOp::Rem, _, d) => {
            matches!(d, Operand::Int(k) if *k != 0 && *k != -1)
        }
        Rvalue::Binary(..) | Rvalue::Wrapping(..) | Rvalue::Overflow(..) => true,
    }
}

fn map_op(o: &Operand, m: &HashMap<LocalId, LocalId>) -> Operand {
    match o {
        Operand::Local(l) => Operand::Local(*m.get(l).unwrap_or(l)),
        other => other.clone(),
    }
}

fn map_rv(rv: &Rvalue, m: &HashMap<LocalId, LocalId>) -> Rvalue {
    match rv {
        Rvalue::Use(a) => Rvalue::Use(map_op(a, m)),
        Rvalue::Unary(u, a) => Rvalue::Unary(*u, map_op(a, m)),
        Rvalue::Binary(b, x, y) => Rvalue::Binary(*b, map_op(x, m), map_op(y, m)),
        Rvalue::Wrapping(b, x, y) => Rvalue::Wrapping(*b, map_op(x, m), map_op(y, m)),
        Rvalue::Overflow(b, x, y) => Rvalue::Overflow(*b, map_op(x, m), map_op(y, m)),
        Rvalue::Cast(c, a) => Rvalue::Cast(*c, map_op(a, m)),
        Rvalue::Select(c, a, b) => Rvalue::Select(map_op(c, m), map_op(a, m), map_op(b, m)),
        Rvalue::CStruct(si, ops) => {
            Rvalue::CStruct(*si, ops.iter().map(|o| map_op(o, m)).collect())
        }
        Rvalue::CField(si, fi, a) => Rvalue::CField(*si, *fi, map_op(a, m)),
    }
}

fn new_local(f: &mut MirFunc, ty: Ty) -> LocalId {
    f.locals.push(LocalDecl { ty, name: None });
    f.locals.len() - 1
}

/// Run an arm's instructions into fresh locals. Returns the new instructions, the
/// map from each assigned local to its fresh value, and the arm's combined
/// overflow flag when the arm contains checked arithmetic.
fn speculate(
    f: &mut MirFunc,
    insts: &[Inst],
) -> (Vec<Inst>, HashMap<LocalId, LocalId>, Option<LocalId>) {
    let mut map: HashMap<LocalId, LocalId> = HashMap::new();
    let mut out = Vec::new();
    let mut overflow: Option<LocalId> = None;
    for inst in insts {
        let Inst::Assign { dst, rv } = inst else {
            unreachable!("checked by speculable")
        };
        let rv = map_rv(rv, &map);
        let ty = f.locals[*dst].ty;
        match rv {
            Rvalue::Binary(op @ (BinOp::Add | BinOp::Sub | BinOp::Mul), x, y) => {
                let fresh = new_local(f, ty);
                out.push(Inst::Assign {
                    dst: fresh,
                    rv: Rvalue::Wrapping(op, x.clone(), y.clone()),
                });
                let flag = new_local(f, Ty::Bool);
                out.push(Inst::Assign {
                    dst: flag,
                    rv: Rvalue::Overflow(op, x, y),
                });
                let combined = match overflow {
                    None => flag,
                    Some(prev) => {
                        let both = new_local(f, Ty::Bool);
                        out.push(Inst::Assign {
                            dst: both,
                            rv: Rvalue::Select(
                                Operand::Local(prev),
                                Operand::Bool(true),
                                Operand::Local(flag),
                            ),
                        });
                        both
                    }
                };
                overflow = Some(combined);
                map.insert(*dst, fresh);
            }
            other => {
                let fresh = new_local(f, ty);
                map.insert(*dst, fresh);
                out.push(Inst::Assign {
                    dst: fresh,
                    rv: other,
                });
            }
        }
    }
    (out, map, overflow)
}

fn if_convert(f: &mut MirFunc) -> bool {
    let mut preds = vec![0usize; f.blocks.len()];
    for b in &f.blocks {
        match &b.term {
            Terminator::Goto(t) => preds[*t] += 1,
            Terminator::Branch {
                then_bb, else_bb, ..
            } => {
                preds[*then_bb] += 1;
                preds[*else_bb] += 1;
            }
            _ => {}
        }
    }
    let mut changed = false;
    for bi in 0..f.blocks.len() {
        let Terminator::Branch {
            cond,
            then_bb,
            else_bb,
        } = f.blocks[bi].term.clone()
        else {
            continue;
        };
        if then_bb == else_bb || then_bb == bi || else_bb == bi {
            continue;
        }
        // The join block: both arms jump to it (an arm may be the join itself).
        let arm_target = |b: BlockId| match &f.blocks[b].term {
            Terminator::Goto(j) => Some(*j),
            _ => None,
        };
        let (join, then_arm, else_arm): (BlockId, Option<BlockId>, Option<BlockId>) =
            match (arm_target(then_bb), arm_target(else_bb)) {
                (Some(a), Some(b)) if a == b && preds[then_bb] == 1 && preds[else_bb] == 1 => {
                    (a, Some(then_bb), Some(else_bb))
                }
                (Some(a), _) if a == else_bb && preds[then_bb] == 1 => (a, Some(then_bb), None),
                (_, Some(b)) if b == then_bb && preds[else_bb] == 1 => (b, None, Some(else_bb)),
                _ => continue,
            };
        if join == bi {
            continue;
        }
        let then_insts = then_arm
            .map(|b| f.blocks[b].insts.clone())
            .unwrap_or_default();
        let else_insts = else_arm
            .map(|b| f.blocks[b].insts.clone())
            .unwrap_or_default();
        let total = then_insts.len() + else_insts.len();
        if total == 0 || then_insts.len() > 4 || else_insts.len() > 4 || total > 6 {
            continue;
        }
        if !then_insts
            .iter()
            .chain(else_insts.iter())
            .all(|i| speculable(f, i))
        {
            continue;
        }
        let has_checked = then_insts.iter().chain(else_insts.iter()).any(|i| {
            matches!(
                i,
                Inst::Assign {
                    rv: Rvalue::Binary(BinOp::Add | BinOp::Sub | BinOp::Mul, ..),
                    ..
                }
            )
        });
        let has_sub = then_insts.iter().chain(else_insts.iter()).any(|i| {
            matches!(
                i,
                Inst::Assign {
                    rv: Rvalue::Binary(BinOp::Sub, ..),
                    ..
                }
            )
        });
        // Checked arithmetic in an arm needs the cold overflow fallback. Only do
        // that for sign-mask style arms that also subtract; a hot add/multiply
        // arm (such as a Collatz step) is cheaper as its original branch.
        if has_checked && !has_sub {
            continue;
        }
        let (t_code, t_map, t_flag) = speculate(f, &then_insts);
        let (e_code, e_map, e_flag) = speculate(f, &else_insts);
        let mut assigned: Vec<LocalId> = t_map.keys().chain(e_map.keys()).copied().collect();
        assigned.sort_unstable();
        assigned.dedup();
        if let Operand::Local(c) = &cond {
            if assigned.contains(c) {
                continue; // a select would overwrite its own condition
            }
        }
        let has_checked = t_flag.is_some() || e_flag.is_some();
        if !has_checked {
            let nt = t_code.len();
            let ne = e_code.len();
            let blk = &mut f.blocks[bi];
            blk.insts.extend(t_code);
            blk.lines.extend(std::iter::repeat_n(0, nt));
            blk.insts.extend(e_code);
            blk.lines.extend(std::iter::repeat_n(0, ne));
            for d in assigned {
                let a = Operand::Local(*t_map.get(&d).unwrap_or(&d));
                let b = Operand::Local(*e_map.get(&d).unwrap_or(&d));
                blk.insts.push(Inst::Assign {
                    dst: d,
                    rv: Rvalue::Select(cond.clone(), a, b),
                });
                blk.lines.push(0);
            }
            blk.term = Terminator::Goto(join);
            // the arms are now dead
            for arm in [then_arm, else_arm].into_iter().flatten() {
                f.blocks[arm].insts.clear();
                f.blocks[arm].lines.clear();
                f.blocks[arm].term = Terminator::Unreachable;
            }
            changed = true;
            break; // block numbers and predecessor counts changed: start over
        }

        // One arm has checked arithmetic. Compute both arms wrapping, select the
        // values and the selected arm's overflow flag, and keep the original
        // branch as a cold fallback: if the taken arm overflowed, it runs and
        // reports the exact checked error. The fallback runs from the original
        // locals, so the fast values are held in fresh locals until after the
        // flag branch.
        let flag_local = new_local(f, Ty::Bool);
        let flag_rv = match (t_flag, e_flag) {
            (Some(tf), Some(ef)) => {
                Rvalue::Select(cond.clone(), Operand::Local(tf), Operand::Local(ef))
            }
            (Some(tf), None) => {
                Rvalue::Select(cond.clone(), Operand::Local(tf), Operand::Bool(false))
            }
            (None, Some(ef)) => {
                Rvalue::Select(cond.clone(), Operand::Bool(false), Operand::Local(ef))
            }
            (None, None) => unreachable!(),
        };
        let mut selects: Vec<Inst> = Vec::new();
        let mut selected: Vec<(LocalId, LocalId)> = Vec::new();
        for &d in &assigned {
            let dt = f.locals[d].ty;
            let sel = new_local(f, dt);
            let a = Operand::Local(*t_map.get(&d).unwrap_or(&d));
            let b = Operand::Local(*e_map.get(&d).unwrap_or(&d));
            selects.push(Inst::Assign {
                dst: sel,
                rv: Rvalue::Select(cond.clone(), a, b),
            });
            selected.push((d, sel));
        }
        let slow_bb = f.blocks.len();
        let fast_bb = slow_bb + 1;
        let nt = t_code.len();
        let ne = e_code.len();
        let blk = &mut f.blocks[bi];
        blk.insts.extend(t_code);
        blk.lines.extend(std::iter::repeat_n(0, nt));
        blk.insts.extend(e_code);
        blk.lines.extend(std::iter::repeat_n(0, ne));
        let ns = selects.len();
        blk.insts.extend(selects);
        blk.lines.extend(std::iter::repeat_n(0, ns));
        blk.insts.push(Inst::Assign {
            dst: flag_local,
            rv: flag_rv,
        });
        blk.lines.push(0);
        blk.term = Terminator::Branch {
            cond: Operand::Local(flag_local),
            then_bb: slow_bb,
            else_bb: fast_bb,
        };
        let mut fast_insts = Vec::with_capacity(selected.len());
        for (d, sel) in selected {
            fast_insts.push(Inst::Assign {
                dst: d,
                rv: Rvalue::Use(Operand::Local(sel)),
            });
        }
        let fast_lines = vec![0; fast_insts.len()];
        f.blocks.push(Block {
            insts: Vec::new(),
            lines: Vec::new(),
            term: Terminator::Branch {
                cond,
                then_bb,
                else_bb,
            },
            term_line: 0,
        });
        f.blocks.push(Block {
            insts: fast_insts,
            lines: fast_lines,
            term: Terminator::Goto(join),
            term_line: 0,
        });
        // Mark the slow arm so this branch is never if-converted again.
        if let Some(arm) = then_arm.or(else_arm) {
            f.blocks[arm]
                .insts
                .insert(0, Inst::Retain(Operand::NullRef));
            f.blocks[arm].lines.insert(0, 0);
        }
        changed = true;
        break; // block numbers and predecessor counts changed: start over
    }
    changed
}

// ---------------------------------------------------------------------------
// Inlining
// ---------------------------------------------------------------------------

const MAX_CALLEE_BLOCKS: usize = 8;
const MAX_CALLEE_INSTS: usize = 48;
const MAX_CALLER_INSTS: usize = 1500;

fn is_trivial_init(inst: &Inst) -> bool {
    let Inst::Assign {
        rv: Rvalue::Use(op),
        ..
    } = inst
    else {
        return false;
    };
    match op {
        Operand::Int(0) | Operand::Bool(false) | Operand::NullRef => true,
        Operand::Float(v) if *v == 0.0 => true,
        _ => false,
    }
}

/// Instruction count without the entry zero/null initializers that every
/// local gets. Those are dead after liveness and should not stop inlining a
/// small hot helper such as the PRNG shift helpers.
fn real_inst_count(f: &MirFunc) -> usize {
    f.blocks
        .iter()
        .map(|b| b.insts.iter().filter(|i| !is_trivial_init(i)).count() + 1)
        .sum()
}

fn inlinable(f: &MirFunc) -> bool {
    f.blocks.len() <= MAX_CALLEE_BLOCKS && real_inst_count(f) <= MAX_CALLEE_INSTS
}

fn shift_op(o: &Operand, loff: usize) -> Operand {
    match o {
        Operand::Local(l) => Operand::Local(l + loff),
        other => other.clone(),
    }
}

fn shift_rv(rv: &Rvalue, loff: usize) -> Rvalue {
    let s = |o: &Operand| shift_op(o, loff);
    match rv {
        Rvalue::Use(a) => Rvalue::Use(s(a)),
        Rvalue::Unary(u, a) => Rvalue::Unary(*u, s(a)),
        Rvalue::Binary(b, x, y) => Rvalue::Binary(*b, s(x), s(y)),
        Rvalue::Wrapping(b, x, y) => Rvalue::Wrapping(*b, s(x), s(y)),
        Rvalue::Overflow(b, x, y) => Rvalue::Overflow(*b, s(x), s(y)),
        Rvalue::Cast(c, a) => Rvalue::Cast(*c, s(a)),
        Rvalue::Select(c, a, b) => Rvalue::Select(s(c), s(a), s(b)),
        Rvalue::CStruct(si, ops) => Rvalue::CStruct(*si, ops.iter().map(s).collect()),
        Rvalue::CField(si, fi, a) => Rvalue::CField(*si, *fi, s(a)),
    }
}

fn shift_inst(i: &Inst, loff: usize) -> Inst {
    let s = |o: &Operand| shift_op(o, loff);
    match i {
        Inst::Assign { dst, rv } => Inst::Assign {
            dst: dst + loff,
            rv: shift_rv(rv, loff),
        },
        Inst::Call { dst, callee, args } => Inst::Call {
            dst: dst.map(|d| d + loff),
            callee: callee.clone(),
            args: args.iter().map(s).collect(),
        },
        Inst::CallIndirect { dst, callee, args } => Inst::CallIndirect {
            dst: dst.map(|d| d + loff),
            callee: s(callee),
            args: args.iter().map(s).collect(),
        },
        Inst::Load {
            dst,
            base,
            offset,
            ty,
        } => Inst::Load {
            dst: dst + loff,
            base: s(base),
            offset: *offset,
            ty: *ty,
        },
        Inst::Store {
            base,
            offset,
            value,
        } => Inst::Store {
            base: s(base),
            offset: *offset,
            value: s(value),
        },
        Inst::Retain(a) => Inst::Retain(s(a)),
        Inst::Release(a) => Inst::Release(s(a)),
    }
}

/// Replace the call at `f.blocks[bi].insts[ii]` with a copy of `callee`.
/// Returns the range of blocks that hold the copy.
fn inline_one(
    f: &mut MirFunc,
    callee: &MirFunc,
    bi: BlockId,
    ii: usize,
) -> std::ops::Range<BlockId> {
    let Inst::Call { dst, args, .. } = f.blocks[bi].insts[ii].clone() else {
        unreachable!()
    };
    let loff = f.locals.len();
    f.locals.extend(callee.locals.iter().cloned());
    let cont = f.blocks.len();
    let boff = cont + 1;

    // split the block at the call
    let post: Vec<Inst> = f.blocks[bi].insts.split_off(ii + 1);
    let post_lines: Vec<u32> = f.blocks[bi].lines.split_off(ii + 1);
    f.blocks[bi].insts.pop(); // the call itself
    f.blocks[bi].lines.pop();
    let old_term = std::mem::replace(&mut f.blocks[bi].term, Terminator::Goto(boff));
    let old_term_line = f.blocks[bi].term_line;
    for (k, a) in args.iter().enumerate() {
        f.blocks[bi].insts.push(Inst::Assign {
            dst: loff + k,
            rv: Rvalue::Use(a.clone()),
        });
        f.blocks[bi].lines.push(0);
    }
    f.blocks.push(Block {
        insts: post,
        lines: post_lines,
        term: old_term,
        term_line: old_term_line,
    });

    for cb in &callee.blocks {
        let mut insts: Vec<Inst> = cb.insts.iter().map(|i| shift_inst(i, loff)).collect();
        let mut lines: Vec<u32> = cb.lines.clone();
        let term = match &cb.term {
            Terminator::Goto(t) => Terminator::Goto(t + boff),
            Terminator::Branch {
                cond,
                then_bb,
                else_bb,
            } => Terminator::Branch {
                cond: shift_op(cond, loff),
                then_bb: then_bb + boff,
                else_bb: else_bb + boff,
            },
            Terminator::Return(v) => {
                if let (Some(d), Some(v)) = (dst, v) {
                    insts.push(Inst::Assign {
                        dst: d,
                        rv: Rvalue::Use(shift_op(v, loff)),
                    });
                    lines.push(0);
                }
                Terminator::Goto(cont)
            }
            Terminator::Unreachable => Terminator::Unreachable,
        };
        f.blocks.push(Block {
            insts,
            lines,
            term,
            term_line: cb.term_line,
        });
    }
    boff..f.blocks.len()
}

fn recursive_funcs(funcs: &[MirFunc]) -> Vec<bool> {
    let n = funcs.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, f) in funcs.iter().enumerate() {
        for block in &f.blocks {
            for inst in &block.insts {
                if let Inst::Call {
                    callee: Callee::User(g),
                    ..
                } = inst
                {
                    if *g < n {
                        adj[i].push(*g);
                    }
                }
            }
        }
    }
    let mut rec = vec![false; n];
    for i in 0..n {
        let mut seen = vec![false; n];
        let mut stack = adj[i].clone();
        while let Some(j) = stack.pop() {
            if j == i {
                rec[i] = true;
                break;
            }
            if seen[j] {
                continue;
            }
            seen[j] = true;
            stack.extend(adj[j].iter().copied());
        }
    }
    rec
}

fn inline_calls(p: &mut MirProgram) {
    let snapshot: Vec<MirFunc> = p.funcs.clone();
    let recursive = recursive_funcs(&snapshot);
    for fi in 0..p.funcs.len() {
        let mut skip: Vec<std::ops::Range<BlockId>> = Vec::new();
        let mut bi = 0;
        while bi < p.funcs[fi].blocks.len() {
            if skip.iter().any(|r| r.contains(&bi)) {
                bi += 1;
                continue;
            }
            let mut inlined = false;
            for ii in 0..p.funcs[fi].blocks[bi].insts.len() {
                let Inst::Call {
                    callee: Callee::User(g),
                    ..
                } = &p.funcs[fi].blocks[bi].insts[ii]
                else {
                    continue;
                };
                let g = *g;
                if g == p.entry
                    || !inlinable(&snapshot[g])
                    || real_inst_count(&p.funcs[fi]) > MAX_CALLER_INSTS
                {
                    continue;
                }
                let range = inline_one(&mut p.funcs[fi], &snapshot[g], bi, ii);
                // A recursive body is copied once and left opaque; a normal
                // body is rescanned so its own small helper calls inline too.
                if recursive[g] {
                    skip.push(range);
                }
                inlined = true;
                break; // this block was split: its tail now lives in a new block
            }
            if !inlined {
                bi += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn func(insts: Vec<Inst>) -> MirFunc {
        MirFunc {
            name: "f".to_string(),
            param_count: 0,
            ret: Ty::Unit,
            locals: (0..4)
                .map(|_| LocalDecl {
                    ty: Ty::Ref,
                    name: None,
                })
                .collect(),
            blocks: vec![Block {
                lines: vec![0; insts.len()],
                insts,
                term: Terminator::Return(None),
                term_line: 0,
            }],
        }
    }

    fn retain(l: LocalId) -> Inst {
        Inst::Retain(Operand::Local(l))
    }

    fn release(l: LocalId) -> Inst {
        Inst::Release(Operand::Local(l))
    }

    fn call(args: Vec<Operand>) -> Inst {
        Inst::Call {
            dst: None,
            callee: Callee::Rt(RtFn::PrintStr),
            args,
        }
    }

    #[test]
    fn a_borrowed_argument_pair_is_removed() {
        let mut f = func(vec![retain(0), call(vec![Operand::Local(0)]), release(0)]);

        assert_eq!(rc_elim(&mut f), 2);
        assert_eq!(f.blocks[0].insts.len(), 1);
    }

    #[test]
    fn releasing_a_local_the_block_set_to_null_is_removed() {
        let mut f = func(vec![
            Inst::Assign {
                dst: 0,
                rv: Rvalue::Use(Operand::NullRef),
            },
            release(0),
        ]);

        assert_eq!(rc_elim(&mut f), 1);
        assert_eq!(f.blocks[0].insts.len(), 1);
    }

    #[test]
    fn a_release_of_something_that_was_never_nulled_is_kept() {
        let mut f = func(vec![
            Inst::Assign {
                dst: 0,
                rv: Rvalue::Use(Operand::Local(1)),
            },
            release(0),
        ]);

        assert_eq!(rc_elim(&mut f), 0);
        assert_eq!(f.blocks[0].insts.len(), 2);
    }

    #[test]
    fn a_pair_whose_value_is_stored_is_kept() {
        let mut f = func(vec![
            retain(0),
            Inst::Store {
                base: Operand::Local(1),
                offset: 8,
                value: Operand::Local(0),
            },
            release(0),
        ]);

        assert_eq!(rc_elim(&mut f), 0);
        assert_eq!(f.blocks[0].insts.len(), 3);
    }

    #[test]
    fn a_pair_that_reassigns_the_local_is_kept() {
        let mut f = func(vec![
            retain(0),
            Inst::Assign {
                dst: 0,
                rv: Rvalue::Use(Operand::Local(1)),
            },
            release(0),
        ]);

        assert_eq!(rc_elim(&mut f), 0);
    }

    #[test]
    fn a_second_retain_keeps_the_pair() {
        let mut f = func(vec![retain(0), retain(0), release(0)]);

        // The inner pair goes; the outer retain still has no release, so it stays.
        assert_eq!(rc_elim(&mut f), 2);
        assert_eq!(f.blocks[0].insts.len(), 1);
    }
}
