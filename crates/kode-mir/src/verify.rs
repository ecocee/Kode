//! Sanity checks on MIR. A failure here is a compiler bug, not a user error.

use std::collections::VecDeque;

use crate::ir::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OwnState {
    /// Reference local with `n` outstanding ownerships (1 = the local itself).
    Credits(i32),
    /// Conflicting states at a join; checking disabled for this local.
    Indeterminate,
    /// Not a reference; not tracked.
    NonRef,
}

pub fn verify(p: &MirProgram) -> Result<(), String> {
    if p.entry >= p.funcs.len() {
        return Err("entry function is missing".into());
    }
    for f in &p.funcs {
        verify_func(f, p)?;
    }
    for f in p
        .thunks
        .iter()
        .chain(p.closures.iter())
        .chain(p.fnvals.iter())
    {
        verify_func(f, p)?;
    }
    Ok(())
}

fn local_state_init(f: &MirFunc) -> Vec<OwnState> {
    f.locals
        .iter()
        .map(|l| {
            if l.ty == Ty::Ref {
                OwnState::Credits(1)
            } else {
                OwnState::NonRef
            }
        })
        .collect()
}

fn successors(b: &Block) -> Vec<usize> {
    match &b.term {
        Terminator::Goto(t) => vec![*t],
        Terminator::Branch {
            then_bb, else_bb, ..
        } => vec![*then_bb, *else_bb],
        _ => vec![],
    }
}

fn join_states(a: &[OwnState], b: &[OwnState]) -> Vec<OwnState> {
    let mut out = a.to_vec();
    for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
        out[i] = match (*x, *y) {
            (OwnState::NonRef, _) | (_, OwnState::NonRef) => OwnState::NonRef,
            (OwnState::Indeterminate, _) | (_, OwnState::Indeterminate) => OwnState::Indeterminate,
            (OwnState::Credits(a), OwnState::Credits(b)) => {
                if a == b {
                    OwnState::Credits(a)
                } else {
                    OwnState::Indeterminate
                }
            }
        };
    }
    out
}

