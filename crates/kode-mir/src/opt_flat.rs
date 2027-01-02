//! Flat scalar class list lowering (ADR 0069 Phase 1).
//!
//! When a plain scalar-only class (`refmask == 0`, `weakmask == 0`, `int` fields)
//! is allocated inside a function and only ever stored into non-escaping local
//! lists whose elements are only read by field offset, this pass replaces each
//! list of heap-boxed object pointers with per-field flat `[int]` lists (SoA)
//! and drops unread fields completely.
//!
//! Soundness is conservative: any unexpected use, escape, store into a list
//! element, or multiple class allocations feeding the same list bails out.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::ir::*;

const FIELD_BASE: i64 = 40;
const MAX_FIELDS: i64 = 8;

/// Collect all locals mentioned as operands in an instruction (excluding `dst`).
fn inst_uses(inst: &Inst, out: &mut Vec<LocalId>) {
    let push_op = |op: &Operand, out: &mut Vec<LocalId>| {
        if let Operand::Local(l) = op {
            out.push(*l);
        }
    };
    match inst {
        Inst::Assign { rv, .. } => match rv {
            Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(_, a) => push_op(a, out),
            Rvalue::Binary(_, a, b) | Rvalue::Wrapping(_, a, b) | Rvalue::Overflow(_, a, b) => {
                push_op(a, out);
                push_op(b, out);
            }
            Rvalue::Select(c, a, b) => {
                push_op(c, out);
                push_op(a, out);
                push_op(b, out);
            }
            Rvalue::CStruct(_, ops) => {
                for o in ops {
                    push_op(o, out);
                }
            }
            Rvalue::CField(_, _, a) => push_op(a, out),
        },
        Inst::Call { args, .. } => {
            for a in args {
                push_op(a, out);
            }
        }
        Inst::CallIndirect { callee, args, .. } => {
            push_op(callee, out);
            for a in args {
                push_op(a, out);
            }
        }
        Inst::Load { base, .. } => push_op(base, out),
        Inst::Store { base, value, .. } => {
            push_op(base, out);
            push_op(value, out);
        }
        Inst::Retain(a) | Inst::Release(a) => push_op(a, out),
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

fn term_uses_local(term: &Terminator, locals: &HashSet<LocalId>) -> bool {
    match term {
        Terminator::Return(Some(Operand::Local(l)))
        | Terminator::Branch {
            cond: Operand::Local(l),
            ..
        } => locals.contains(l),
        _ => false,
    }
}

fn is_null_init(inst: &Inst, bi: usize) -> Option<LocalId> {
    if bi != 0 {
        return None;
    }
    if let Inst::Assign {
        dst,
        rv: Rvalue::Use(Operand::NullRef),
    } = inst
    {
        Some(*dst)
    } else {
        None
    }
}

/// Expand `seed` with any local whose only non-null assignment (ignoring `bb0`
/// `null` init) is a copy from a local already in the set.
fn collect_aliases(f: &MirFunc, seed: LocalId) -> Option<HashSet<LocalId>> {
    // Map each local to all its non-null assignments: (block, inst_idx, optional copy source).
    let mut non_null_assigns: HashMap<LocalId, Vec<Option<LocalId>>> = HashMap::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for inst in &b.insts {
            if is_null_init(inst, bi).is_some() {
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
    Some(set)
}

fn valid_field_off(off: i64, nfields: i64) -> Option<i64> {
    if off < FIELD_BASE || (off - FIELD_BASE) % 8 != 0 {
        return None;
    }
    let slot = (off - FIELD_BASE) / 8;
    if slot >= 0 && slot < nfields {
        Some(slot)
    } else {
        None
    }
}

struct ObjCandidate {
    alloc_bi: usize,
    alloc_ii: usize,
    nfields: i64,
    aliases: HashSet<LocalId>,
    /// Field slot -> (inst_idx in alloc_bi, value operand).
    stores: BTreeMap<i64, (usize, Operand)>,
    /// Every list creation local that receives an alias of this object.
    target_lists: BTreeSet<LocalId>,
}

struct ListPlan {
    new_bi: usize,
    new_ii: usize,
    aliases: HashSet<LocalId>,
    /// (bi, ii, elem_local, elem_aliases, idx_op, line, fields_read: BTreeMap<(bi, ii), (dst, slot)>)
    gets: Vec<GetPlan>,
    read_slots: BTreeSet<i64>,
    len_calls: Vec<(usize, usize)>,
}

struct GetPlan {
    bi: usize,
    ii: usize,
    elem_aliases: HashSet<LocalId>,
    idx_op: Operand,
    line: Operand,
    /// Load sites in `bi` using an alias of this element: (inst_idx, dst, slot).
    loads: Vec<(usize, LocalId, i64)>,
}

pub fn flatten_scalar_class_lists(f: &mut MirFunc) {
    // Only run in functions that have at least one scalar-only ObjNewClass.
    let mut allocs = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, inst) in b.insts.iter().enumerate() {
            if let Inst::Call {
                dst: Some(dst),
                callee: Callee::Rt(RtFn::ObjNewClass),
                args,
            } = inst
            {
                if let [Operand::Int(nfields), Operand::Int(0), Operand::Int(_class_id), Operand::Int(0)] =
                    args.as_slice()
                {
                    if (1..=MAX_FIELDS).contains(nfields) {
                        allocs.push((bi, ii, *dst, *nfields));
                    }
                }
            }
        }
    }
    if allocs.is_empty() {
        return;
    }

    // Index all `rt::ListNew(1)` sites so we can map list aliases back to their root.
    let mut list_roots: Vec<(usize, usize, LocalId, HashSet<LocalId>)> = Vec::new();
    let mut local_to_list_root: HashMap<LocalId, usize> = HashMap::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, inst) in b.insts.iter().enumerate() {
            if let Inst::Call {
                dst: Some(dst),
                callee: Callee::Rt(RtFn::ListNew),
                args,
            } = inst
            {
                if matches!(args.as_slice(), [Operand::Int(1)]) {
                    let Some(aliases) = collect_aliases(f, *dst) else {
                        continue;
                    };
                    let rid = list_roots.len();
                    for &a in &aliases {
                        if local_to_list_root.insert(a, rid).is_some() {
                            return; // overlapping list aliases: bail conservatively
                        }
                    }
                    list_roots.push((bi, ii, *dst, aliases));
                }
            }
        }
    }
    if list_roots.is_empty() {
        return;
    }

    // Validate each object allocation candidate and collect target lists.
    let mut obj_cands: Vec<ObjCandidate> = Vec::new();
    let mut all_obj_aliases: HashSet<LocalId> = HashSet::new();
    let mut list_to_obj: HashMap<usize, usize> = HashMap::new();
    let mut claimed_lists: HashSet<usize> = HashSet::new();

    for (alloc_bi, alloc_ii, alloc_local, nfields) in allocs {
        let Some(aliases) = collect_aliases(f, alloc_local) else {
            continue;
        };
        // Check `alloc_local` itself has only this one non-null write.
        let mut alloc_writes = 0usize;
        for (bi, b) in f.blocks.iter().enumerate() {
            for inst in &b.insts {
                if is_null_init(inst, bi) == Some(alloc_local) {
                    continue;
                }
                if inst_dst(inst) == Some(alloc_local) {
                    alloc_writes += 1;
                }
            }
        }
        if alloc_writes != 1 {
            continue;
        }
        // Check every use of any alias in `aliases`.
        let mut ok = true;
        let mut stores: BTreeMap<i64, (usize, Operand)> = BTreeMap::new();
        let mut target_rids: BTreeSet<usize> = BTreeSet::new();
        let mut uses = Vec::new();

        for (bi, b) in f.blocks.iter().enumerate() {
            if term_uses_local(&b.term, &aliases) {
                ok = false;
                break;
            }
            for (ii, inst) in b.insts.iter().enumerate() {
                if is_null_init(inst, bi).is_some_and(|l| aliases.contains(&l)) {
                    continue;
                }
                if bi == alloc_bi && ii == alloc_ii {
                    continue;
                }
                uses.clear();
                inst_uses(inst, &mut uses);
                let touches_dst = inst_dst(inst).is_some_and(|d| aliases.contains(&d));
                let touches_use = uses.iter().any(|u| aliases.contains(u));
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
                    Inst::Store {
                        base: Operand::Local(l),
                        offset,
                        value,
                    } if bi == alloc_bi && aliases.contains(l) => {
                        let Some(slot) = valid_field_off(i64::from(*offset), nfields) else {
                            ok = false;
                            break;
                        };
                        if f.operand_ty(value) != Ty::Int || stores.contains_key(&slot) {
                            ok = false;
                            break;
                        }
                        if matches!(value, Operand::Local(vl) if aliases.contains(vl)) {
                            ok = false;
                            break;
                        }
                        stores.insert(slot, (ii, value.clone()));
                    }
                    Inst::Call {
                        dst: None,
                        callee: Callee::Rt(RtFn::ListPush),
                        args,
                    } if args.len() == 2 => {
                        let (Operand::Local(lst), Operand::Local(val)) = (&args[0], &args[1])
                        else {
                            ok = false;
                            break;
                        };
                        if !aliases.contains(val) {
                            ok = false;
                            break;
                        }
                        let Some(&rid) = local_to_list_root.get(lst) else {
                            ok = false;
                            break;
                        };
                        target_rids.insert(rid);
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
        if !ok || target_rids.is_empty() || stores.is_empty() {
            continue;
        }
        // Only handle disjoint list groups (no two ObjNewClass feeding the same list).
        if target_rids.iter().any(|r| claimed_lists.contains(r)) {
            continue;
        }
        // Ensure no overlap with previously accepted obj aliases.
        if aliases.iter().any(|a| all_obj_aliases.contains(a)) {
            continue;
        }
        let oid = obj_cands.len();
        for &r in &target_rids {
            claimed_lists.insert(r);
            list_to_obj.insert(r, oid);
        }
        all_obj_aliases.extend(aliases.iter().copied());
        obj_cands.push(ObjCandidate {
            alloc_bi,
            alloc_ii,
            nfields,
            aliases,
            stores,
            target_lists: target_rids.iter().map(|&r| list_roots[r].2).collect(),
        });
    }

    if obj_cands.is_empty() {
        return;
    }

    // Validate every claimed list root and build its ListPlan.
    let mut list_plans: HashMap<usize, ListPlan> = HashMap::new();
    let mut rejected_objs: HashSet<usize> = HashSet::new();

    for (&rid, &oid) in &list_to_obj {
        let (new_bi, new_ii, root_local, ref aliases) = list_roots[rid];
        let nfields = obj_cands[oid].nfields;
        let obj_aliases = &obj_cands[oid].aliases;

        // Check `root_local` has only this one non-null write.
        let mut root_writes = 0usize;
        for (bi, b) in f.blocks.iter().enumerate() {
            for inst in &b.insts {
                if is_null_init(inst, bi) == Some(root_local) {
                    continue;
                }
                if inst_dst(inst) == Some(root_local) {
                    root_writes += 1;
                }
            }
        }
        if root_writes != 1 {
            rejected_objs.insert(oid);
            continue;
        }

        let mut ok = true;
        let mut gets = Vec::new();
        let mut read_slots = BTreeSet::new();
        let mut len_calls = Vec::new();
        let mut uses = Vec::new();

        for (bi, b) in f.blocks.iter().enumerate() {
            if term_uses_local(&b.term, aliases) {
                ok = false;
                break;
            }
            for (ii, inst) in b.insts.iter().enumerate() {
                if is_null_init(inst, bi).is_some_and(|l| aliases.contains(&l)) {
                    continue;
                }
                if bi == new_bi && ii == new_ii {
                    continue;
                }
                uses.clear();
                inst_uses(inst, &mut uses);
                let touches_dst = inst_dst(inst).is_some_and(|d| aliases.contains(&d));
                let touches_use = uses.iter().any(|u| aliases.contains(u));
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
                        dst: None,
                        callee: Callee::Rt(RtFn::ListPush),
                        args,
                    } if args.len() == 2
                        && matches!((&args[0], &args[1]), (Operand::Local(l), Operand::Local(v)) if aliases.contains(l) && obj_aliases.contains(v)) =>
                        {}
                    Inst::Call {
                        dst: Some(_),
                        callee: Callee::Rt(RtFn::ListLen),
                        args,
                    } if args.len() == 1
                        && matches!(&args[0], Operand::Local(l) if aliases.contains(l)) =>
                    {
                        len_calls.push((bi, ii));
                    }
                    Inst::Call {
                        dst: Some(elem),
                        callee: Callee::Rt(RtFn::ListGet),
                        args,
                    } if args.len() == 3
                        && matches!(&args[0], Operand::Local(l) if aliases.contains(l)) =>
                    {
                        let Some(elem_aliases) = collect_aliases(f, *elem) else {
                            ok = false;
                            break;
                        };
                        let Some(gp) = validate_get(
                            f,
                            bi,
                            ii,
                            *elem,
                            elem_aliases,
                            args[1].clone(),
                            args[2].clone(),
                            nfields,
                            &obj_cands[oid].stores,
                        ) else {
                            ok = false;
                            break;
                        };
                        for &(_, _, slot) in &gp.loads {
                            read_slots.insert(slot);
                        }
                        gets.push(gp);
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
        if !ok {
            rejected_objs.insert(oid);
            continue;
        }
        list_plans.insert(
            rid,
            ListPlan {
                new_bi,
                new_ii,
                aliases: aliases.clone(),
                gets,
                read_slots,
                len_calls,
            },
        );
    }

    // Apply transformation for every accepted object candidate.
    let mut flat_locals_to_init: Vec<LocalId> = Vec::new();
    let mut drop_insts: HashSet<(usize, usize)> = HashSet::new();
    let mut insert_after: HashMap<(usize, usize), Vec<Inst>> = HashMap::new();
    let mut replace_inst: HashMap<(usize, usize), Inst> = HashMap::new();

    for (oid, obj) in obj_cands.iter().enumerate() {
        if rejected_objs.contains(&oid) {
            continue;
        }
        let rids: Vec<usize> = obj
            .target_lists
            .iter()
            .filter_map(|l| local_to_list_root.get(l).copied())
            .collect();
        if rids.iter().any(|r| !list_plans.contains_key(r)) {
            continue;
        }

        // Union of all slots needed across lists fed by this object.
        let mut needed_slots: BTreeSet<i64> = BTreeSet::new();
        for &rid in &rids {
            let lp = &list_plans[&rid];
            if lp.read_slots.is_empty() {
                // Keep one slot so `len()` stays exact even if no field is read.
                if let Some(&first_slot) = obj.stores.keys().next() {
                    needed_slots.insert(first_slot);
                }
            } else {
                needed_slots.extend(lp.read_slots.iter().copied());
            }
        }

        // Create one temp `Ty::Int` local per needed field store right at its store site.
        let mut slot_val_local: HashMap<i64, LocalId> = HashMap::new();
        for &slot in &needed_slots {
            let Some(&(store_ii, ref val)) = obj.stores.get(&slot) else {
                continue;
            };
            let fv = f.locals.len();
            f.locals.push(LocalDecl {
                ty: Ty::Int,
                name: None,
            });
            slot_val_local.insert(slot, fv);
            insert_after
                .entry((obj.alloc_bi, store_ii))
                .or_default()
                .push(Inst::Assign {
                    dst: fv,
                    rv: Rvalue::Use(val.clone()),
                });
            // Initialize in bb0 so the local is always defined.
            insert_after
                .entry((0, usize::MAX))
                .or_default()
                .push(Inst::Assign {
                    dst: fv,
                    rv: Rvalue::Use(Operand::Int(0)),
                });
        }

        // Drop ObjNewClass and all stores/retains/releases/copies of obj aliases.
        drop_insts.insert((obj.alloc_bi, obj.alloc_ii));
        for &(store_ii, _) in obj.stores.values() {
            drop_insts.insert((obj.alloc_bi, store_ii));
        }
        for (bi, b) in f.blocks.iter().enumerate() {
            for (ii, inst) in b.insts.iter().enumerate() {
                match inst {
                    Inst::Assign {
                        dst,
                        rv: Rvalue::Use(Operand::Local(src)),
                    } if obj.aliases.contains(dst) && obj.aliases.contains(src) => {
                        drop_insts.insert((bi, ii));
                    }
                    Inst::Retain(Operand::Local(l)) | Inst::Release(Operand::Local(l))
                        if obj.aliases.contains(l) =>
                    {
                        drop_insts.insert((bi, ii));
                    }
                    _ => {}
                }
            }
        }

        // Create flat `[int]` lists for each target list and rewrite all ops.
        let mut flat_lists: HashMap<(usize, i64), LocalId> = HashMap::new();
        for &rid in &rids {
            let lp = &list_plans[&rid];
            let slots: Vec<i64> = if lp.read_slots.is_empty() {
                needed_slots.iter().take(1).copied().collect()
            } else {
                lp.read_slots.iter().copied().collect()
            };
            let mut new_calls = Vec::new();
            for &slot in &slots {
                let fl = f.locals.len();
                f.locals.push(LocalDecl {
                    ty: Ty::Ref,
                    name: None,
                });
                flat_lists.insert((rid, slot), fl);
                flat_locals_to_init.push(fl);
                new_calls.push(Inst::Call {
                    dst: Some(fl),
                    callee: Callee::Rt(RtFn::ListNew),
                    args: vec![Operand::Int(0)],
                });
            }
            drop_insts.insert((lp.new_bi, lp.new_ii));
            insert_after
                .entry((lp.new_bi, lp.new_ii))
                .or_default()
                .extend(new_calls);

            let first_flat = flat_lists[&(rid, slots[0])];

            // Rewrite len calls.
            for &(bi, ii) in &lp.len_calls {
                if let Inst::Call { dst, callee, .. } = &f.blocks[bi].insts[ii] {
                    replace_inst.insert(
                        (bi, ii),
                        Inst::Call {
                            dst: *dst,
                            callee: callee.clone(),
                            args: vec![Operand::Local(first_flat)],
                        },
                    );
                }
            }

            // Drop alias copies and retains/releases of the old list.
            for (bi, b) in f.blocks.iter().enumerate() {
                for (ii, inst) in b.insts.iter().enumerate() {
                    match inst {
                        Inst::Assign {
                            dst,
                            rv: Rvalue::Use(Operand::Local(src)),
                        } if lp.aliases.contains(dst) && lp.aliases.contains(src) => {
                            drop_insts.insert((bi, ii));
                        }
                        Inst::Retain(Operand::Local(l)) | Inst::Release(Operand::Local(l))
                            if lp.aliases.contains(l) =>
                        {
                            drop_insts.insert((bi, ii));
                        }
                        Inst::Call {
                            dst: None,
                            callee: Callee::Rt(RtFn::ListPush),
                            args,
                        } if args.len() == 2
                            && matches!((&args[0], &args[1]), (Operand::Local(l), Operand::Local(v)) if lp.aliases.contains(l) && obj.aliases.contains(v)) =>
                        {
                            drop_insts.insert((bi, ii));
                            let pushes = insert_after.entry((bi, ii)).or_default();
                            for &slot in &slots {
                                let fl = flat_lists[&(rid, slot)];
                                let fv = slot_val_local[&slot];
                                pushes.push(Inst::Call {
                                    dst: None,
                                    callee: Callee::Rt(RtFn::ListPush),
                                    args: vec![Operand::Local(fl), Operand::Local(fv)],
                                });
                            }
                        }
                        _ => {}
                    }
                }
            }

            // Rewrite ListGet + loads.
            for gp in &lp.gets {
                drop_insts.insert((gp.bi, gp.ii));
                let mut slot_tmp: HashMap<i64, LocalId> = HashMap::new();
                let mut get_insts = Vec::new();
                for &slot in &slots {
                    if !gp.loads.iter().any(|&(_, _, s)| s == slot) {
                        continue;
                    }
                    let tmp = f.locals.len();
                    f.locals.push(LocalDecl {
                        ty: Ty::Int,
                        name: None,
                    });
                    slot_tmp.insert(slot, tmp);
                    get_insts.push(Inst::Call {
                        dst: Some(tmp),
                        callee: Callee::Rt(RtFn::ListGet),
                        args: vec![
                            Operand::Local(flat_lists[&(rid, slot)]),
                            gp.idx_op.clone(),
                            gp.line.clone(),
                        ],
                    });
                }
                insert_after
                    .entry((gp.bi, gp.ii))
                    .or_default()
                    .extend(get_insts);

                for &(load_ii, dst, slot) in &gp.loads {
                    replace_inst.insert(
                        (gp.bi, load_ii),
                        Inst::Assign {
                            dst,
                            rv: Rvalue::Use(Operand::Local(slot_tmp[&slot])),
                        },
                    );
                }

                // Drop alias copies and retains/releases of elem aliases.
                for (bi, b) in f.blocks.iter().enumerate() {
                    for (ii, inst) in b.insts.iter().enumerate() {
                        match inst {
                            Inst::Assign {
                                dst,
                                rv: Rvalue::Use(Operand::Local(src)),
                            } if gp.elem_aliases.contains(dst) && gp.elem_aliases.contains(src) => {
                                drop_insts.insert((bi, ii));
                            }
                            Inst::Retain(Operand::Local(l)) | Inst::Release(Operand::Local(l))
                                if gp.elem_aliases.contains(l) =>
                            {
                                drop_insts.insert((bi, ii));
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    if flat_locals_to_init.is_empty() && drop_insts.is_empty() && replace_inst.is_empty() {
        return;
    }

    // Apply all edits in one pass per block.
    for (bi, b) in f.blocks.iter_mut().enumerate() {
        let mut new_insts = Vec::with_capacity(b.insts.len() + 4);
        let mut new_lines = Vec::with_capacity(b.lines.len() + 4);
        if bi == 0 {
            for &fl in &flat_locals_to_init {
                new_insts.push(Inst::Assign {
                    dst: fl,
                    rv: Rvalue::Use(Operand::NullRef),
                });
                new_lines.push(0);
            }
            if let Some(extras) = insert_after.remove(&(0, usize::MAX)) {
                for e in extras {
                    new_insts.push(e);
                    new_lines.push(0);
                }
            }
        }
        for (ii, inst) in b.insts.drain(..).enumerate() {
            let line = b.lines.get(ii).copied().unwrap_or(0);
            if !drop_insts.contains(&(bi, ii)) {
                let final_inst = replace_inst.remove(&(bi, ii)).unwrap_or(inst);
                new_insts.push(final_inst);
                new_lines.push(line);
            }
            if let Some(extras) = insert_after.remove(&(bi, ii)) {
                for e in extras {
                    new_insts.push(e);
                    new_lines.push(line);
                }
            }
        }
        if matches!(b.term, Terminator::Return(_)) {
            for &fl in &flat_locals_to_init {
                new_insts.push(Inst::Release(Operand::Local(fl)));
                new_lines.push(0);
            }
        }
        b.insts = new_insts;
        b.lines = new_lines;
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_get(
    f: &MirFunc,
    get_bi: usize,
    get_ii: usize,
    elem: LocalId,
    elem_aliases: HashSet<LocalId>,
    idx_op: Operand,
    line: Operand,
    nfields: i64,
    stores: &BTreeMap<i64, (usize, Operand)>,
) -> Option<GetPlan> {
    let mut elem_writes = 0usize;
    for (bi, b) in f.blocks.iter().enumerate() {
        for inst in &b.insts {
            if is_null_init(inst, bi) == Some(elem) {
                continue;
            }
            if inst_dst(inst) == Some(elem) {
                elem_writes += 1;
            }
        }
    }
    if elem_writes != 1 {
        return None;
    }

    let mut loads = Vec::new();
    let mut uses = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        if term_uses_local(&b.term, &elem_aliases) {
            return None;
        }
        for (ii, inst) in b.insts.iter().enumerate() {
            if is_null_init(inst, bi).is_some_and(|l| elem_aliases.contains(&l)) {
                continue;
            }
            if bi == get_bi && ii == get_ii {
                continue;
            }
            uses.clear();
            inst_uses(inst, &mut uses);
            let touches_dst = inst_dst(inst).is_some_and(|d| elem_aliases.contains(&d));
            let touches_use = uses.iter().any(|u| elem_aliases.contains(u));
            if !touches_dst && !touches_use {
                continue;
            }
            match inst {
                Inst::Assign {
                    dst,
                    rv: Rvalue::Use(Operand::Local(src)),
                } if elem_aliases.contains(dst) && elem_aliases.contains(src) => {}
                Inst::Retain(Operand::Local(l)) | Inst::Release(Operand::Local(l))
                    if elem_aliases.contains(l) => {}
                Inst::Load {
                    dst,
                    base: Operand::Local(l),
                    offset,
                    ty: Ty::Int,
                } if bi == get_bi && elem_aliases.contains(l) => {
                    let slot = valid_field_off(i64::from(*offset), nfields)?;
                    if !stores.contains_key(&slot) {
                        return None;
                    }
                    loads.push((ii, *dst, slot));
                }
                _ => return None,
            }
        }
    }
    Some(GetPlan {
        bi: get_bi,
        ii: get_ii,
        elem_aliases,
        idx_op,
        line,
        loads,
    })
}
