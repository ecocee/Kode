//! Overflow elision for bounded scalar list reductions (ADR 0069 Phase 3).
//!
//! When a local `[int]` list is populated only inside a single bounded loop
//! with values whose absolute value is statically bounded (for example `x % 1000`
//! or `x & mask`), any simple `for x in list { acc += x }` or
//! `for x in list { acc += x ^ p }` reduction whose worst-case accumulated
//! magnitude fits in `i64` can rewrite its `Add` to `AddNsw`, allowing LLVM
//! to auto-vectorize the loop without weakening runtime overflow checks elsewhere.

use std::collections::{HashMap, HashSet};

use crate::ir::*;

/// Entry point: run after `inline_calls` and `flatten_scalar_class_lists`.
pub fn elide_list_reduction_overflow(f: &mut MirFunc) {
    let i64_max = i64::MAX as i128;

    // Collect constant integer values assigned in `bb0` (or uniquely in `f`).
    let mut const_ints: HashMap<LocalId, i64> = HashMap::new();
    let mut assign_count: HashMap<LocalId, usize> = HashMap::new();
    let mut last_def: HashMap<LocalId, (usize, usize)> = HashMap::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, inst) in b.insts.iter().enumerate() {
            if let Some(d) = inst_dst(inst) {
                *assign_count.entry(d).or_default() += 1;
                last_def.insert(d, (bi, ii));
                if let Inst::Assign {
                    rv: Rvalue::Use(Operand::Int(v)),
                    ..
                } = inst
                {
                    if bi == 0 {
                        const_ints.insert(d, *v);
                    }
                }
            }
        }
    }
    // Also record locals with exactly one assignment across the whole function.
    let mut unique_def: HashMap<LocalId, (usize, usize)> = HashMap::new();
    for (d, count) in &assign_count {
        if *count == 1 {
            unique_def.insert(*d, last_def[d]);
        }
    }

    // Track single-step `bb0 -> hdr` counted loop bounds: block -> max trips,
    // and loop index local -> max absolute value inside its loop.
    let (loop_bounds, loop_var_bounds) = find_counted_loop_bounds(f, &const_ints);
    elide_counted_loop_counter_overflow(f, &const_ints, &loop_bounds);

    // Find every local list root created by `rt::ListNew(0)` and never mutated via `ListSet`
    // or escaped.
    let mut list_bounds: HashMap<LocalId, (i128, i128)> = HashMap::new(); // alias -> (max_abs_elem, max_len)
    let mut list_roots = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, inst) in b.insts.iter().enumerate() {
            if let Inst::Call {
                dst: Some(dst),
                callee: Callee::Rt(RtFn::ListNew),
                args,
            } = inst
            {
                if matches!(args.as_slice(), [Operand::Int(0)]) {
                    list_roots.push((bi, ii, *dst));
                }
            }
        }
    }

    for (new_bi, new_ii, root) in list_roots {
        let aliases = collect_aliases(f, root);
        let mut ok = true;
        let mut max_abs: i128 = 0;
        let mut max_len: i128 = 0;
        let mut push_count = 0usize;

        for (bi, b) in f.blocks.iter().enumerate() {
            for (ii, inst) in b.insts.iter().enumerate() {
                if bi == new_bi && ii == new_ii {
                    continue;
                }
                if bi == 0
                    && matches!(inst, Inst::Assign { dst, rv: Rvalue::Use(Operand::NullRef) } if aliases.contains(dst))
                {
                    continue;
                }
                let touches_dst = inst_dst(inst).is_some_and(|d| aliases.contains(&d));
                let touches_use = inst_mentions_any(inst, &aliases);
                if !touches_dst && !touches_use {
                    continue;
                }
                match inst {
                    Inst::Assign {
                        dst,
                        rv: Rvalue::Use(Operand::Local(src)),
                    } if aliases.contains(dst) && aliases.contains(src) => {}
                    Inst::Retain(Operand::Local(l)) | Inst::Release(Operand::Local(l))
                        if aliases.contains(l) => {}
                    Inst::Call {
                        dst: Some(_),
                        callee: Callee::Rt(RtFn::ListLen),
                        args,
                    } if args.len() == 1
                        && matches!(&args[0], Operand::Local(l) if aliases.contains(l)) => {}
                    Inst::Call {
                        dst: Some(_),
                        callee: Callee::Rt(RtFn::ListGet),
                        args,
                    } if args.len() == 3
                        && matches!(&args[0], Operand::Local(l) if aliases.contains(l)) => {}
                    Inst::Call {
                        dst: None,
                        callee: Callee::Rt(RtFn::ListPush),
                        args,
                    } if args.len() == 2
                        && matches!(&args[0], Operand::Local(l) if aliases.contains(l)) =>
                    {
                        let Some(elem_abs) =
                            infer_abs_bound(f, &args[1], bi, ii, &const_ints, &unique_def, 0)
                        else {
                            ok = false;
                            break;
                        };
                        let Some(&trips) = loop_bounds.get(&bi) else {
                            ok = false;
                            break;
                        };
                        max_abs = max_abs.max(elem_abs);
                        max_len = max_len.saturating_add(trips);
                        push_count += 1;
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                break;
            }
        }
        if ok && push_count > 0 && max_len > 0 {
            for a in aliases {
                list_bounds.insert(a, (max_abs, max_len));
            }
        }
    }

    if list_bounds.is_empty() {
        return;
    }

    // Now scan for counted `for i in 0..len { acc = acc + term }` reduction loops over
    // any bounded list in `list_bounds`.
    let n_blocks = f.blocks.len();
    for hdr in 0..n_blocks {
        let (cond_local, body_bb) = match f.blocks[hdr].term {
            Terminator::Branch {
                cond: Operand::Local(c),
                then_bb,
                ..
            } => (c, then_bb),
            _ => continue,
        };
        let mut cmp = None;
        for inst in &f.blocks[hdr].insts {
            if let Inst::Assign {
                dst,
                rv: Rvalue::Binary(BinOp::Lt, Operand::Local(idx), Operand::Local(bound)),
            } = inst
            {
                if *dst == cond_local {
                    cmp = Some((*idx, *bound));
                }
            }
        }
        let Some((_idx, bound)) = cmp else {
            continue;
        };
        // Check `bound` was assigned `rt::ListLen(list)` where `list` is in `list_bounds`.
        let list_info = f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .find_map(|inst| match inst {
                Inst::Call {
                    dst: Some(d),
                    callee: Callee::Rt(RtFn::ListLen),
                    args,
                } if *d == bound && args.len() == 1 => match &args[0] {
                    Operand::Local(l) => list_bounds.get(l).copied().map(|b| (*l, b)),
                    _ => None,
                },
                _ => None,
            });
        let Some((_len_list, (max_abs, max_len))) = list_info else {
            continue;
        };

        // Check how many times this inner loop can execute (1 if not inside a known outer loop).
        let outer_trips = enclosing_loop_trips(f, hdr, &loop_bounds).unwrap_or(1);
        if outer_trips <= 0 {
            continue;
        }

        // Look for `elem = rt::ListGet(l, _, _)` + optional `term = bitxor elem, p` +
        // `tmp = add acc, term; acc = tmp` in `body_bb`.
        let body = &f.blocks[body_bb];
        let mut elem_locals: HashSet<LocalId> = HashSet::new();
        let mut xor_bounds: HashMap<LocalId, i128> = HashMap::new();
        let mut add_rewrite = None;

        for (ii, inst) in body.insts.iter().enumerate() {
            match inst {
                Inst::Call {
                    dst: Some(d),
                    callee: Callee::Rt(RtFn::ListGet),
                    args,
                } if args.len() == 3 => {
                    if let Operand::Local(l) = &args[0] {
                        if let Some(&(em, _)) = list_bounds.get(l) {
                            if em == max_abs {
                                elem_locals.insert(*d);
                            }
                        }
                    }
                }
                Inst::Assign {
                    dst,
                    rv: Rvalue::Use(Operand::Local(src)),
                } if elem_locals.contains(src) => {
                    elem_locals.insert(*dst);
                }
                Inst::Assign {
                    dst,
                    rv: Rvalue::Binary(BinOp::BitXor, Operand::Local(a), b),
                } if elem_locals.contains(a) => {
                    if let Some(bm) = operand_abs_if_known(b, &const_ints, &loop_var_bounds) {
                        // Conservative bound for `a ^ b`: next power of two minus 1.
                        let m = max_abs.max(bm);
                        if let Some(pow2) = (m as u128).checked_next_power_of_two() {
                            let bound_xor = if pow2 as i128 == m {
                                m.saturating_mul(2).saturating_sub(1)
                            } else {
                                (pow2 as i128).saturating_sub(1)
                            };
                            xor_bounds.insert(*dst, bound_xor);
                        }
                    }
                }
                Inst::Assign {
                    dst,
                    rv: Rvalue::Binary(BinOp::Add, Operand::Local(acc), Operand::Local(term)),
                } => {
                    let term_max = if elem_locals.contains(term) {
                        Some(max_abs)
                    } else {
                        xor_bounds.get(term).copied()
                    };
                    if let Some(tm) = term_max {
                        let is_acc_copy = matches!(
                            body.insts.get(ii + 1),
                            Some(Inst::Assign {
                                dst: nd,
                                rv: Rvalue::Use(Operand::Local(src)),
                            }) if *nd == *acc && *src == *dst
                        );
                        let acc_init_abs =
                            const_ints.get(acc).map(|v| (*v as i128).abs()).unwrap_or(0);
                        // Ensure `acc` is only assigned `0`/const initially (in bb0 or entry of outer loop)
                        // and once here.
                        let total_max = outer_trips
                            .saturating_mul(max_len)
                            .saturating_mul(tm)
                            .saturating_add(acc_init_abs);
                        if is_acc_copy
                            && total_max <= i64_max
                            && acc_only_init_and_here(f, *acc, body_bb, ii + 1)
                        {
                            add_rewrite = Some(ii);
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(ii) = add_rewrite {
            if let Inst::Assign {
                rv: Rvalue::Binary(op, _, _),
                ..
            } = &mut f.blocks[body_bb].insts[ii]
            {
                *op = BinOp::AddNsw;
            }
        }
    }
}

/// Rewrite `acc = acc + const_k` to `AddNsw` inside a counted `0..N` loop when
/// `N * |const_k| + |init| <= i64::MAX` and `acc` has no other writes.
fn elide_counted_loop_counter_overflow(
    f: &mut MirFunc,
    const_ints: &HashMap<LocalId, i64>,
    loop_bounds: &HashMap<usize, i128>,
) {
    let i64_max = i64::MAX as i128;
    let mut rewrites: Vec<(usize, usize)> = Vec::new();
    for (&hdr, &trips) in loop_bounds {
        if trips <= 0 {
            continue;
        }
        let outer = enclosing_loop_trips(f, hdr, loop_bounds).unwrap_or(1);
        if outer <= 0 {
            continue;
        }
        let body_bb = match f.blocks[hdr].term {
            Terminator::Branch { then_bb, .. } => then_bb,
            _ => continue,
        };
        let Some((body_bbs, _)) = collect_loop_body(f, hdr, body_bb) else {
            continue;
        };
        for &bb in &body_bbs {
            let insts = &f.blocks[bb].insts;
            for (ii, inst) in insts.iter().enumerate() {
                let Inst::Assign {
                    dst,
                    rv: Rvalue::Binary(BinOp::Add, Operand::Local(acc), Operand::Int(step_c)),
                } = inst
                else {
                    continue;
                };
                let is_acc_copy = matches!(
                    insts.get(ii + 1),
                    Some(Inst::Assign {
                        dst: nd,
                        rv: Rvalue::Use(Operand::Local(src)),
                    }) if *nd == *acc && *src == *dst
                );
                if !is_acc_copy {
                    continue;
                }
                let Some(&init_val) = const_ints.get(acc) else {
                    continue;
                };
                let total_max = outer
                    .saturating_mul(trips)
                    .saturating_mul((*step_c as i128).abs())
                    .saturating_add((init_val as i128).abs());
                if total_max <= i64_max && acc_only_init_and_here(f, *acc, bb, ii + 1) {
                    rewrites.push((bb, ii));
                }
            }
        }
    }
    for (bb, ii) in rewrites {
        if let Inst::Assign {
            rv: Rvalue::Binary(op, _, _),
            ..
        } = &mut f.blocks[bb].insts[ii]
        {
            *op = BinOp::AddNsw;
        }
    }
}

fn acc_only_init_and_here(f: &MirFunc, acc: LocalId, body_bb: usize, copy_ii: usize) -> bool {
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, inst) in b.insts.iter().enumerate() {
            if bi == body_bb && ii == copy_ii {
                continue;
            }
            if inst_dst(inst) == Some(acc) {
                match inst {
                    Inst::Assign {
                        rv: Rvalue::Use(Operand::Int(0)),
                        ..
                    } => {}
                    _ => return false,
                }
            }
        }
    }
    true
}

fn operand_abs_if_known(
    op: &Operand,
    const_ints: &HashMap<LocalId, i64>,
    loop_var_bounds: &HashMap<LocalId, i128>,
) -> Option<i128> {
    match op {
        Operand::Int(v) if *v != i64::MIN => Some((*v as i128).abs()),
        Operand::Local(l) => const_ints
            .get(l)
            .filter(|&&v| v != i64::MIN)
            .map(|&v| (v as i128).abs())
            .or_else(|| loop_var_bounds.get(l).copied()),
        _ => None,
    }
}

fn enclosing_loop_trips(
    f: &MirFunc,
    inner_hdr: usize,
    loop_bounds: &HashMap<usize, i128>,
) -> Option<i128> {
    // Check if `inner_hdr` is reached directly from a block whose predecessor is a loop header.
    for (bi, b) in f.blocks.iter().enumerate() {
        if let Terminator::Goto(t) = b.term {
            if t == inner_hdr {
                if let Some(&trips) = loop_bounds.get(&bi) {
                    return Some(trips);
                }
            }
        }
    }
    None
}

/// Find simple counted loops (`idx` starts at constant, `idx < bound`, `idx += step`)
/// and map each body block to its max trip count, plus each index local to its max |val|.
fn find_counted_loop_bounds(
    f: &MirFunc,
    const_ints: &HashMap<LocalId, i64>,
) -> (HashMap<usize, i128>, HashMap<LocalId, i128>) {
    let mut out = HashMap::new();
    let mut var_bounds = HashMap::new();
    let n_blocks = f.blocks.len();
    for hdr in 0..n_blocks {
        let (cond_local, body_bb) = match f.blocks[hdr].term {
            Terminator::Branch {
                cond: Operand::Local(c),
                then_bb,
                ..
            } => (c, then_bb),
            _ => continue,
        };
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
        let bound_val = match bound_op {
            Operand::Int(v) => Some(v as i128),
            Operand::Local(bl) => {
                // Follow simple copy `bound = N` where `N` is constant in `bb0`.
                const_ints.get(&bl).map(|v| *v as i128).or_else(|| {
                    f.blocks.first().and_then(|bb0| {
                        bb0.insts.iter().rev().find_map(|inst| match inst {
                            Inst::Assign {
                                dst,
                                rv: Rvalue::Use(Operand::Local(src)),
                            } if *dst == bl => const_ints.get(src).map(|v| *v as i128),
                            _ => None,
                        })
                    })
                })
            }
            _ => None,
        };
        let Some(bound_val) = bound_val else {
            continue;
        };
        let init_val = const_ints.get(&idx).copied().unwrap_or(0) as i128;
        if bound_val <= init_val {
            continue;
        }
        // Collect all blocks strictly inside the loop body (between `body_bb` and `latch_bb`,
        // excluding `hdr`). Bail if we encounter an inner back-edge to `hdr` from more than
        // one latch block or exceed 16 body blocks.
        let Some((body_blocks, latch_bb)) = collect_loop_body(f, hdr, body_bb) else {
            continue;
        };
        let step = f.blocks[latch_bb].insts.iter().find_map(|inst| match inst {
            Inst::Assign {
                dst,
                rv: Rvalue::Binary(BinOp::Add | BinOp::AddNsw, Operand::Local(l), Operand::Int(s)),
            } if *dst == idx && *l == idx && *s > 0 => Some(*s as i128),
            _ => None,
        });
        let Some(step) = step else {
            continue;
        };
        let trips = (bound_val - init_val + step - 1) / step;
        for bb in body_blocks {
            out.entry(bb).or_insert(trips);
        }
        var_bounds.insert(idx, init_val.abs().max((bound_val - 1).abs()));
    }
    (out, var_bounds)
}

/// Walk forward from `body_bb` (without re-entering `hdr`) to find the loop's
/// body blocks and unique latch block jumping back to `hdr`.
fn collect_loop_body(f: &MirFunc, hdr: usize, body_bb: usize) -> Option<(Vec<usize>, usize)> {
    let mut visited = HashSet::new();
    let mut stack = vec![body_bb];
    let mut latch = None;
    let mut blocks = Vec::new();
    while let Some(bb) = stack.pop() {
        if bb == hdr || !visited.insert(bb) {
            continue;
        }
        if visited.len() > 16 {
            return None;
        }
        blocks.push(bb);
        match f.blocks[bb].term {
            Terminator::Goto(t) => {
                if t == hdr {
                    if latch.is_some() && latch != Some(bb) {
                        return None;
                    }
                    latch = Some(bb);
                } else {
                    stack.push(t);
                }
            }
            Terminator::Branch {
                then_bb, else_bb, ..
            } => {
                if then_bb == hdr || else_bb == hdr {
                    return None;
                }
                stack.push(then_bb);
                stack.push(else_bb);
            }
            Terminator::Return(_) | Terminator::Unreachable => return None,
        }
    }
    Some((blocks, latch?))
}

fn infer_abs_bound(
    f: &MirFunc,
    op: &Operand,
    bi: usize,
    max_ii: usize,
    const_ints: &HashMap<LocalId, i64>,
    unique_def: &HashMap<LocalId, (usize, usize)>,
    depth: usize,
) -> Option<i128> {
    if depth > 6 {
        return None;
    }
    match op {
        Operand::Int(v) if *v != i64::MIN => Some((*v as i128).abs()),
        Operand::Local(l) => {
            if let Some(&v) = const_ints.get(l) {
                if v != i64::MIN {
                    // Only trust if uniquely defined.
                    if unique_def.contains_key(l) {
                        return Some((v as i128).abs());
                    }
                }
            }
            // Find last assignment to `l` in block `bi` before `max_ii`.
            let def = f.blocks[bi].insts[..max_ii]
                .iter()
                .rev()
                .find(|inst| inst_dst(inst) == Some(*l));
            let Some(inst) = def else {
                // If `l` is defined in all predecessors of `bi` (e.g. an inlined `if/else`
                // return value from `xs_mod`), take the max bound across predecessors.
                let preds: Vec<usize> = f
                    .blocks
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| match b.term {
                        Terminator::Goto(t) => t == bi,
                        Terminator::Branch {
                            then_bb, else_bb, ..
                        } => then_bb == bi || else_bb == bi,
                        _ => false,
                    })
                    .map(|(p, _)| p)
                    .collect();
                if preds.is_empty() {
                    return None;
                }
                let mut best: i128 = 0;
                for p in preds {
                    let b = infer_abs_bound(
                        f,
                        op,
                        p,
                        f.blocks[p].insts.len(),
                        const_ints,
                        unique_def,
                        depth + 1,
                    )?;
                    best = best.max(b);
                }
                return Some(best);
            };
            match inst {
                Inst::Assign {
                    rv: Rvalue::Use(src),
                    ..
                } => infer_abs_bound(f, src, bi, max_ii, const_ints, unique_def, depth + 1),
                Inst::Assign {
                    rv: Rvalue::Binary(BinOp::Rem, _, Operand::Int(c)),
                    ..
                } if *c > 0 && *c < i64::MAX => Some((*c - 1) as i128),
                Inst::Assign {
                    rv: Rvalue::Binary(BinOp::BitAnd, _, Operand::Int(c)),
                    ..
                } if *c >= 0 => Some(*c as i128),
                Inst::Call {
                    callee: Callee::User(fi),
                    args,
                    ..
                } => {
                    // Allow simple inlinable-style helper calls like `xs_mod(r, 1000)`:
                    // check caller's `args[1]` is a positive constant and callee returns `rem(_, param1)`.
                    let _ = (fi, args);
                    None
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn inst_dst(inst: &Inst) -> Option<LocalId> {
    match inst {
        Inst::Assign { dst, .. }
        | Inst::Load { dst, .. }
        | Inst::Call { dst: Some(dst), .. }
        | Inst::CallIndirect { dst: Some(dst), .. } => Some(*dst),
        _ => None,
    }
}

fn inst_mentions_any(inst: &Inst, set: &HashSet<LocalId>) -> bool {
    let has = |op: &Operand| matches!(op, Operand::Local(l) if set.contains(l));
    match inst {
        Inst::Assign { rv, .. } => match rv {
            Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(_, a) => has(a),
            Rvalue::Binary(_, a, b) | Rvalue::Wrapping(_, a, b) | Rvalue::Overflow(_, a, b) => {
                has(a) || has(b)
            }
            Rvalue::Select(c, a, b) => has(c) || has(a) || has(b),
            Rvalue::CStruct(_, ops) => ops.iter().any(has),
            Rvalue::CField(_, _, a) => has(a),
        },
        Inst::Call { args, .. } => args.iter().any(has),
        Inst::CallIndirect { callee, args, .. } => has(callee) || args.iter().any(has),
        Inst::Load { base, .. } => has(base),
        Inst::Store { base, value, .. } => has(base) || has(value),
        Inst::Retain(a) | Inst::Release(a) => has(a),
    }
}

fn collect_aliases(f: &MirFunc, seed: LocalId) -> HashSet<LocalId> {
    let mut non_null_assigns: HashMap<LocalId, Vec<Option<LocalId>>> = HashMap::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for inst in &b.insts {
            if bi == 0
                && matches!(
                    inst,
                    Inst::Assign {
                        rv: Rvalue::Use(Operand::NullRef),
                        ..
                    }
                )
            {
                continue;
            }
            if let Some(d) = inst_dst(inst) {
                let src = match inst {
                    Inst::Assign {
                        rv: Rvalue::Use(Operand::Local(s)),
                        ..
                    } => Some(*s),
                    _ => None,
                };
                non_null_assigns.entry(d).or_default().push(src);
            }
        }
    }
    let mut set = HashSet::new();
    set.insert(seed);
    let mut changed = true;
    while changed {
        changed = false;
        for (&d, srcs) in &non_null_assigns {
            if set.contains(&d) {
                continue;
            }
            if srcs.len() == 1 {
                if let Some(s) = srcs[0] {
                    if set.contains(&s) {
                        set.insert(d);
                        changed = true;
                    }
                }
            }
        }
    }
    set
}
