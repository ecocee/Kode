//! Scoped bump-arena placement for non-escaping plain scalar classes
//! (ADR 0069 Phase 2).
//!
//! For any `rt::ObjNewClass(nfields, 0, class_id, 0)` allocation inside a
//! function `f` whose object never escapes `f` (only used in `store`/`load`,
//! `retain`/`release`, local alias copies, or stored into local non-escaping
//! lists created by `rt::ListNew(1)` whose elements also never escape), this
//! pass creates one function-scoped growable bump arena in `bb0`, rewrites
//! eligible allocations to `rt::ArenaAllocClass(arena, ...)`, and emits
//! `rt::ArenaDrop(arena)` before every `return`.
//!
//! Objects allocated in the arena carry `rc = -1`, so `kode_retain` and
//! `kode_release` are guaranteed no-ops and the entire slab set is reclaimed in
//! O(chunks) at function exit. Any potential escape bails out conservatively.

use std::collections::{HashMap, HashSet};

use crate::ir::*;

pub fn arena_allocate_non_escaping(f: &mut MirFunc) {
    let mut allocs = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, inst) in b.insts.iter().enumerate() {
            if let Inst::Call {
                dst: Some(dst),
                callee: Callee::Rt(RtFn::ObjNewClass),
                args,
            } = inst
            {
                if matches!(
                    args.as_slice(),
                    [
                        Operand::Int(1..=64),
                        Operand::Int(0),
                        Operand::Int(_),
                        Operand::Int(0)
                    ]
                ) {
                    allocs.push((bi, ii, *dst));
                }
            }
        }
    }
    if allocs.is_empty() {
        return;
    }

    // Index all local `rt::ListNew(1)` lists that do not escape `f`.
    let non_escaping_lists = find_non_escaping_lists(f);

    let mut rewrite_sites: Vec<(usize, usize)> = Vec::new();
    for (abi, aii, alloc_local) in allocs {
        let aliases = collect_aliases(f, alloc_local);
        if obj_escapes(f, abi, aii, &aliases, &non_escaping_lists) {
            continue;
        }
        rewrite_sites.push((abi, aii));
    }

    if rewrite_sites.is_empty() {
        return;
    }

    // Allocate one arena local in `bb0` and drop it before every `return`.
    let arena_local = f.locals.len();
    f.locals.push(LocalDecl {
        ty: Ty::Int,
        name: None,
    });

    for (bi, ii) in rewrite_sites {
        let Inst::Call { dst, args, .. } = &f.blocks[bi].insts[ii] else {
            continue;
        };
        let mut new_args = Vec::with_capacity(5);
        new_args.push(Operand::Local(arena_local));
        new_args.extend(args.iter().cloned());
        f.blocks[bi].insts[ii] = Inst::Call {
            dst: *dst,
            callee: Callee::Rt(RtFn::ArenaAllocClass),
            args: new_args,
        };
    }

    if let Some(bb0) = f.blocks.first_mut() {
        bb0.insts.insert(
            0,
            Inst::Call {
                dst: Some(arena_local),
                callee: Callee::Rt(RtFn::ArenaNew),
                args: Vec::new(),
            },
        );
        bb0.lines.insert(0, 0);
    }

    for b in &mut f.blocks {
        if matches!(b.term, Terminator::Return(_)) {
            b.insts.push(Inst::Call {
                dst: None,
                callee: Callee::Rt(RtFn::ArenaDrop),
                args: vec![Operand::Local(arena_local)],
            });
            b.lines.push(0);
        }
    }
}

fn find_non_escaping_lists(f: &MirFunc) -> HashSet<LocalId> {
    let mut safe_list_locals = HashSet::new();
    let mut roots = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, inst) in b.insts.iter().enumerate() {
            if let Inst::Call {
                dst: Some(dst),
                callee: Callee::Rt(RtFn::ListNew),
                args,
            } = inst
            {
                if matches!(args.as_slice(), [Operand::Int(1)]) {
                    roots.push((bi, ii, *dst));
                }
            }
        }
    }
    for (nbi, nii, root) in roots {
        let aliases = collect_aliases(f, root);
        let mut ok = true;
        for (bi, b) in f.blocks.iter().enumerate() {
            if term_uses_any(&b.term, &aliases) {
                ok = false;
                break;
            }
            for (ii, inst) in b.insts.iter().enumerate() {
                if bi == nbi && ii == nii {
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
                        dst: None,
                        callee: Callee::Rt(RtFn::ListPush),
                        args,
                    } if args.len() == 2
                        && matches!(&args[0], Operand::Local(l) if aliases.contains(l)) => {}
                    Inst::Call {
                        dst: Some(_),
                        callee: Callee::Rt(RtFn::ListLen),
                        args,
                    } if args.len() == 1
                        && matches!(&args[0], Operand::Local(l) if aliases.contains(l)) => {}
                    Inst::Call {
                        dst: Some(elem),
                        callee: Callee::Rt(RtFn::ListGet),
                        args,
                    } if args.len() == 3
                        && matches!(&args[0], Operand::Local(l) if aliases.contains(l)) =>
                    {
                        // Element read from a non-escaping list must itself not escape.
                        let elem_aliases = collect_aliases(f, *elem);
                        if obj_escapes(f, bi, ii, &elem_aliases, &HashSet::new()) {
                            ok = false;
                            break;
                        }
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
        if ok {
            safe_list_locals.extend(aliases);
        }
    }
    safe_list_locals
}

fn obj_escapes(
    f: &MirFunc,
    def_bi: usize,
    def_ii: usize,
    aliases: &HashSet<LocalId>,
    non_escaping_lists: &HashSet<LocalId>,
) -> bool {
    for (bi, b) in f.blocks.iter().enumerate() {
        if term_uses_any(&b.term, aliases) {
            return true;
        }
        for (ii, inst) in b.insts.iter().enumerate() {
            if bi == def_bi && ii == def_ii {
                continue;
            }
            if bi == 0
                && matches!(inst, Inst::Assign { dst, rv: Rvalue::Use(Operand::NullRef) } if aliases.contains(dst))
            {
                continue;
            }
            let touches_dst = inst_dst(inst).is_some_and(|d| aliases.contains(&d));
            let touches_use = inst_mentions_any(inst, aliases);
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
                Inst::Load {
                    base: Operand::Local(l),
                    ..
                } if aliases.contains(l) => {}
                Inst::Store {
                    base: Operand::Local(l),
                    value,
                    ..
                } if aliases.contains(l)
                    && !matches!(value, Operand::Local(v) if aliases.contains(v)) => {}
                Inst::Call {
                    dst: None,
                    callee: Callee::Rt(RtFn::ListPush),
                    args,
                } if args.len() == 2
                    && matches!(
                        (&args[0], &args[1]),
                        (Operand::Local(lst), Operand::Local(val))
                            if non_escaping_lists.contains(lst) && aliases.contains(val)
                    ) => {}
                _ => return true,
            }
        }
    }
    false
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

fn term_uses_any(term: &Terminator, set: &HashSet<LocalId>) -> bool {
    match term {
        Terminator::Return(Some(Operand::Local(l)))
        | Terminator::Branch {
            cond: Operand::Local(l),
            ..
        } => set.contains(l),
        _ => false,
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