#[allow(clippy::needless_range_loop)]
fn verify_func(f: &MirFunc, p: &MirProgram) -> Result<(), String> {
    let nl = f.locals.len();
    let nb = f.blocks.len();

    let check_op = |o: &Operand| -> Result<(), String> {
        match o {
            Operand::Local(i) if *i >= nl => Err(format!("{}: local _{i} does not exist", f.name)),
            Operand::Thunk(i) if *i >= p.thunks.len() => {
                Err(format!("{}: thunk {i} does not exist", f.name))
            }
            Operand::FuncAddr(i) if *i >= p.funcs.len() => {
                Err(format!("{}: function {i} does not exist", f.name))
            }
            Operand::ClosureFn(i) if *i >= p.closures.len() => {
                Err(format!("{}: closure body {i} does not exist", f.name))
            }
            Operand::FnVal(i) if *i >= p.fnvals.len() => {
                Err(format!("{}: function value {i} does not exist", f.name))
            }
            Operand::Str(i) if *i >= p.strings.len() => {
                Err(format!("{}: string #{i} does not exist", f.name))
            }
            _ => Ok(()),
        }
    };

    if f.param_count > nl {
        return Err(format!("{}: more parameters than locals", f.name));
    }

    let mut preds: Vec<Vec<usize>> = vec![vec![]; nb];
    for (bi, b) in f.blocks.iter().enumerate() {
        for s in successors(b) {
            if s < nb {
                preds[s].push(bi);
            }
        }
    }

    let mut in_state: Vec<Option<Vec<OwnState>>> = vec![None; nb];
    let mut out_state: Vec<Option<Vec<OwnState>>> = vec![None; nb];

    if nb > 0 {
        in_state[0] = Some(local_state_init(f));
    }
    for bi in 0..nb {
        if preds[bi].is_empty() && bi != 0 {
            in_state[bi] = Some(local_state_init(f));
        }
    }

    let mut worklist: VecDeque<usize> = VecDeque::new();
    if nb > 0 {
        worklist.push_back(0);
    }
    for bi in 0..nb {
        if preds[bi].is_empty() && bi != 0 {
            worklist.push_back(bi);
        }
    }

    while let Some(bi) = worklist.pop_front() {
        let mut state = match &in_state[bi] {
            Some(s) => s.clone(),
            None => {
                let mut acc: Option<Vec<OwnState>> = None;
                for &pbi in &preds[bi] {
                    if let Some(ps) = &out_state[pbi] {
                        acc = Some(match acc {
                            None => ps.clone(),
                            Some(prev) => join_states(&prev, ps),
                        });
                    }
                }
                match acc {
                    Some(s) => s,
                    None => continue,
                }
            }
        };
        in_state[bi] = Some(state.clone());

        let b = &f.blocks[bi];

        let use_local = |state: &mut Vec<OwnState>, i: usize, bi: usize| -> Result<(), String> {
            if i >= state.len() {
                return Ok(());
            }
            match state[i] {
                OwnState::Credits(n) if n <= 0 => {
                    return Err(format!(
                        "{}: bb{bi} uses local _{i} after it was released",
                        f.name
                    ));
                }
                _ => {}
            }
            Ok(())
        };

        for inst in &b.insts {
            match inst {
                Inst::Assign { dst, rv } => {
                    if *dst >= nl {
                        return Err(format!(
                            "{}: bb{bi} assigns to missing local _{dst}",
                            f.name
                        ));
                    }
                    match rv {
                        Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(_, a) => {
                            if let Operand::Local(i) = a {
                                use_local(&mut state, *i, bi)?;
                            }
                            check_op(a)?;
                        }
                        Rvalue::Binary(_, a, c)
                        | Rvalue::Wrapping(_, a, c)
                        | Rvalue::Overflow(_, a, c) => {
                            for o in [a, c] {
                                if let Operand::Local(i) = o {
                                    use_local(&mut state, *i, bi)?;
                                }
                            }
                            check_op(a)?;
                            check_op(c)?;
                        }
                        Rvalue::Select(c, a, bb) => {
                            for o in [c, a, bb] {
                                if let Operand::Local(i) = o {
                                    use_local(&mut state, *i, bi)?;
                                }
                            }
                            check_op(c)?;
                            check_op(a)?;
                            check_op(bb)?;
                        }
                        Rvalue::CStruct(_, ops) => {
                            for o in ops {
                                if let Operand::Local(i) = o {
                                    use_local(&mut state, *i, bi)?;
                                }
                                check_op(o)?;
                            }
                        }
                        Rvalue::CField(_, _, a) => {
                            if let Operand::Local(i) = a {
                                use_local(&mut state, *i, bi)?;
                            }
                            check_op(a)?;
                        }
                    }
                    if *dst < state.len() && f.locals[*dst].ty == Ty::Ref {
                        state[*dst] = OwnState::Credits(1);
                    }
                }
                Inst::Call { dst, callee, args } => {
                    if let Some(d) = dst {
                        if *d >= nl {
                            return Err(format!("{}: bb{bi} call result _{d} missing", f.name));
                        }
                    }
                    match callee {
                        Callee::Std(i) => {
                            if *i >= p.std_sigs.len() {
                                return Err(format!(
                                    "{}: bb{bi} calls a missing library function",
                                    f.name
                                ));
                            }
                            let sig = &p.std_sigs[*i];
                            if args.len() != sig.params.len() {
                                return Err(format!(
                                    "{}: bb{bi} std call arity mismatch (expected {}, got {})",
                                    f.name,
                                    sig.params.len(),
                                    args.len()
                                ));
                            }
                            let returns_value = sig.ret != Ty::Unit;
                            if returns_value != dst.is_some() {
                                return Err(format!(
                                    "{}: bb{bi} std call result presence mismatch",
                                    f.name
                                ));
                            }
                        }
                        Callee::Rt(r) => {
                            if args.len() != r.arity() {
                                return Err(format!(
                                    "{}: bb{bi} runtime call {:?} arity mismatch (expected {}, got {})",
                                    f.name,
                                    r,
                                    r.arity(),
                                    args.len()
                                ));
                            }
                            if r.returns() != dst.is_some() {
                                return Err(format!(
                                    "{}: bb{bi} runtime call {:?} result presence mismatch",
                                    f.name, r
                                ));
                            }
                        }
                        Callee::User(i) => {
                            if *i >= p.funcs.len() {
                                return Err(format!(
                                    "{}: bb{bi} calls missing function #{i}",
                                    f.name
                                ));
                            }
                        }
                        Callee::Extern(name) => {
                            let Some(sig) = p.externs.iter().find(|e| &e.name == name) else {
                                return Err(format!(
                                    "{}: bb{bi} calls unknown extern `{name}`",
                                    f.name
                                ));
                            };
                            if args.len() != sig.params.len() {
                                return Err(format!(
                                    "{}: bb{bi} extern call `{name}` arity mismatch (expected {}, got {})",
                                    f.name,
                                    sig.params.len(),
                                    args.len()
                                ));
                            }
                            let returns_value = sig.ret != Ty::Unit;
                            if returns_value != dst.is_some() {
                                return Err(format!(
                                    "{}: bb{bi} extern call `{name}` result presence mismatch",
                                    f.name
                                ));
                            }
                        }
                    }
                    for a in args {
                        if let Operand::Local(i) = a {
                            use_local(&mut state, *i, bi)?;
                        }
                        check_op(a)?;
                    }
                    if let Some(d) = dst {
                        if *d < state.len() && f.locals[*d].ty == Ty::Ref {
                            state[*d] = OwnState::Credits(1);
                        }
                    }
                }
                Inst::CallIndirect { dst, callee, args } => {
                    if let Some(d) = dst {
                        if *d >= nl {
                            return Err(format!("{}: bb{bi} call result _{d} missing", f.name));
                        }
                    }
                    if let Operand::Local(i) = callee {
                        use_local(&mut state, *i, bi)?;
                    }
                    check_op(callee)?;
                    for a in args {
                        if let Operand::Local(i) = a {
                            use_local(&mut state, *i, bi)?;
                        }
                        check_op(a)?;
                    }
                    if let Some(d) = dst {
                        if *d < state.len() && f.locals[*d].ty == Ty::Ref {
                            state[*d] = OwnState::Credits(1);
                        }
                    }
                }
                Inst::Load { dst, base, .. } => {
                    if *dst >= nl {
                        return Err(format!(
                            "{}: bb{bi} loads into missing local _{dst}",
                            f.name
                        ));
                    }
                    if let Operand::Local(i) = base {
                        use_local(&mut state, *i, bi)?;
                    }
                    check_op(base)?;
                    if *dst < state.len() && f.locals[*dst].ty == Ty::Ref {
                        state[*dst] = OwnState::Credits(1);
                    }
                }
                Inst::Store { base, value, .. } => {
                    for o in [base, value] {
                        if let Operand::Local(i) = o {
                            use_local(&mut state, *i, bi)?;
                        }
                    }
                    check_op(base)?;
                    check_op(value)?;
                }
                Inst::Retain(a) => {
                    check_retain_release(f, &mut state, a, bi, true)?;
                    check_op(a)?;
                }
                Inst::Release(a) => {
                    check_retain_release(f, &mut state, a, bi, false)?;
                    check_op(a)?;
                }
            }
        }

        match &b.term {
            Terminator::Goto(t) if *t >= nb => {
                return Err(format!("{}: bb{bi} jumps to missing bb{t}", f.name))
            }
            Terminator::Branch {
                cond,
                then_bb,
                else_bb,
            } => {
                if let Operand::Local(i) = cond {
                    use_local(&mut state, *i, bi)?;
                }
                check_op(cond)?;
                if *then_bb >= nb || *else_bb >= nb {
                    return Err(format!("{}: bb{bi} branches to a missing block", f.name));
                }
            }
            Terminator::Return(Some(v)) => {
                if let Operand::Local(i) = v {
                    use_local(&mut state, *i, bi)?;
                }
                check_op(v)?;
            }
            _ => {}
        }

        let new_out = state;
        let changed = match &out_state[bi] {
            None => true,
            Some(prev) => prev != &new_out,
        };
        if changed {
            out_state[bi] = Some(new_out);
            for &s in &successors(b) {
                if s < nb {
                    worklist.push_back(s);
                }
            }
        }
    }

    Ok(())
}

