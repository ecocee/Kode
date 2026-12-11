//! Sanity checks on MIR. A failure here is a compiler bug, not a user error.
//!
//! This pass verifies structural correctness (existing), ownership state and
//! retain/release balance within a block, and consistency of runtime calls with
//! the runtime ABI contract (argument counts and result presence).

use std::collections::HashSet;

use crate::ir::*;

pub fn verify(p: &MirProgram) -> Result<(), String> {
    if p.entry >= p.funcs.len() {
        return Err("entry function is missing".into());
    }
    for f in &p.funcs {
        verify_func(f, p)?;
    }
    // Also verify thunks, closures, fnvals.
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
    for (bi, b) in f.blocks.iter().enumerate() {
        // Ownership state within this block: locals that have been released
        // and not reassigned since.
        let mut released: HashSet<usize> = HashSet::new();

        for inst in &b.insts {
            match inst {
                Inst::Assign { dst, rv } => {
                    if *dst >= nl {
                        return Err(format!(
                            "{}: bb{bi} assigns to missing local _{dst}",
                            f.name
                        ));
                    }
                    // Check operands used in the rvalue.
                    match rv {
                        Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(_, a) => {
                            check_use(f, &mut released, a, bi)?;
                            check_op(a)?;
                        }
                        Rvalue::Binary(_, a, c) => {
                            check_use(f, &mut released, a, bi)?;
                            check_use(f, &mut released, c, bi)?;
                            check_op(a)?;
                            check_op(c)?;
                        }
                        Rvalue::Select(c, a, bb) => {
                            check_use(f, &mut released, c, bi)?;
                            check_use(f, &mut released, a, bi)?;
                            check_use(f, &mut released, bb, bi)?;
                            check_op(c)?;
                            check_op(a)?;
                            check_op(bb)?;
                        }
                    }
                    // Reassignment clears a prior release of this local.
                    released.remove(dst);
                }
                Inst::Call { dst, callee, args } => {
                    if let Some(d) = dst {
                        if *d >= nl {
                            return Err(format!("{}: bb{bi} call result _{d} missing", f.name));
                        }
                    }
                    // Runtime ABI contract: argument count and result presence.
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
                            // dst presence must match return type.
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
                    }
                    for a in args {
                        check_use(f, &mut released, a, bi)?;
                        check_op(a)?;
                    }
                    if let Some(d) = dst {
                        released.remove(d);
                    }
                }
                Inst::CallIndirect { dst, callee, args } => {
                    if let Some(d) = dst {
                        if *d >= nl {
                            return Err(format!("{}: bb{bi} call result _{d} missing", f.name));
                        }
                    }
                    check_use(f, &mut released, callee, bi)?;
                    check_op(callee)?;
                    for a in args {
                        check_use(f, &mut released, a, bi)?;
                        check_op(a)?;
                    }
                }
                Inst::Load { dst, base, .. } => {
                    if *dst >= nl {
                        return Err(format!(
                            "{}: bb{bi} loads into missing local _{dst}",
                            f.name
                        ));
                    }
                    check_use(f, &mut released, base, bi)?;
                    check_op(base)?;
                    released.remove(dst);
                }
                Inst::Store { base, value, .. } => {
                    check_use(f, &mut released, base, bi)?;
                    check_use(f, &mut released, value, bi)?;
                    check_op(base)?;
                    check_op(value)?;
                }
                Inst::Retain(a) => {
                    check_retain_release(f, &mut released, a, bi, true)?;
                    check_op(a)?;
                }
                Inst::Release(a) => {
                    check_retain_release(f, &mut released, a, bi, false)?;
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
                check_use(f, &mut released, cond, bi)?;
                check_op(cond)?;
                if *then_bb >= nb || *else_bb >= nb {
                    return Err(format!("{}: bb{bi} branches to a missing block", f.name));
                }
            }
            Terminator::Return(Some(v)) => {
                check_use(f, &mut released, v, bi)?;
                check_op(v)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn check_use(
    f: &MirFunc,
    released: &mut HashSet<usize>,
    o: &Operand,
    bi: usize,
) -> Result<(), String> {
    if let Operand::Local(i) = o {
        if released.contains(i) {
            return Err(format!(
                "{}: bb{bi} uses local _{i} after it was released",
                f.name
            ));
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
    released: &mut HashSet<usize>,
    o: &Operand,
    bi: usize,
    is_retain: bool,
) -> Result<(), String> {
    // Retain/release only apply to heap (Ref) values.
    if !operand_is_ref(f, o) {
        return Err(format!(
            "{}: bb{bi} {} on a non-reference value",
            f.name,
            if is_retain { "retain" } else { "release" }
        ));
    }
    if let Operand::Local(i) = o {
        if is_retain {
            // Retaining a released local is invalid.
            if released.contains(i) {
                return Err(format!(
                    "{}: bb{bi} retains local _{i} after release",
                    f.name
                ));
            }
        } else {
            // Double release within the same block is invalid.
            if released.contains(i) {
                return Err(format!("{}: bb{bi} releases local _{i} twice", f.name));
            }
            released.insert(*i);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_program() -> MirProgram {
        MirProgram {
            funcs: vec![MirFunc {
                name: "main".into(),
                param_count: 0,
                ret: Ty::Unit,
                locals: vec![],
                blocks: vec![Block {
                    insts: vec![],
                    term: Terminator::Return(None),
                }],
            }],
            strings: vec![],
            entry: 0,
            thunks: vec![],
            closures: vec![],
            fnvals: vec![],
            std_sigs: vec![],
        }
    }

    #[test]
    fn valid_minimal_program_passes() {
        assert!(verify(&minimal_program()).is_ok());
    }

    #[test]
    fn seeded_release_on_scalar_fails() {
        let mut p = minimal_program();
        p.funcs[0].locals.push(LocalDecl {
            ty: Ty::Int,
            name: None,
        });
        p.funcs[0].blocks[0]
            .insts
            .push(Inst::Release(Operand::Local(0)));
        let err = verify(&p).unwrap_err();
        assert!(err.contains("non-reference"), "got: {err}");
    }

    #[test]
    fn seeded_double_release_fails() {
        let mut p = minimal_program();
        p.funcs[0].locals.push(LocalDecl {
            ty: Ty::Ref,
            name: None,
        });
        p.funcs[0].blocks[0]
            .insts
            .push(Inst::Release(Operand::Local(0)));
        p.funcs[0].blocks[0]
            .insts
            .push(Inst::Release(Operand::Local(0)));
        let err = verify(&p).unwrap_err();
        assert!(err.contains("twice"), "got: {err}");
    }

    #[test]
    fn seeded_rt_arity_mismatch_fails() {
        let mut p = minimal_program();
        p.funcs[0].blocks[0].insts.push(Inst::Call {
            dst: None,
            callee: Callee::Rt(RtFn::PrintInt),
            args: vec![],
        });
        let err = verify(&p).unwrap_err();
        assert!(err.contains("arity mismatch"), "got: {err}");
    }

    #[test]
    fn seeded_use_after_release_fails() {
        let mut p = minimal_program();
        p.funcs[0].locals.push(LocalDecl {
            ty: Ty::Ref,
            name: None,
        });
        p.funcs[0].blocks[0]
            .insts
            .push(Inst::Release(Operand::Local(0)));
        p.funcs[0].blocks[0].insts.push(Inst::Assign {
            dst: 1usize,
            rv: Rvalue::Use(Operand::Local(0)),
        });
        // need local 1 to exist
        p.funcs[0].locals.push(LocalDecl {
            ty: Ty::Ref,
            name: None,
        });
        let err = verify(&p).unwrap_err();
        assert!(err.contains("after it was released"), "got: {err}");
    }
}