fn operand_is_ref(f: &MirFunc, o: &Operand) -> bool {
    match o {
        Operand::Local(i) => f.locals.get(*i).map(|l| l.ty == Ty::Ref).unwrap_or(false),
        Operand::Str(_) | Operand::NullRef => true,
        _ => false,
    }
}

fn check_retain_release(
    f: &MirFunc,
    state: &mut [OwnState],
    o: &Operand,
    bi: usize,
    is_retain: bool,
) -> Result<(), String> {
    if !operand_is_ref(f, o) {
        return Err(format!(
            "{}: bb{bi} {} on a non-reference value",
            f.name,
            if is_retain { "retain" } else { "release" }
        ));
    }
    if let Operand::Local(i) = o {
        if *i >= state.len() {
            return Ok(());
        }
        if let OwnState::Credits(n) = state[*i] {
            if !is_retain && n <= 0 {
                return Err(format!("{}: bb{bi} releases local _{i} twice", f.name));
            }
        }
        if let OwnState::Credits(n) = state[*i] {
            if is_retain {
                state[*i] = OwnState::Credits(n + 1);
            } else {
                state[*i] = OwnState::Credits(n - 1);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_program(f: MirFunc) -> MirProgram {
        MirProgram {
            funcs: vec![f],
            strings: vec![],
            entry: 0,
            thunks: vec![],
            closures: vec![],
            fnvals: vec![],
            std_sigs: vec![],
            externs: vec![],
            cstructs: vec![],
        }
    }

    fn mk_func(blocks: Vec<Block>, locals: Vec<Ty>) -> MirFunc {
        MirFunc {
            name: "f".to_string(),
            param_count: 0,
            ret: Ty::Unit,
            locals: locals
                .into_iter()
                .map(|ty| LocalDecl { ty, name: None })
                .collect(),
            blocks,
        }
    }

    #[test]
    fn valid_single_block_passes() {
        let f = mk_func(
            vec![Block {
                insts: vec![
                    Inst::Retain(Operand::Local(0)),
                    Inst::Release(Operand::Local(0)),
                    Inst::Release(Operand::Local(0)),
                ],
                lines: vec![0; 3],
                term: Terminator::Return(None),
                term_line: 0,
            }],
            vec![Ty::Ref],
        );
        assert!(verify(&mk_program(f)).is_ok());
    }

    #[test]
    fn double_release_fails() {
        let f = mk_func(
            vec![Block {
                insts: vec![
                    Inst::Release(Operand::Local(0)),
                    Inst::Release(Operand::Local(0)),
                ],
                lines: vec![0; 2],
                term: Terminator::Return(None),
                term_line: 0,
            }],
            vec![Ty::Ref],
        );
        assert!(verify(&mk_program(f)).is_err());
    }

    #[test]
    fn use_after_release_fails() {
        let f = mk_func(
            vec![Block {
                insts: vec![
                    Inst::Release(Operand::Local(0)),
                    Inst::Assign {
                        dst: 1,
                        rv: Rvalue::Use(Operand::Local(0)),
                    },
                ],
                lines: vec![0; 2],
                term: Terminator::Return(None),
                term_line: 0,
            }],
            vec![Ty::Ref, Ty::Ref],
        );
        assert!(verify(&mk_program(f)).is_err());
    }

    #[test]
    fn abi_mismatch_fails() {
        let f = mk_func(
            vec![Block {
                insts: vec![Inst::Call {
                    dst: None,
                    callee: Callee::Rt(RtFn::PrintInt),
                    args: vec![],
                }],
                lines: vec![0],
                term: Terminator::Return(None),
                term_line: 0,
            }],
            vec![],
        );
        assert!(verify(&mk_program(f)).is_err());
    }

    #[test]
    fn release_on_scalar_fails() {
        let f = mk_func(
            vec![Block {
                insts: vec![Inst::Release(Operand::Local(0))],
                lines: vec![0],
                term: Terminator::Return(None),
                term_line: 0,
            }],
            vec![Ty::Int],
        );
        assert!(verify(&mk_program(f)).is_err());
    }

    #[test]
    fn unreachable_block_checked() {
        let f = mk_func(
            vec![
                Block {
                    insts: vec![],
                    lines: vec![],
                    term: Terminator::Return(None),
                    term_line: 0,
                },
                Block {
                    insts: vec![
                        Inst::Release(Operand::Local(0)),
                        Inst::Release(Operand::Local(0)),
                    ],
                    lines: vec![0; 2],
                    term: Terminator::Return(None),
                    term_line: 0,
                },
            ],
            vec![Ty::Ref],
        );
        assert!(verify(&mk_program(f)).is_err());
    }
}
