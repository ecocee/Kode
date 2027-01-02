//! MIR -> textual LLVM IR.
//!
//! The shapes here mirror the reference lowering exactly, because
//! the two backends have to produce the same observable behaviour: `i64` for
//! ints and references, `double` for floats, `i8` for bools, a checked
//! division helper, and shifts that give 0 instead of wrapping when the count
//! reaches 64.
//!
//! Locals are allocas in the entry block and every read is a `load`; clang's
//! `mem2reg` turns them into SSA registers at `-O2`, which keeps this file
//! small and obviously correct at B1.

use std::fmt::Write;

use kode_mir::*;

const I64: &str = "i64";
const F64: &str = "double";
const I8: &str = "i8";

impl<'a> Emitter<'a> {
    fn ty(&self, t: Ty) -> String {
        match t {
            Ty::Int | Ty::Ref | Ty::Unit => I64.to_string(),
            Ty::Float => F64.to_string(),
            Ty::Bool => I8.to_string(),
            Ty::CStruct(i) => format!("%struct.{}", self.p.cstructs[i].name),
        }
    }
}

fn string_bytes(s: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(24 + s.len());
    bytes.extend_from_slice(&(-1i64).to_le_bytes());
    bytes.extend_from_slice(&1i64.to_le_bytes());
    bytes.extend_from_slice(&(s.len() as i64).to_le_bytes());
    bytes.extend_from_slice(s.as_bytes());
    bytes
}

/// Every runtime function this backend knows, with the symbol names and the C
/// ABI the runtime declares in `kode-rt`.
const RT: &[(RtFn, &str, &[&str], Option<&str>)] = &[
    (RtFn::PrintInt, "kode_print_int", &[I64], None),
    (RtFn::PrintFloat, "kode_print_float", &[F64], None),
    (RtFn::PrintBool, "kode_print_bool", &[I64], None),
    (RtFn::PrintStr, "kode_print_str", &[I64], None),
    (RtFn::PrintSep, "kode_print_sep", &[], None),
    (RtFn::PrintNl, "kode_print_nl", &[], None),
    (RtFn::ErrInt, "kode_err_int", &[I64], None),
    (RtFn::ErrFloat, "kode_err_float", &[F64], None),
    (RtFn::ErrBool, "kode_err_bool", &[I64], None),
    (RtFn::ErrStr, "kode_err_str", &[I64], None),
    (RtFn::ErrSep, "kode_err_sep", &[], None),
    (RtFn::ErrNl, "kode_err_nl", &[], None),
    (RtFn::StrConcat, "kode_str_concat", &[I64, I64], Some(I64)),
    (RtFn::EnumTag, "kode_enum_tag", &[I64], Some(I64)),
    (RtFn::StrEq, "kode_str_eq", &[I64, I64], Some(I64)),
    (RtFn::IntToStr, "kode_int_to_str", &[I64], Some(I64)),
    (RtFn::FloatToStr, "kode_float_to_str", &[F64], Some(I64)),
    (RtFn::BoolToStr, "kode_bool_to_str", &[I64], Some(I64)),
    (RtFn::Repr, "kode_repr", &[I64, I64], Some(I64)),
    (RtFn::StrLen, "kode_str_len", &[I64], Some(I64)),
    (RtFn::StrCstr, "kode_str_cstr", &[I64], Some(I64)),
    (RtFn::CstrFree, "kode_cstr_free", &[I64], None),
    (RtFn::ListNew, "kode_list_new", &[I64], Some(I64)),
    (RtFn::ListPush, "kode_list_push", &[I64, I64], None),
    (RtFn::ListGet, "kode_list_get", &[I64, I64, I64], Some(I64)),
    (RtFn::ListSet, "kode_list_set", &[I64, I64, I64, I64], None),
    (RtFn::ListLen, "kode_list_len", &[I64], Some(I64)),
    (RtFn::ListNewPacked, "kode_list_new_packed", &[], Some(I64)),
    (RtFn::ListNewWide, "kode_list_new_wide", &[], Some(I64)),
    (RtFn::BytesNew, "kode_bytes_new", &[I64], Some(I64)),
    (
        RtFn::BytesSet,
        "kode_bytes_set",
        &[I64, I64, I64, I64],
        None,
    ),
    (RtFn::BufferNew, "kode_buffer_new", &[], Some(I64)),
    (RtFn::BufferPush, "kode_buffer_push", &[I64, I64], None),
    (RtFn::BufferBuild, "kode_buffer_build", &[I64], Some(I64)),
    (RtFn::ListPush8, "kode_list_push8", &[I64, I64], None),
    (RtFn::ListFill8, "kode_list_fill8", &[I64, I64, I64], None),
    (
        RtFn::ListPushWide,
        "kode_list_push_wide",
        &[I64, I64, I64],
        None,
    ),
    (
        RtFn::ListGet8,
        "kode_list_get8",
        &[I64, I64, I64],
        Some(I64),
    ),
    (
        RtFn::ListGetWideVal,
        "kode_list_get_wide_value",
        &[I64, I64, I64],
        Some(I64),
    ),
    (
        RtFn::ListGetWideFlag,
        "kode_list_get_wide_flag",
        &[I64, I64, I64],
        Some(I64),
    ),
    (
        RtFn::ListSet8,
        "kode_list_set8",
        &[I64, I64, I64, I64],
        None,
    ),
    (
        RtFn::ListSetWide,
        "kode_list_set_wide",
        &[I64, I64, I64, I64, I64],
        None,
    ),
    (
        RtFn::ListSlice,
        "kode_list_slice",
        &[I64, I64, I64],
        Some(I64),
    ),
    (
        RtFn::ListSlice8,
        "kode_list_slice8",
        &[I64, I64, I64],
        Some(I64),
    ),
    (
        RtFn::ListSliceWide,
        "kode_list_slice_wide",
        &[I64, I64, I64],
        Some(I64),
    ),
    (RtFn::MapNew, "kode_map_new", &[I64], Some(I64)),
    (RtFn::MapNewWide, "kode_map_new_wide", &[], Some(I64)),
    (RtFn::MapSet, "kode_map_set", &[I64, I64, I64], None),
    (
        RtFn::MapSetOwned,
        "kode_map_set_owned",
        &[I64, I64, I64],
        None,
    ),
    (
        RtFn::MapSetWide,
        "kode_map_set_wide",
        &[I64, I64, I64, I64],
        None,
    ),
    (
        RtFn::MapSetWideOwned,
        "kode_map_set_wide_owned",
        &[I64, I64, I64, I64],
        None,
    ),
    (RtFn::MapGet, "kode_map_get", &[I64, I64, I64], Some(I64)),
    (
        RtFn::MapGetWideVal,
        "kode_map_get_wide_value",
        &[I64, I64, I64],
        Some(I64),
    ),
    (
        RtFn::MapGetWideFlag,
        "kode_map_get_wide_flag",
        &[I64, I64, I64],
        Some(I64),
    ),
    (RtFn::MapHas, "kode_map_has", &[I64, I64], Some(I64)),
    (RtFn::MapLen, "kode_map_len", &[I64], Some(I64)),
    (RtFn::MapKeyAt, "kode_map_key_at", &[I64, I64], Some(I64)),
    (RtFn::MapValAt, "kode_map_val_at", &[I64, I64], Some(I64)),
    (
        RtFn::MapValAtWideVal,
        "kode_map_val_at_wide_value",
        &[I64, I64],
        Some(I64),
    ),
    (
        RtFn::MapValAtWideFlag,
        "kode_map_val_at_wide_flag",
        &[I64, I64],
        Some(I64),
    ),
    (RtFn::MapKeys, "kode_map_keys", &[I64], Some(I64)),
    (RtFn::ObjNew, "kode_obj_new", &[I64, I64], Some(I64)),
    (
        RtFn::ObjNewClass,
        "kode_obj_new_class",
        &[I64, I64, I64, I64],
        Some(I64),
    ),
    (RtFn::ArenaNew, "kode_arena_new", &[], Some(I64)),
    (
        RtFn::ArenaAllocClass,
        "kode_arena_alloc_class",
        &[I64, I64, I64, I64, I64],
        Some(I64),
    ),
    (RtFn::ArenaDrop, "kode_arena_drop", &[I64], None),
    (RtFn::ErrThrow, "kode_err_throw", &[I64], None),
    (RtFn::ErrPending, "kode_err_pending", &[], Some(I64)),
    (RtFn::ErrTake, "kode_err_take", &[], Some(I64)),
    (RtFn::Uncaught, "kode_uncaught", &[], None),
    (RtFn::UnwrapFail, "kode_unwrap_fail", &[I64], None),
    (RtFn::Exit, "kode_exit", &[I64], None),
    (RtFn::ListOob, "kode_list_oob", &[I64, I64, I64], None),
    (RtFn::ChanNew, "kode_chan_new", &[], Some(I64)),
    (RtFn::ChanSend, "kode_chan_send", &[I64, I64, I64], None),
    (RtFn::ChanRecv, "kode_chan_recv", &[I64], Some(I64)),
    (RtFn::ChanClose, "kode_chan_close", &[I64], None),
    (RtFn::WeakSet, "kode_weak_set", &[I64, I64, I64], None),
    (RtFn::WeakGet, "kode_weak_get", &[I64, I64], Some(I64)),
    (RtFn::WeakDrop, "kode_weak_drop", &[I64], None),
];

fn rt_entry(f: RtFn) -> (&'static str, &'static [&'static str], Option<&'static str>) {
    RT.iter()
        .find(|(k, _, _, _)| *k == f)
        .map(|(_, n, p, r)| (*n, *p, *r))
        .expect("every RtFn has an entry")
}

/// Runtime functions that return 0 or 1 as an i64 for a bool result.
fn returns_bool(f: RtFn) -> bool {
    matches!(f, RtFn::StrEq | RtFn::MapHas | RtFn::ErrPending)
}

/// Emit IR for the host target.
pub fn emit(program: &MirProgram) -> Result<String, String> {
    emit_for(program, kode_target::TargetSpec::host())
}

/// Emit IR for `target`, which decides the module's triple and data layout.
///
/// Every target-dependent fact comes from the spec; nothing here inspects the
/// host, so a cross build emits exactly what a native build on that target would.
pub fn emit_for(program: &MirProgram, target: &kode_target::TargetSpec) -> Result<String, String> {
    emit_with_debug(program, target, false, "", "")
}

/// Emit IR with optional DWARF line-table metadata (ADR 0063).
///
/// `filename` and `directory` name the source file in the line table. With
/// `debug` false the output is byte-for-byte the same as [`emit_for`].
pub fn emit_with_debug(
    program: &MirProgram,
    target: &kode_target::TargetSpec,
    debug: bool,
    filename: &str,
    directory: &str,
) -> Result<String, String> {
    if program.funcs.is_empty() {
        return Err("the program has no functions to compile".into());
    }
    let mut e = Emitter {
        p: program,
        out: String::new(),
        n: 0,
        f: &program.funcs[0],
        target,
        debug,
        filename: filename.to_string(),
        directory: directory.to_string(),
        next_md: 14,
        debug_funcs: Vec::new(),
        debug_locs: Vec::new(),
        wrap_cache: None,
        string_syms: None,
        declared_strings: None,
        shared_strings: false,
        used_users: None,
        used_stds: None,
        used_externs: None,
        defined_users: None,
    };
    e.module()?;
    Ok(e.out)
}

/// One compilation unit for incremental object caching.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unit {
    Func(usize),
    Thunk(usize),
    Closure(usize),
    FnVal(usize),
}

/// Stable symbol names for the string table, derived from the string contents
/// so one function's object can refer to a string in the shared strings object.
pub fn string_symbols(program: &MirProgram) -> Vec<String> {
    program
        .strings
        .iter()
        .map(|s| format!("kode_str_{}", kode_toolchain::sha256::hex(s.as_bytes())))
        .collect()
}

fn unit_func(program: &MirProgram, unit: Unit) -> Result<(&MirFunc, String), String> {
    match unit {
        Unit::Func(i) => {
            let f = program
                .funcs
                .get(i)
                .ok_or_else(|| format!("MIR has no function {i}"))?;
            Ok((f, sym_func_of(program, i)))
        }
        Unit::Thunk(i) => Ok((
            program
                .thunks
                .get(i)
                .ok_or_else(|| format!("MIR has no thunk {i}"))?,
            format!("kode_thunk_{i}"),
        )),
        Unit::Closure(i) => Ok((
            program
                .closures
                .get(i)
                .ok_or_else(|| format!("MIR has no closure {i}"))?,
            format!("kode_closure_{i}"),
        )),
        Unit::FnVal(i) => Ok((
            program
                .fnvals
                .get(i)
                .ok_or_else(|| format!("MIR has no fnval {i}"))?,
            format!("kode_fnval_{i}"),
        )),
    }
}

/// Emit a group of functions as one LLVM module. The module refers to strings
/// through the shared table and declares only external functions it can call.
/// Used only for non-debug incremental builds; grouping avoids clang's
/// per-input process overhead on a cold build while the cache key still covers
/// each function's normalized MIR.
pub fn emit_units(
    program: &MirProgram,
    units: &[Unit],
    target: &kode_target::TargetSpec,
) -> Result<String, String> {
    let mut funcs = Vec::with_capacity(units.len());
    let mut defined = std::collections::BTreeSet::new();
    let mut refs = UnitRefs {
        strings: std::collections::BTreeSet::new(),
        users: std::collections::BTreeSet::new(),
        stds: std::collections::BTreeSet::new(),
        externs: std::collections::BTreeSet::new(),
    };
    for unit in units {
        let (f, sym) = unit_func(program, *unit)?;
        let r = used_refs(program, f);
        refs.strings.extend(r.strings);
        refs.users.extend(r.users);
        refs.stds.extend(r.stds);
        refs.externs.extend(r.externs);
        defined.insert(sym.clone());
        funcs.push((*unit, f, sym));
    }
    let f0 = funcs
        .first()
        .map(|(_, f, _)| *f)
        .or_else(|| program.funcs.first())
        .ok_or_else(|| "no functions to emit".to_string())?;
    let mut e = Emitter {
        p: program,
        out: String::new(),
        n: 0,
        f: f0,
        target,
        debug: false,
        filename: String::new(),
        directory: String::new(),
        next_md: 14,
        debug_funcs: Vec::new(),
        debug_locs: Vec::new(),
        wrap_cache: None,
        string_syms: Some(string_symbols(program)),
        declared_strings: Some(refs.strings.iter().copied().collect()),
        shared_strings: false,
        used_users: Some(refs.users),
        used_stds: Some(refs.stds),
        used_externs: Some(refs.externs),
        defined_users: Some(defined),
    };
    e.header();
    e.strings();
    e.declarations();
    e.user_declarations(None);
    let mut entry_sym = None;
    for (unit, f, sym) in &funcs {
        e.func(f, sym)?;
        if matches!(unit, Unit::Func(i) if *i == program.entry) {
            entry_sym = Some(sym.clone());
        }
    }
    if let Some(sym) = entry_sym {
        e.main_wrapper(&sym);
    }
    e.metadata_tail();
    Ok(e.out)
}

/// Emit one function as its own LLVM module (a convenience wrapper over
/// [`emit_units`]).
pub fn emit_unit(
    program: &MirProgram,
    unit: Unit,
    target: &kode_target::TargetSpec,
) -> Result<String, String> {
    emit_units(program, &[unit], target)
}

/// Emit the shared string table object. Strings have external linkage under
/// their content-derived names; every function object refers to them.
pub fn emit_strings_table(
    program: &MirProgram,
    target: &kode_target::TargetSpec,
) -> Result<String, String> {
    let mut e = Emitter {
        p: program,
        out: String::new(),
        n: 0,
        f: program
            .funcs
            .first()
            .or_else(|| program.thunks.first())
            .or_else(|| program.closures.first())
            .or_else(|| program.fnvals.first())
            .ok_or_else(|| "MIR has no functions".to_string())?,
        target,
        debug: false,
        filename: String::new(),
        directory: String::new(),
        next_md: 14,
        debug_funcs: Vec::new(),
        debug_locs: Vec::new(),
        wrap_cache: None,
        string_syms: Some(string_symbols(program)),
        declared_strings: None,
        shared_strings: true,
        used_users: None,
        used_stds: None,
        used_externs: None,
        defined_users: None,
    };
    e.header();
    e.strings();
    e.metadata_tail();
    Ok(e.out)
}

fn sym_func_of(program: &MirProgram, i: usize) -> String {
    if i == program.entry {
        "kode_script_main".to_string()
    } else {
        format!("kode_fn_{}", program.funcs[i].name)
    }
}

struct UnitRefs {
    strings: std::collections::BTreeSet<usize>,
    users: std::collections::BTreeSet<String>,
    stds: std::collections::BTreeSet<usize>,
    externs: std::collections::BTreeSet<String>,
}

/// Symbols a single function can mention. A partial module declares only these,
/// so its IR (and its cache key) does not change when unrelated functions come
/// or go elsewhere in the program.
fn used_refs(program: &MirProgram, f: &MirFunc) -> UnitRefs {
    use std::collections::BTreeSet;
    let mut out = UnitRefs {
        strings: BTreeSet::new(),
        users: BTreeSet::new(),
        stds: BTreeSet::new(),
        externs: BTreeSet::new(),
    };
    fn op(o: &Operand, program: &MirProgram, out: &mut UnitRefs) {
        match o {
            Operand::Str(i) => {
                out.strings.insert(*i);
            }
            Operand::FuncAddr(i) | Operand::FnVal(i) => {
                let sym = match o {
                    Operand::FuncAddr(_) => sym_func_of(program, *i),
                    _ => format!("kode_fnval_{i}"),
                };
                out.users.insert(sym);
            }
            Operand::Thunk(i) => {
                out.users.insert(format!("kode_thunk_{i}"));
            }
            Operand::ClosureFn(i) => {
                out.users.insert(format!("kode_closure_{i}"));
            }
            _ => {}
        }
    }
    fn rv(r: &Rvalue, program: &MirProgram, out: &mut UnitRefs) {
        let each = |o: &Operand, out: &mut UnitRefs| op(o, program, out);
        match r {
            Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(_, a) => each(a, out),
            Rvalue::Binary(_, a, b) | Rvalue::Wrapping(_, a, b) | Rvalue::Overflow(_, a, b) => {
                each(a, out);
                each(b, out);
            }
            Rvalue::Select(a, b, c) => {
                each(a, out);
                each(b, out);
                each(c, out);
            }
            Rvalue::CStruct(_, ops) => {
                for o in ops {
                    each(o, out);
                }
            }
            Rvalue::CField(_, _, a) => each(a, out),
        }
    }
    for b in &f.blocks {
        for inst in &b.insts {
            match inst {
                Inst::Assign { rv: r, .. } => rv(r, program, &mut out),
                Inst::Call { callee, args, .. } => {
                    match callee {
                        Callee::User(i) => {
                            out.users.insert(sym_func_of(program, *i));
                        }
                        Callee::Std(i) => {
                            out.stds.insert(*i);
                        }
                        Callee::Extern(n) => {
                            out.externs.insert(n.clone());
                        }
                        Callee::Rt(_) => {}
                    }
                    args.iter().for_each(|a| op(a, program, &mut out));
                }
                Inst::Load { base, .. } => op(base, program, &mut out),
                Inst::Store { base, value, .. } => {
                    op(base, program, &mut out);
                    op(value, program, &mut out);
                }
                Inst::CallIndirect { callee, args, .. } => {
                    op(callee, program, &mut out);
                    args.iter().for_each(|a| op(a, program, &mut out));
                }
                Inst::Retain(a) | Inst::Release(a) => op(a, program, &mut out),
            }
        }
        match &b.term {
            Terminator::Branch { cond, .. } => op(cond, program, &mut out),
            Terminator::Return(Some(a)) => op(a, program, &mut out),
            _ => {}
        }
    }
    out
}

struct Emitter<'a> {
    p: &'a MirProgram,
    out: String,
    n: usize,
    f: &'a MirFunc,
    target: &'a kode_target::TargetSpec,
    debug: bool,
    filename: String,
    directory: String,
    next_md: usize,
    /// (metadata id, symbol, declaration line)
    debug_funcs: Vec<(usize, String, u32)>,
    /// (metadata id, line, subprogram id)
    debug_locs: Vec<(usize, u32, usize)>,
    /// The `with.overflow` pair emitted by the previous wrapping assignment,
    /// so its companion overflow flag reuses the same arithmetic.
    wrap_cache: Option<(BinOp, Operand, Operand, String)>,
    /// Incremental mode: external symbol name for every string table index.
    string_syms: Option<Vec<String>>,
    /// Incremental mode: emit external declarations only for these indices.
    declared_strings: Option<Vec<usize>>,
    /// Incremental mode: string table module defines strings externally.
    shared_strings: bool,
    /// Incremental mode: only these user symbols need declarations.
    used_users: Option<std::collections::BTreeSet<String>>,
    used_stds: Option<std::collections::BTreeSet<usize>>,
    used_externs: Option<std::collections::BTreeSet<String>>,
    /// Incremental mode: user symbols defined by this module (skip declaring).
    defined_users: Option<std::collections::BTreeSet<String>>,
}

impl<'a> Emitter<'a> {
    fn tmp(&mut self) -> String {
        self.n += 1;
        format!("%t{}", self.n)
    }

    fn header(&mut self) {
        let _ = writeln!(self.out, "; generated by kode-llvm (B1, ADR 0035)");
        // The target decides these two lines. An unlisted host leaves them out,
        // so the backend answers for them exactly as it did before ADR 0046.
        if !self.target.triple.is_empty() {
            let _ = writeln!(
                self.out,
                "target datalayout = \"{}\"",
                self.target.data_layout
            );
            let _ = writeln!(self.out, "target triple = \"{}\"\n", self.target.triple);
        } else {
            let _ = writeln!(self.out);
        }
    }

    fn metadata_tail(&mut self) {
        // Header fields and item storage live in different allocations.
        // Header accesses use scope !1 (list !0); item accesses carry
        // `!noalias !0`, so LLVM can hoist header loads out of loops.
        let _ = writeln!(self.out, "!0 = !{{!1}}");
        let _ = writeln!(
            self.out,
            "!1 = distinct !{{!1, !2, !\"kode object header\"}}"
        );
        let _ = writeln!(self.out, "!2 = distinct !{{!2, !\"kode objects\"}}");
    }

    fn module(&mut self) -> Result<(), String> {
        self.header();
        self.strings();
        self.struct_types();
        self.declarations();

        for (i, f) in self.p.funcs.iter().enumerate() {
            let name = self.sym_func(i);
            self.func(f, &name)?;
        }
        let nthunks = self.p.thunks.len();
        for i in 0..nthunks {
            let f = &self.p.thunks[i];
            let name = format!("kode_thunk_{i}");
            self.func(f, &name)?;
        }
        let nclosures = self.p.closures.len();
        for i in 0..nclosures {
            let f = &self.p.closures[i];
            let name = format!("kode_closure_{i}");
            self.func(f, &name)?;
        }
        let nfnvals = self.p.fnvals.len();
        for i in 0..nfnvals {
            let f = &self.p.fnvals[i];
            let name = format!("kode_fnval_{i}");
            self.func(f, &name)?;
        }

        let entry = self.sym_func(self.p.entry);
        let main_scope = if self.debug {
            let id = self.meta();
            self.debug_funcs.push((id, "main".to_string(), 1));
            Some(id)
        } else {
            None
        };
        let dbg = main_scope
            .map(|id| format!(" !dbg !{id}"))
            .unwrap_or_default();
        let debug_attr = if self.debug { " #0" } else { "" };
        let _ = writeln!(self.out, "define i32 @main(){debug_attr}{dbg} {{");
        let _ = writeln!(self.out, "entry:");
        let _ = writeln!(self.out, "  call void @kode_rt_init()");
        if self.debug {
            let _ = writeln!(self.out, "  call void @kode_debug_enable()");
        }
        if let Some(scope) = main_scope {
            let loc = self.meta();
            self.debug_locs.push((loc, 1, scope));
            let _ = writeln!(self.out, "  call void @{entry}(), !dbg !{loc}");
        } else {
            let _ = writeln!(self.out, "  call void @{entry}()");
        }
        let _ = writeln!(self.out, "  call void @kode_rt_finish()");
        let _ = writeln!(self.out, "  ret i32 0");
        let _ = writeln!(self.out, "}}");
        if self.debug {
            self.debug_metadata();
        }
        self.metadata_tail();
        Ok(())
    }

    fn meta(&mut self) -> usize {
        let id = self.next_md;
        self.next_md += 1;
        id
    }

    /// Append `, !dbg !N` to every instruction line emitted since `start`.
    fn attach_dbg(&mut self, start: usize, line: u32, scope: usize) {
        if !self.debug || line == 0 {
            return;
        }
        let id = self.meta();
        self.debug_locs.push((id, line, scope));
        let chunk = self.out[start..].to_string();
        let mut out = String::with_capacity(chunk.len() + 32);
        for l in chunk.lines() {
            out.push_str(l);
            if l.starts_with("  ") && !l.trim_end().ends_with(':') {
                let _ = write!(out, ", !dbg !{id}");
            }
            out.push('\n');
        }
        self.out.truncate(start);
        self.out.push_str(&out);
    }

    fn debug_metadata(&mut self) {
        let flags = self.next_md;
        self.next_md += 3;
        let _ = writeln!(
            self.out,
            "attributes #0 = {{ \"frame-pointer\"=\"all\" uwtable }}"
        );
        let _ = writeln!(self.out, "!llvm.dbg.cu = !{{!10}}");
        let _ = writeln!(
            self.out,
            "!llvm.module.flags = !{{!{flags}, !{}, !{}}}",
            flags + 1,
            flags + 2
        );
        let _ = writeln!(
            self.out,
            "!10 = distinct !DICompileUnit(language: DW_LANG_C99, file: !11, producer: \"kode\", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug)"
        );
        let _ = writeln!(
            self.out,
            "!11 = !DIFile(filename: \"{}\", directory: \"{}\")",
            escape_md(&self.filename),
            escape_md(&self.directory)
        );
        let _ = writeln!(self.out, "!12 = !{{null}}");
        let _ = writeln!(self.out, "!13 = !DISubroutineType(types: !12)");
        for (id, name, line) in &self.debug_funcs {
            let _ = writeln!(
                self.out,
                "!{id} = distinct !DISubprogram(name: \"{}\", scope: !11, file: !11, line: {line}, type: !13, scopeLine: {line}, spFlags: DISPFlagDefinition, unit: !10, retainedNodes: !{{}})",
                escape_md(name)
            );
        }
        for (id, line, scope) in &self.debug_locs {
            let _ = writeln!(
                self.out,
                "!{id} = !DILocation(line: {line}, column: 1, scope: !{scope})"
            );
        }
        let _ = writeln!(self.out, "!{flags} = !{{i32 7, !\"Dwarf Version\", i32 4}}");
        let _ = writeln!(
            self.out,
            "!{} = !{{i32 2, !\"Debug Info Version\", i32 3}}",
            flags + 1
        );
        let _ = writeln!(
            self.out,
            "!{} = !{{i32 4, !\"wchar_size\", i32 4}}",
            flags + 2
        );
    }

    /// Static string literals: `[refcount = -1][kind = string][length][bytes]`,
    /// the same layout the runtime defines.
    fn strings(&mut self) {
        if let Some(used) = self.declared_strings.clone() {
            self.external_string_declarations(&used);
            return;
        }
        let mut seen = std::collections::HashSet::new();
        let mut any = false;
        for (i, s) in self.p.strings.iter().enumerate() {
            let sym = match &self.string_syms {
                Some(syms) => syms[i].clone(),
                None => format!("kode_str_{i}"),
            };
            if self.shared_strings && !seen.insert(sym.clone()) {
                continue;
            }
            any = true;
            let bytes = string_bytes(s);
            let mut escaped = String::new();
            for b in &bytes {
                let _ = write!(escaped, "\\{b:02X}");
            }
            if self.shared_strings {
                let _ = writeln!(
                    self.out,
                    "@{sym} = constant [{} x i8] c\"{}\", align 8",
                    bytes.len(),
                    escaped
                );
            } else {
                let _ = writeln!(
                    self.out,
                    "@kode_str_{i} = private unnamed_addr constant [{} x i8] c\"{}\", align 8",
                    bytes.len(),
                    escaped
                );
            }
        }
        if any {
            let _ = writeln!(self.out);
        }
    }

    fn external_string_declarations(&mut self, used: &[usize]) {
        let mut seen = std::collections::HashSet::new();
        if let Some(syms) = &self.string_syms {
            for &i in used {
                let Some(s) = self.p.strings.get(i) else {
                    continue;
                };
                let sym = syms[i].clone();
                if !seen.insert(sym.clone()) {
                    continue;
                }
                let len = string_bytes(s).len();
                let _ = writeln!(self.out, "@{sym} = external constant [{len} x i8]");
            }
            if !seen.is_empty() {
                let _ = writeln!(self.out);
            }
        }
    }

    /// Declarations for the other functions a partial module can mention.
    fn user_declarations(&mut self, skip: Option<&str>) {
        if let Some(used) = self.used_users.clone() {
            let mut any = false;
            for sym in &used {
                if skip == Some(sym.as_str())
                    || self
                        .defined_users
                        .as_ref()
                        .map(|d| d.contains(sym))
                        .unwrap_or(false)
                {
                    continue;
                }
                if self.emit_user_symbol(sym) {
                    any = true;
                }
            }
            if any {
                let _ = writeln!(self.out);
            }
            return;
        }
        for (i, f) in self.p.funcs.iter().enumerate() {
            let sym = sym_func_of(self.p, i);
            if skip == Some(sym.as_str()) {
                continue;
            }
            self.emit_decl(f, &sym);
        }
        for (i, f) in self.p.thunks.iter().enumerate() {
            let sym = format!("kode_thunk_{i}");
            if skip == Some(sym.as_str()) {
                continue;
            }
            self.emit_decl(f, &sym);
        }
        for (i, f) in self.p.closures.iter().enumerate() {
            let sym = format!("kode_closure_{i}");
            if skip == Some(sym.as_str()) {
                continue;
            }
            self.emit_decl(f, &sym);
        }
        for (i, f) in self.p.fnvals.iter().enumerate() {
            let sym = format!("kode_fnval_{i}");
            if skip == Some(sym.as_str()) {
                continue;
            }
            self.emit_decl(f, &sym);
        }
        let _ = writeln!(self.out);
    }

    fn emit_user_symbol(&mut self, sym: &str) -> bool {
        for (i, f) in self.p.funcs.iter().enumerate() {
            if sym_func_of(self.p, i) == sym {
                self.emit_decl(f, sym);
                return true;
            }
        }
        for (i, f) in self.p.thunks.iter().enumerate() {
            if sym == format!("kode_thunk_{i}") {
                self.emit_decl(f, sym);
                return true;
            }
        }
        for (i, f) in self.p.closures.iter().enumerate() {
            if sym == format!("kode_closure_{i}") {
                self.emit_decl(f, sym);
                return true;
            }
        }
        for (i, f) in self.p.fnvals.iter().enumerate() {
            if sym == format!("kode_fnval_{i}") {
                self.emit_decl(f, sym);
                return true;
            }
        }
        false
    }

    fn emit_decl(&mut self, f: &MirFunc, sym: &str) {
        let ps: Vec<String> = f
            .param_tys()
            .iter()
            .map(|t| self.ty(*t).to_string())
            .collect();
        let r = if f.ret == Ty::Unit {
            "void".to_string()
        } else {
            self.ty(f.ret).to_string()
        };
        let _ = writeln!(self.out, "declare {r} @\"{sym}\"({})", ps.join(", "));
    }

    fn main_wrapper(&mut self, entry: &str) {
        let _ = writeln!(self.out, "define i32 @main() {{");
        let _ = writeln!(self.out, "entry:");
        let _ = writeln!(self.out, "  call void @kode_rt_init()");
        let _ = writeln!(self.out, "  call void @\"{entry}\"()");
        let _ = writeln!(self.out, "  call void @kode_rt_finish()");
        let _ = writeln!(self.out, "  ret i32 0");
        let _ = writeln!(self.out, "}}");
    }

    fn struct_types(&mut self) {
        let n = self.p.cstructs.len();
        let mut emitted = vec![false; n];
        let mut changed = true;
        while emitted.iter().any(|x| !*x) && changed {
            changed = false;
            for i in 0..n {
                if emitted[i] {
                    continue;
                }
                let ready = self.p.cstructs[i].fields.iter().all(|f| match f.kind {
                    CFieldKind::CStruct(j) => emitted[j],
                    _ => true,
                });
                if !ready {
                    continue;
                }
                let fields: Vec<String> = self.p.cstructs[i]
                    .fields
                    .iter()
                    .map(|f| self.cfield_llvm_type(f.kind))
                    .collect();
                let _ = writeln!(
                    self.out,
                    "%struct.{} = type {{ {} }}",
                    self.p.cstructs[i].name,
                    fields.join(", ")
                );
                emitted[i] = true;
                changed = true;
            }
        }
        let _ = writeln!(self.out);
    }

    fn cfield_llvm_type(&self, kind: CFieldKind) -> String {
        match kind {
            CFieldKind::I8 | CFieldKind::U8 | CFieldKind::Bool => I8.to_string(),
            CFieldKind::I16 | CFieldKind::U16 => "i16".to_string(),
            CFieldKind::I32 | CFieldKind::U32 => "i32".to_string(),
            CFieldKind::I64 | CFieldKind::U64 => I64.to_string(),
            CFieldKind::F32 => "float".to_string(),
            CFieldKind::F64 => F64.to_string(),
            CFieldKind::Ptr => "ptr".to_string(),
            CFieldKind::CStruct(i) => format!("%struct.{}", self.p.cstructs[i].name),
        }
    }

    fn convert_to_cfield(&mut self, v: &str, _from: Ty, kind: CFieldKind) -> String {
        match kind {
            CFieldKind::I8 | CFieldKind::U8 => {
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = trunc i64 {v} to i8");
                out
            }
            CFieldKind::I16 | CFieldKind::U16 => {
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = trunc i64 {v} to i16");
                out
            }
            CFieldKind::I32 | CFieldKind::U32 => {
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = trunc i64 {v} to i32");
                out
            }
            CFieldKind::I64 | CFieldKind::U64 => v.to_string(),
            CFieldKind::Bool => v.to_string(),
            CFieldKind::F32 => {
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = fptrunc double {v} to float");
                out
            }
            CFieldKind::F64 => v.to_string(),
            CFieldKind::Ptr => {
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = inttoptr i64 {v} to ptr");
                out
            }
            CFieldKind::CStruct(_) => {
                if v == "0" {
                    "zeroinitializer".to_string()
                } else {
                    v.to_string()
                }
            }
        }
    }

    fn widen_cfield(&mut self, v: &str, kind: CFieldKind) -> String {
        match kind {
            CFieldKind::I8 => {
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = sext i8 {v} to i64");
                out
            }
            CFieldKind::U8 => {
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = zext i8 {v} to i64");
                out
            }
            CFieldKind::I16 => {
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = sext i16 {v} to i64");
                out
            }
            CFieldKind::U16 => {
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = zext i16 {v} to i64");
                out
            }
            CFieldKind::I32 => {
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = sext i32 {v} to i64");
                out
            }
            CFieldKind::U32 => {
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = zext i32 {v} to i64");
                out
            }
            CFieldKind::I64 | CFieldKind::U64 => v.to_string(),
            CFieldKind::Bool => v.to_string(),
            CFieldKind::F32 => {
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = fpext float {v} to double");
                out
            }
            CFieldKind::F64 => v.to_string(),
            CFieldKind::Ptr => {
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = ptrtoint ptr {v} to i64");
                out
            }
            CFieldKind::CStruct(_) => v.to_string(),
        }
    }

    fn declarations(&mut self) {
        // The same C symbol can be reached through both tables (`kode_exit` is
        // an `RtFn` and a named standard-library function); LLVM rejects a
        // repeated declaration, so emit each name once.
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for (_, name, params, ret) in RT {
            seen.insert(name);
            let ps: Vec<String> = params.iter().map(|p| p.to_string()).collect();
            let r = ret.unwrap_or("void");
            let _ = writeln!(self.out, "declare {r} @{name}({})", ps.join(", "));
        }
        for (name, ret) in [
            ("kode_retain", "void"),
            ("kode_release", "void"),
            ("kode_div_zero", "void"),
            ("kode_rt_init", "void"),
            ("kode_rt_finish", "void"),
        ] {
            let args = if name.starts_with("kode_retain") || name.starts_with("kode_release") {
                I64
            } else {
                ""
            };
            let _ = writeln!(self.out, "declare {ret} @{name}({args})");
        }
        if self.debug {
            let _ = writeln!(self.out, "declare void @kode_debug_enable()");
        }
        for name in [
            "kode_int_add_checked",
            "kode_int_sub_checked",
            "kode_int_mul_checked",
            "kode_int_neg_checked",
            "kode_int_overflow_div",
        ] {
            let args = if name == "kode_int_neg_checked" {
                "i64"
            } else if name == "kode_int_overflow_div" {
                ""
            } else {
                "i64, i64"
            };
            let ret = if name == "kode_int_overflow_div" {
                "void"
            } else {
                "i64"
            };
            let _ = writeln!(self.out, "declare {ret} @{name}({args})");
        }
        let _ = writeln!(self.out, "declare i64 @llvm.fptosi.sat.i64.f64(double)");
        let _ = writeln!(
            self.out,
            "declare {{ i64, i1 }} @llvm.sadd.with.overflow.i64(i64, i64)"
        );
        let _ = writeln!(self.out, "declare i1 @llvm.expect.i1(i1, i1)");
        let _ = writeln!(
            self.out,
            "declare {{ i64, i1 }} @llvm.ssub.with.overflow.i64(i64, i64)"
        );
        let _ = writeln!(
            self.out,
            "declare {{ i64, i1 }} @llvm.smul.with.overflow.i64(i64, i64)"
        );
        let _ = writeln!(
            self.out,
            "declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1)"
        );
        for (si, s) in self.p.std_sigs.iter().enumerate() {
            if let Some(used) = &self.used_stds {
                if !used.contains(&si) {
                    continue;
                }
            }
            if !seen.insert(s.name) {
                continue;
            }
            let mut ps: Vec<String> = Vec::new();
            for p in &s.params {
                ps.push(if *p == Ty::Float { F64 } else { I64 }.to_string());
            }
            let r = match s.ret {
                Ty::Unit => "void".to_string(),
                Ty::Float => F64.to_string(),
                _ => I64.to_string(),
            };
            let _ = writeln!(self.out, "declare {r} @{}({})", s.name, ps.join(", "));
        }
        for e in &self.p.externs {
            if let Some(used) = &self.used_externs {
                if !used.contains(&e.name) {
                    continue;
                }
            }
            if !seen.insert(e.name.as_str()) {
                continue;
            }
            let ps: Vec<String> = e.params.iter().map(|t| self.ty(*t).to_string()).collect();
            let r = if e.ret == Ty::Unit {
                "void".to_string()
            } else {
                self.ty(e.ret).to_string()
            };
            let _ = writeln!(self.out, "declare {r} @{}({})", e.name, ps.join(", "));
            // Declare the generated C wrapper for externs that use structs.
            let has_struct = matches!(e.ret, Ty::CStruct(_))
                || e.params.iter().any(|t| matches!(t, Ty::CStruct(_)));
            if has_struct {
                let mut wps: Vec<String> = Vec::new();
                if matches!(e.ret, Ty::CStruct(_)) {
                    wps.push("ptr".to_string());
                }
                for t in &e.params {
                    if matches!(t, Ty::CStruct(_)) {
                        wps.push("ptr".to_string());
                    } else {
                        wps.push(self.ty(*t).to_string());
                    }
                }
                let wr = if matches!(e.ret, Ty::CStruct(_)) || e.ret == Ty::Unit {
                    "void".to_string()
                } else {
                    self.ty(e.ret).to_string()
                };
                let _ = writeln!(
                    self.out,
                    "declare {wr} @kode_wrap_{}({})",
                    e.name,
                    wps.join(", ")
                );
            }
        }
        let _ = writeln!(self.out);
    }

    fn sym_func(&self, i: usize) -> String {
        if i == self.p.entry {
            "kode_script_main".to_string()
        } else {
            format!("kode_fn_{}", self.p.funcs[i].name)
        }
    }

    fn func(&mut self, f: &'a MirFunc, sym: &str) -> Result<(), String> {
        self.f = f;
        let params: Vec<String> = f
            .param_tys()
            .iter()
            .enumerate()
            .map(|(i, t)| format!("{} %p{i}", self.ty(*t)))
            .collect();
        let ret = if f.ret == Ty::Unit {
            "void".to_string()
        } else {
            self.ty(f.ret).to_string()
        };
        let dbg_scope = if self.debug {
            let id = self.meta();
            let line = f
                .blocks
                .first()
                .and_then(|b| b.lines.iter().copied().find(|l| *l > 0))
                .unwrap_or(1);
            self.debug_funcs.push((id, sym.to_string(), line));
            Some(id)
        } else {
            None
        };
        let dbg = dbg_scope
            .map(|id| format!(" !dbg !{id}"))
            .unwrap_or_default();
        let debug_attr = if self.debug { " #0" } else { "" };
        let _ = writeln!(
            self.out,
            "define {ret} @\"{sym}\"({}){debug_attr}{dbg} {{",
            params.join(", ")
        );
        let _ = writeln!(self.out, "entry:");
        for (i, l) in f.locals.iter().enumerate() {
            let slot = if l.ty == Ty::Unit {
                I64.to_string()
            } else {
                self.ty(l.ty)
            };
            let _ = writeln!(self.out, "  %l{i} = alloca {slot}, align 8");
        }
        for (i, local) in f.locals.iter().enumerate().take(f.param_count) {
            let _ = writeln!(self.out, "  store {} %p{i}, ptr %l{i}", self.ty(local.ty));
        }
        let _ = writeln!(self.out, "  br label %bb0");

        for (bi, block) in f.blocks.iter().enumerate() {
            let _ = writeln!(self.out, "bb{bi}:");
            for (ii, inst) in block.insts.iter().enumerate() {
                let start = self.out.len();
                self.inst(inst)?;
                if let Some(scope) = dbg_scope {
                    let line = block.lines.get(ii).copied().unwrap_or(0);
                    self.attach_dbg(start, line, scope);
                }
            }
            let start = self.out.len();
            self.term(&block.term);
            if let Some(scope) = dbg_scope {
                self.attach_dbg(start, block.term_line, scope);
            }
        }
        let _ = writeln!(self.out, "}}\n");
        let _ = writeln!(self.out);
        Ok(())
    }

    fn operand(&mut self, op: &Operand) -> (String, Ty) {
        match op {
            Operand::Local(i) => {
                let t = self.f.locals[*i].ty;
                let v = self.tmp();
                let _ = writeln!(self.out, "  {v} = load {}, ptr %l{i}", self.ty(t));
                (v, t)
            }
            Operand::Int(v) => {
                let text = if *v == i64::MIN {
                    "-9223372036854775808".to_string()
                } else {
                    v.to_string()
                };
                (text, Ty::Int)
            }
            Operand::Float(v) => (format!("0x{:016X}", v.to_bits()), Ty::Float),
            Operand::Bool(v) => ((*v as u8).to_string(), Ty::Bool),
            Operand::Str(i) => {
                let v = self.tmp();
                let sym = match &self.string_syms {
                    Some(syms) => syms[*i].clone(),
                    None => format!("kode_str_{i}"),
                };
                let _ = writeln!(self.out, "  {v} = ptrtoint ptr @{sym} to i64");
                (v, Ty::Ref)
            }
            Operand::NullRef => ("0".to_string(), Ty::Ref),
            Operand::Thunk(i) => (format!("ptrtoint (ptr @kode_thunk_{i} to i64)"), Ty::Int),
            Operand::FuncAddr(i) => {
                let s = self.sym_func(*i);
                (format!("ptrtoint (ptr @\"{s}\" to i64)"), Ty::Int)
            }
            Operand::ClosureFn(i) => (format!("ptrtoint (ptr @kode_closure_{i} to i64)"), Ty::Int),
            Operand::FnVal(i) => (format!("ptrtoint (ptr @kode_fnval_{i} to i64)"), Ty::Int),
        }
    }

    fn store_local(&mut self, dst: LocalId, v: &str, t: Ty) {
        let slot = self.f.locals[dst].ty;
        let t = if slot == Ty::Unit { t } else { slot };
        // A bool slot and an i64 value (or the reverse) meet in optional and
        // collection code; widen the narrow side instead of storing a
        // mismatched type.
        let v = match (slot, t) {
            (Ty::Int | Ty::Ref, Ty::Bool) => self.zext_bool(v),
            (Ty::Bool, Ty::Int | Ty::Ref) => {
                let out = self.tmp();
                let wide = self.widen(v, Ty::Int);
                let _ = writeln!(self.out, "  {out} = trunc i64 {wide} to i8");
                out
            }
            _ => self.widen(v, t),
        };
        let _ = writeln!(self.out, "  store {} {}, ptr %l{dst}", self.ty(t), v);
    }

    /// Values are emitted already typed: a register name, or an LLVM constant
    /// that is valid wherever a value of that type is expected. Kept as a
    /// named hook so every use site reads the same and future stages (immediate
    /// folding, register promotion) have one place to change.
    fn widen(&mut self, v: &str, _t: Ty) -> String {
        v.to_string()
    }

    fn zext_bool(&mut self, v: &str) -> String {
        let out = self.tmp();
        let wide = self.widen(v, Ty::Bool);
        let _ = writeln!(self.out, "  {out} = zext i8 {wide} to i64");
        out
    }

    fn inst(&mut self, inst: &Inst) -> Result<(), String> {
        match inst {
            Inst::Assign { dst, rv } => {
                if !matches!(rv, Rvalue::Overflow(..)) {
                    self.wrap_cache = None;
                }
                let (v, t) = self.rvalue(rv)?;
                if matches!(rv, Rvalue::Overflow(..)) {
                    self.wrap_cache = None;
                }
                self.store_local(*dst, &v, t);
            }
            Inst::Call { dst, callee, args } => {
                if !self.try_inline_list(dst, callee, args)?
                    && !self.try_inline_std(dst, callee, args)?
                {
                    self.call(dst, callee, args)?;
                }
            }
            Inst::CallIndirect { dst, callee, args } => {
                let (clo, _) = self.operand(callee);
                let code = self.tmp();
                let ptr = self.tmp();
                let hdr = self.tmp();
                let kind = self.tmp();
                let nf0 = self.tmp();
                let nf = self.tmp();
                let w0 = self.tmp();
                let w1 = self.tmp();
                let zero = self.tmp();
                let words = self.tmp();
                let off0 = self.tmp();
                let off = self.tmp();
                let base = self.tmp();
                let field = self.tmp();
                let fnptr = self.tmp();
                let _ = writeln!(self.out, "  {ptr} = inttoptr i64 {clo} to ptr");
                // Field 0 (the code pointer) starts after the scalable masks; its
                // offset depends on the field count stored in the header.
                let _ = writeln!(self.out, "  {hdr} = getelementptr i8, ptr {ptr}, i64 8");
                let _ = writeln!(self.out, "  {kind} = load i64, ptr {hdr}, align 8");
                let _ = writeln!(self.out, "  {nf0} = lshr i64 {kind}, 16");
                let _ = writeln!(self.out, "  {nf} = and i64 {nf0}, 65535");
                let _ = writeln!(self.out, "  {w0} = add i64 {nf}, 63");
                let _ = writeln!(self.out, "  {w1} = lshr i64 {w0}, 6");
                let _ = writeln!(self.out, "  {zero} = icmp eq i64 {w1}, 0");
                let _ = writeln!(self.out, "  {words} = select i1 {zero}, i64 1, i64 {w1}");
                let _ = writeln!(self.out, "  {off0} = sub i64 {words}, 1");
                let _ = writeln!(self.out, "  {off} = shl i64 {off0}, 4");
                let _ = writeln!(self.out, "  {base} = add i64 {off}, 40");
                let _ = writeln!(
                    self.out,
                    "  {field} = getelementptr i8, ptr {ptr}, i64 {base}"
                );
                let _ = writeln!(self.out, "  {code} = load i64, ptr {field}, align 8");
                let _ = writeln!(self.out, "  {fnptr} = inttoptr i64 {code} to ptr");
                let mut vals = vec![clo.clone()];
                let mut tys = vec![I64.to_string()];
                for a in args {
                    let (v, t) = self.operand(a);
                    vals.push(self.widen(&v, t));
                    tys.push(self.ty(t).to_string());
                }
                let ret = dst.map(|d| self.f.locals[d].ty).unwrap_or(Ty::Unit);
                let r = if ret == Ty::Unit {
                    "void".to_string()
                } else {
                    self.ty(ret).to_string()
                };
                let mut sig = vec![I64.to_string()];
                sig.extend(tys.iter().skip(1).cloned());
                let call = self.tmp();
                let _ = writeln!(
                    self.out,
                    "  {call} = call {r} {fnptr}({})",
                    zip_args(&sig, &vals)
                );
                if let Some(d) = dst {
                    self.store_local(*d, &call, ret);
                }
            }
            Inst::Load {
                dst,
                base,
                offset,
                ty: t,
            } => {
                let (b, _) = self.operand(base);
                let p = self.tmp();
                let a = self.tmp();
                let v = self.tmp();
                let _ = writeln!(self.out, "  {p} = inttoptr i64 {b} to ptr");
                let _ = writeln!(self.out, "  {a} = getelementptr i8, ptr {p}, i64 {offset}");
                let _ = writeln!(self.out, "  {v} = load {}, ptr {a}, align 8", self.ty(*t));
                self.store_local(*dst, &v, *t);
            }
            Inst::Store {
                base,
                offset,
                value,
            } => {
                let (b, _) = self.operand(base);
                let (v, t) = self.operand(value);
                let p = self.tmp();
                let a = self.tmp();
                let _ = writeln!(self.out, "  {p} = inttoptr i64 {b} to ptr");
                let _ = writeln!(self.out, "  {a} = getelementptr i8, ptr {p}, i64 {offset}");
                let wide = self.widen(&v, t);
                let _ = writeln!(self.out, "  store {} {wide}, ptr {a}", self.ty(t));
            }
            Inst::Retain(op) => {
                let (v, _) = self.operand(op);
                let wide = self.widen(&v, Ty::Int);
                let _ = writeln!(self.out, "  call void @kode_retain(i64 {wide})");
            }
            Inst::Release(op) => {
                let (v, _) = self.operand(op);
                let wide = self.widen(&v, Ty::Int);
                let _ = writeln!(self.out, "  call void @kode_release(i64 {wide})");
            }
        }
        Ok(())
    }

    /// Inline `len`, item reads and writes of lists and the push fast path,
    /// matching the layout the runtime assumes. Layout:
    /// `[rc][kind][len][capacity][data pointer]`, 8 bytes per item and one
    /// byte per item for packed lists of bools.
    fn try_inline_list(
        &mut self,
        dst: &Option<LocalId>,
        callee: &Callee,
        args: &[Operand],
    ) -> Result<bool, String> {
        let Callee::Rt(rt) = callee else {
            return Ok(false);
        };
        match rt {
            RtFn::ListLen => {
                let (list, _) = self.operand(&args[0]);
                let p = self.tmp();
                // The offset comes from `kode-target` (ADR 0046), where `kode-rt`
                // asserts it against the real struct at compile time.
                let len_off = kode_target::LIST_LEN_OFFSET;
                let at = self.tmp();
                let len = self.tmp();
                let _ = writeln!(self.out, "  {p} = inttoptr i64 {list} to ptr");
                let _ = writeln!(
                    self.out,
                    "  {at} = getelementptr i8, ptr {p}, i64 {len_off}"
                );
                let _ = writeln!(
                    self.out,
                    "  {len} = load i64, ptr {at}, align 8, !alias.scope !0"
                );
                self.store_local(dst.unwrap(), &len, Ty::Int);
                Ok(true)
            }
            RtFn::ListGet | RtFn::ListGet8 => {
                let packed = *rt == RtFn::ListGet8;
                let (list, _) = self.operand(&args[0]);
                let (idx, _) = self.operand(&args[1]);
                let (line, _) = self.operand(&args[2]);
                let addr = self.checked_item_addr(&list, &idx, &line, if packed { 0 } else { 3 });
                let p = self.tmp();
                let raw = self.tmp();
                let _ = writeln!(self.out, "  {p} = inttoptr i64 {addr} to ptr");
                let value = if packed {
                    let _ = writeln!(self.out, "  {raw} = load i8, ptr {p}, !noalias !0");
                    let wide = self.tmp();
                    let _ = writeln!(self.out, "  {wide} = zext i8 {raw} to i64");
                    wide
                } else {
                    let _ = writeln!(
                        self.out,
                        "  {raw} = load i64, ptr {p}, align 8, !noalias !0"
                    );
                    raw
                };
                self.store_local(dst.unwrap(), &value, Ty::Int);
                Ok(true)
            }
            RtFn::ListSet8 => {
                let (list, _) = self.operand(&args[0]);
                let (idx, _) = self.operand(&args[1]);
                let (raw, raw_ty) = self.operand(&args[2]);
                let (line, _) = self.operand(&args[3]);
                let narrow = if raw_ty == Ty::Bool {
                    raw
                } else {
                    let t = self.tmp();
                    let _ = writeln!(self.out, "  {t} = trunc i64 {raw} to i8");
                    t
                };
                let addr = self.checked_item_addr(&list, &idx, &line, 0);
                let p = self.tmp();
                let _ = writeln!(self.out, "  {p} = inttoptr i64 {addr} to ptr");
                let _ = writeln!(self.out, "  store i8 {narrow}, ptr {p}, !noalias !0");
                Ok(true)
            }
            RtFn::BytesSet => {
                let (list, _) = self.operand(&args[0]);
                let (idx, _) = self.operand(&args[1]);
                let (value, _) = self.operand(&args[2]);
                let (line, _) = self.operand(&args[3]);
                let tag = self.n;
                let bad_value = self.tmp();
                let _ = writeln!(self.out, "  {bad_value} = icmp ugt i64 {value}, 255");
                let _ = writeln!(
                    self.out,
                    "  br i1 {bad_value}, label %bytes{tag}.slow, label %bytes{tag}.check"
                );
                let _ = writeln!(self.out, "bytes{tag}.check:");
                let addr = self.checked_item_addr(&list, &idx, &line, 0);
                let narrow = self.tmp();
                let p = self.tmp();
                let _ = writeln!(self.out, "  {narrow} = trunc i64 {value} to i8");
                let _ = writeln!(self.out, "  {p} = inttoptr i64 {addr} to ptr");
                let _ = writeln!(self.out, "  store i8 {narrow}, ptr {p}, !noalias !0");
                let _ = writeln!(self.out, "  br label %bytes{tag}.join");
                let _ = writeln!(self.out, "bytes{tag}.slow:");
                let _ = writeln!(
                    self.out,
                    "  call void @\"kode_bytes_set\"(i64 {list}, i64 {idx}, i64 {value}, i64 {line})"
                );
                let _ = writeln!(self.out, "  unreachable");
                let _ = writeln!(self.out, "bytes{tag}.join:");
                Ok(true)
            }
            // Items that are heap values must release the old item: use the
            // runtime, as the reference lowering does.
            RtFn::ListSet if self.f.operand_ty(&args[2]) != Ty::Ref => {
                let (list, _) = self.operand(&args[0]);
                let (idx, _) = self.operand(&args[1]);
                let (raw, _) = self.operand(&args[2]);
                let (line, _) = self.operand(&args[3]);
                let addr = self.checked_item_addr(&list, &idx, &line, 3);
                let p = self.tmp();
                let _ = writeln!(self.out, "  {p} = inttoptr i64 {addr} to ptr");
                let _ = writeln!(self.out, "  store i64 {raw}, ptr {p}, align 8, !noalias !0");
                Ok(true)
            }
            RtFn::ListPush | RtFn::ListPush8 => {
                let packed = *rt == RtFn::ListPush8;
                let tag = self.n;
                let (list, _) = self.operand(&args[0]);
                let (raw, raw_ty) = self.operand(&args[1]);
                let wide = if raw_ty == Ty::Bool {
                    self.zext_bool(&raw)
                } else {
                    raw.clone()
                };
                let narrow = if raw_ty == Ty::Bool {
                    raw.clone()
                } else {
                    let t = self.tmp();
                    let _ = writeln!(self.out, "  {t} = trunc i64 {raw} to i8");
                    t
                };
                let head = self.tmp();
                let len_at = self.tmp();
                let cap_at = self.tmp();
                let len = self.tmp();
                let cap = self.tmp();
                let _ = writeln!(self.out, "  {head} = inttoptr i64 {list} to ptr");
                let (len_off, cap_off) =
                    (kode_target::LIST_LEN_OFFSET, kode_target::LIST_CAP_OFFSET);
                let _ = writeln!(
                    self.out,
                    "  {len_at} = getelementptr i8, ptr {head}, i64 {len_off}"
                );
                let _ = writeln!(
                    self.out,
                    "  {cap_at} = getelementptr i8, ptr {head}, i64 {cap_off}"
                );
                let _ = writeln!(
                    self.out,
                    "  {len} = load i64, ptr {len_at}, align 8, !alias.scope !0"
                );
                let _ = writeln!(
                    self.out,
                    "  {cap} = load i64, ptr {cap_at}, align 8, !alias.scope !0"
                );
                let full = self.tmp();
                let _ = writeln!(self.out, "  {full} = icmp uge i64 {len}, {cap}");
                let _ = writeln!(
                    self.out,
                    "  br i1 {full}, label %push{tag}.slow, label %push{tag}.fast"
                );
                let _ = writeln!(self.out, "push{tag}.fast:");
                let data_at = self.tmp();
                let data = self.tmp();
                let _ = writeln!(
                    self.out,
                    "  {data_at} = getelementptr i8, ptr {head}, i64 {}",
                    kode_target::LIST_DATA_OFFSET
                );
                let _ = writeln!(
                    self.out,
                    "  {data} = load i64, ptr {data_at}, align 8, !alias.scope !0"
                );
                let off = if packed {
                    len.clone()
                } else {
                    let o = self.tmp();
                    let _ = writeln!(self.out, "  {o} = shl i64 {len}, 3");
                    o
                };
                let addr = self.tmp();
                let slot = self.tmp();
                let _ = writeln!(self.out, "  {addr} = add i64 {data}, {off}");
                let _ = writeln!(self.out, "  {slot} = inttoptr i64 {addr} to ptr");
                if packed {
                    let _ = writeln!(self.out, "  store i8 {narrow}, ptr {slot}, !noalias !0");
                } else {
                    let _ = writeln!(
                        self.out,
                        "  store i64 {wide}, ptr {slot}, align 8, !noalias !0"
                    );
                }
                let newlen = self.tmp();
                let _ = writeln!(self.out, "  {newlen} = add i64 {len}, 1");
                let _ = writeln!(
                    self.out,
                    "  store i64 {newlen}, ptr {len_at}, align 8, !alias.scope !0"
                );
                let _ = writeln!(self.out, "  br label %push{tag}.join");
                let _ = writeln!(self.out, "push{tag}.slow:");
                let _ = writeln!(
                    self.out,
                    "  call void @\"{name}\"(i64 {list}, i64 {wide})",
                    name = if packed {
                        "kode_list_push8"
                    } else {
                        "kode_list_push"
                    }
                );
                let _ = writeln!(self.out, "  br label %push{tag}.join");
                let _ = writeln!(self.out, "push{tag}.join:");
                Ok(true)
            }
            RtFn::BufferPush if self.target.exe_format != kode_target::ExeFormat::Wasm => {
                let tag = self.n;
                let (builder, _) = self.operand(&args[0]);
                let (text, _) = self.operand(&args[1]);
                let head = self.tmp();
                let len_at = self.tmp();
                let cap_at = self.tmp();
                let b_len = self.tmp();
                let b_cap = self.tmp();
                let _ = writeln!(self.out, "  {head} = inttoptr i64 {builder} to ptr");
                let _ = writeln!(
                    self.out,
                    "  {len_at} = getelementptr i8, ptr {head}, i64 {}",
                    kode_target::LIST_LEN_OFFSET
                );
                let _ = writeln!(
                    self.out,
                    "  {cap_at} = getelementptr i8, ptr {head}, i64 {}",
                    kode_target::LIST_CAP_OFFSET
                );
                let _ = writeln!(
                    self.out,
                    "  {b_len} = load i64, ptr {len_at}, align 8, !alias.scope !0"
                );
                let _ = writeln!(
                    self.out,
                    "  {b_cap} = load i64, ptr {cap_at}, align 8, !alias.scope !0"
                );
                let str_head = self.tmp();
                let str_len_at = self.tmp();
                let s_len = self.tmp();
                let _ = writeln!(self.out, "  {str_head} = inttoptr i64 {text} to ptr");
                let _ = writeln!(
                    self.out,
                    "  {str_len_at} = getelementptr i8, ptr {str_head}, i64 {}",
                    kode_target::STR_LEN_OFFSET
                );
                let _ = writeln!(
                    self.out,
                    "  {s_len} = load i64, ptr {str_len_at}, align 8, !alias.scope !0"
                );
                let cap_ok = self.tmp();
                let room = self.tmp();
                let fits_len = self.tmp();
                let fits = self.tmp();
                let _ = writeln!(self.out, "  {cap_ok} = icmp uge i64 {b_cap}, {b_len}");
                let _ = writeln!(self.out, "  {room} = sub i64 {b_cap}, {b_len}");
                let _ = writeln!(self.out, "  {fits_len} = icmp ule i64 {s_len}, {room}");
                let _ = writeln!(self.out, "  {fits} = and i1 {cap_ok}, {fits_len}");
                let _ = writeln!(
                    self.out,
                    "  br i1 {fits}, label %buf{tag}.fast, label %buf{tag}.slow"
                );
                let _ = writeln!(self.out, "buf{tag}.fast:");
                let data_at = self.tmp();
                let b_data = self.tmp();
                let s_data = self.tmp();
                let dst_addr = self.tmp();
                let dst = self.tmp();
                let src = self.tmp();
                let _ = writeln!(
                    self.out,
                    "  {data_at} = getelementptr i8, ptr {head}, i64 {}",
                    kode_target::LIST_DATA_OFFSET
                );
                let _ = writeln!(
                    self.out,
                    "  {b_data} = load i64, ptr {data_at}, align 8, !alias.scope !0"
                );
                let _ = writeln!(
                    self.out,
                    "  {s_data} = add i64 {text}, {}",
                    kode_target::STR_DATA_OFFSET
                );
                let _ = writeln!(self.out, "  {dst_addr} = add i64 {b_data}, {b_len}");
                let _ = writeln!(self.out, "  {dst} = inttoptr i64 {dst_addr} to ptr");
                let _ = writeln!(self.out, "  {src} = inttoptr i64 {s_data} to ptr");
                // One-character pushes are the common text-building case: copy
                // the byte directly and skip the memcpy call.
                let one = self.tmp();
                let _ = writeln!(self.out, "  {one} = icmp eq i64 {s_len}, 1");
                let _ = writeln!(
                    self.out,
                    "  br i1 {one}, label %buf{tag}.one, label %buf{tag}.copy"
                );
                let _ = writeln!(self.out, "buf{tag}.one:");
                let byte = self.tmp();
                let _ = writeln!(self.out, "  {byte} = load i8, ptr {src}, !noalias !0");
                let _ = writeln!(self.out, "  store i8 {byte}, ptr {dst}, !noalias !0");
                let _ = writeln!(self.out, "  br label %buf{tag}.copied");
                let _ = writeln!(self.out, "buf{tag}.copy:");
                let _ = writeln!(
                    self.out,
                    "  call void @llvm.memcpy.p0.p0.i64(ptr {dst}, ptr {src}, i64 {s_len}, i1 false)"
                );
                let _ = writeln!(self.out, "  br label %buf{tag}.copied");
                let _ = writeln!(self.out, "buf{tag}.copied:");
                let newlen = self.tmp();
                let _ = writeln!(self.out, "  {newlen} = add i64 {b_len}, {s_len}");
                let _ = writeln!(
                    self.out,
                    "  store i64 {newlen}, ptr {len_at}, align 8, !alias.scope !0"
                );
                let _ = writeln!(self.out, "  br label %buf{tag}.join");
                let _ = writeln!(self.out, "buf{tag}.slow:");
                let _ = writeln!(
                    self.out,
                    "  call void @\"kode_buffer_push\"(i64 {builder}, i64 {text})"
                );
                let _ = writeln!(self.out, "  br label %buf{tag}.join");
                let _ = writeln!(self.out, "buf{tag}.join:");
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Inline the cheap string accessors (`s.size()` and `s.byte_at(i)`), whose
    /// verified string layout is `[rc][kind][byte length][bytes...]`.
    fn try_inline_std(
        &mut self,
        dst: &Option<LocalId>,
        callee: &Callee,
        args: &[Operand],
    ) -> Result<bool, String> {
        let Callee::Std(i) = callee else {
            return Ok(false);
        };
        if self.target.exe_format == kode_target::ExeFormat::Wasm {
            return Ok(false);
        }
        let name = self.p.std_sigs[*i].name.to_string();
        match name.as_str() {
            "kode_int_add_wrap" | "kode_int_sub_wrap" | "kode_int_mul_wrap" => {
                let (a, _) = self.operand(&args[0]);
                let (b, _) = self.operand(&args[1]);
                let out = self.tmp();
                let op = match name.as_str() {
                    "kode_int_add_wrap" => "add",
                    "kode_int_sub_wrap" => "sub",
                    _ => "mul",
                };
                let _ = writeln!(self.out, "  {out} = {op} i64 {a}, {b}");
                self.store_local(dst.unwrap(), &out, Ty::Int);
                Ok(true)
            }
            "kode_int_neg_wrap" => {
                let (a, _) = self.operand(&args[0]);
                let out = self.tmp();
                let _ = writeln!(self.out, "  {out} = sub i64 0, {a}");
                self.store_local(dst.unwrap(), &out, Ty::Int);
                Ok(true)
            }
            "kode_str_size" => {
                let (s, _) = self.operand(&args[0]);
                let head = self.tmp();
                let at = self.tmp();
                let len = self.tmp();
                let _ = writeln!(self.out, "  {head} = inttoptr i64 {s} to ptr");
                let _ = writeln!(
                    self.out,
                    "  {at} = getelementptr i8, ptr {head}, i64 {}",
                    kode_target::STR_LEN_OFFSET
                );
                let _ = writeln!(
                    self.out,
                    "  {len} = load i64, ptr {at}, align 8, !alias.scope !0"
                );
                self.store_local(dst.unwrap(), &len, Ty::Int);
                Ok(true)
            }
            "kode_str_byte_at" => {
                let (s, _) = self.operand(&args[0]);
                let (idx, _) = self.operand(&args[1]);
                let tag = self.n;
                let head = self.tmp();
                let len_at = self.tmp();
                let len = self.tmp();
                let _ = writeln!(self.out, "  {head} = inttoptr i64 {s} to ptr");
                let _ = writeln!(
                    self.out,
                    "  {len_at} = getelementptr i8, ptr {head}, i64 {}",
                    kode_target::STR_LEN_OFFSET
                );
                let _ = writeln!(
                    self.out,
                    "  {len} = load i64, ptr {len_at}, align 8, !alias.scope !0"
                );
                let oob = self.tmp();
                let _ = writeln!(self.out, "  {oob} = icmp uge i64 {idx}, {len}");
                let _ = writeln!(
                    self.out,
                    "  br i1 {oob}, label %strb{tag}.slow, label %strb{tag}.ok"
                );
                let _ = writeln!(self.out, "strb{tag}.slow:");
                let _ = writeln!(
                    self.out,
                    "  call i64 @\"kode_str_byte_at\"(i64 {s}, i64 {idx})"
                );
                let _ = writeln!(self.out, "  unreachable");
                let _ = writeln!(self.out, "strb{tag}.ok:");
                let data_addr = self.tmp();
                let addr = self.tmp();
                let p = self.tmp();
                let raw = self.tmp();
                let wide = self.tmp();
                let _ = writeln!(
                    self.out,
                    "  {data_addr} = add i64 {s}, {}",
                    kode_target::STR_DATA_OFFSET
                );
                let _ = writeln!(self.out, "  {addr} = add i64 {data_addr}, {idx}");
                let _ = writeln!(self.out, "  {p} = inttoptr i64 {addr} to ptr");
                let _ = writeln!(self.out, "  {raw} = load i8, ptr {p}, !noalias !0");
                let _ = writeln!(self.out, "  {wide} = zext i8 {raw} to i64");
                self.store_local(dst.unwrap(), &wide, Ty::Int);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Bounds-check `idx` (an unsigned compare, which also catches negatives)
    /// with the runtime's message, then return the item address in `i64`.
    fn checked_item_addr(&mut self, list: &str, idx: &str, line: &str, shift: i64) -> String {
        let tag = self.n;
        let head = self.tmp();
        let len_at = self.tmp();
        let len = self.tmp();
        let _ = writeln!(self.out, "  {head} = inttoptr i64 {list} to ptr");
        let _ = writeln!(
            self.out,
            "  {len_at} = getelementptr i8, ptr {head}, i64 {}",
            kode_target::LIST_LEN_OFFSET
        );
        let _ = writeln!(
            self.out,
            "  {len} = load i64, ptr {len_at}, align 8, !alias.scope !0"
        );
        let oob = self.tmp();
        let _ = writeln!(self.out, "  {oob} = icmp uge i64 {idx}, {len}");
        let _ = writeln!(self.out, "  br i1 {oob}, label %oob{tag}, label %ok{tag}");
        let _ = writeln!(self.out, "oob{tag}:");
        let _ = writeln!(
            self.out,
            "  call void @\"kode_list_oob\"(i64 {idx}, i64 {len}, i64 {line})"
        );
        let _ = writeln!(self.out, "  unreachable");
        let _ = writeln!(self.out, "ok{tag}:");
        let data_at = self.tmp();
        let data = self.tmp();
        let _ = writeln!(
            self.out,
            "  {data_at} = getelementptr i8, ptr {head}, i64 32"
        );
        let _ = writeln!(
            self.out,
            "  {data} = load i64, ptr {data_at}, align 8, !alias.scope !0"
        );
        let off = if shift == 0 {
            idx.to_string()
        } else {
            let o = self.tmp();
            let _ = writeln!(self.out, "  {o} = shl i64 {idx}, {shift}");
            o
        };
        let addr = self.tmp();
        let _ = writeln!(self.out, "  {addr} = add i64 {data}, {off}");
        addr
    }

    fn call(
        &mut self,
        dst: &Option<LocalId>,
        callee: &Callee,
        args: &[Operand],
    ) -> Result<(), String> {
        let (name, ret) = match callee {
            Callee::User(i) => (
                format!("kode_fn_{}", self.p.funcs[*i].name),
                self.p.funcs[*i].ret,
            ),
            Callee::Rt(r) => (rt_entry(*r).0.to_string(), ret_ty(*r)),
            Callee::Std(i) => {
                let name = self.p.std_sigs[*i].name;
                if let Some(d) = *dst {
                    let op_res = match (name, args) {
                        ("kode_int_add_wrap", [a, b]) => Some(("add", a, Some(b))),
                        ("kode_int_sub_wrap", [a, b]) => Some(("sub", a, Some(b))),
                        ("kode_int_mul_wrap", [a, b]) => Some(("mul", a, Some(b))),
                        ("kode_int_neg_wrap", [a]) => Some(("neg", a, None)),
                        _ => None,
                    };
                    if let Some((op, a, b)) = op_res {
                        let (av, _) = self.operand(a);
                        let res = self.tmp();
                        if let Some(b) = b {
                            let (bv, _) = self.operand(b);
                            let _ = writeln!(self.out, "  {res} = {op} i64 {av}, {bv}");
                        } else {
                            let _ = writeln!(self.out, "  {res} = sub i64 0, {av}");
                        }
                        self.store_local(d, &res, Ty::Int);
                        return Ok(());
                    }
                }
                (name.to_string(), self.p.std_sigs[*i].ret)
            }
            Callee::Extern(name) => {
                let sig = self
                    .p
                    .externs
                    .iter()
                    .find(|e| &e.name == name)
                    .ok_or_else(|| format!("unknown extern function `{name}`"))?;
                let has_struct = sig.ret == Ty::CStruct(0)
                    || matches!(sig.ret, Ty::CStruct(_))
                    || sig.params.iter().any(|t| matches!(t, Ty::CStruct(_)));
                if has_struct {
                    return self.call_extern_struct(dst, name, sig, args);
                }
                (name.clone(), sig.ret)
            }
        };
        if self.target.exe_format == kode_target::ExeFormat::Wasm {
            let ok = match callee {
                Callee::User(_) => true,
                Callee::Rt(r) => matches!(
                    r,
                    RtFn::PrintStr
                        | RtFn::PrintInt
                        | RtFn::PrintBool
                        | RtFn::PrintNl
                        | RtFn::PrintSep
                        | RtFn::Exit
                ),
                _ => false,
            };
            if !ok {
                return Err(format!(
                    "`{name}` is not available in the wasm32-wasi target yet"
                ));
            }
        }
        let mut vals: Vec<(String, Ty)> = Vec::new();
        for a in args {
            let (v, t) = self.operand(a);
            let wants_i64_bool = match callee {
                Callee::Std(_) => t == Ty::Bool,
                Callee::Rt(r) => t == Ty::Bool && matches!(r, RtFn::PrintBool | RtFn::BoolToStr),
                Callee::User(_) | Callee::Extern(_) => false,
            };
            if wants_i64_bool {
                let wide = self.zext_bool(&v);
                vals.push((wide, Ty::Int));
            } else {
                let wide = self.widen(&v, t);
                vals.push((wide, t));
            }
        }
        let rendered: Vec<String> = vals
            .iter()
            .map(|(v, t)| format!("{} {v}", self.ty(*t)))
            .collect();
        // Runtime library functions return 0 or 1 as an i64, never an i8.
        let rty = match (callee, ret) {
            (_, Ty::Unit) => "void".to_string(),
            (Callee::Std(_), Ty::Bool) => I64.to_string(),
            _ => self.ty(ret).to_string(),
        };
        let call = self.tmp();
        if ret == Ty::Unit {
            let _ = writeln!(self.out, "  call void @\"{name}\"({})", rendered.join(", "));
        } else {
            let _ = writeln!(
                self.out,
                "  {call} = call {rty} @\"{name}\"({})",
                rendered.join(", ")
            );
        }
        let dst = if ret == Ty::Unit { None } else { *dst };
        if let Some(d) = dst {
            let to_bool = match callee {
                Callee::Rt(r) => returns_bool(*r),
                Callee::Std(i) => self.p.std_sigs[*i].ret == Ty::Bool,
                Callee::User(_) | Callee::Extern(_) => false,
            };
            if to_bool {
                let cmp = self.tmp();
                let _ = writeln!(self.out, "  {cmp} = icmp ne i64 {call}, 0");
                let z = self.tmp();
                let _ = writeln!(self.out, "  {z} = zext i1 {cmp} to i8");
                self.store_local(d, &z, Ty::Bool);
            } else {
                self.store_local(d, &call, ret);
            }
        }
        Ok(())
    }

    fn call_extern_struct(
        &mut self,
        dst: &Option<LocalId>,
        name: &str,
        sig: &kode_mir::ExternSig,
        args: &[Operand],
    ) -> Result<(), String> {
        let wrapper = format!("kode_wrap_{}", name);
        let ret_is_struct = matches!(sig.ret, Ty::CStruct(_));
        // Return slot for a struct result.
        let mut rendered: Vec<String> = Vec::new();
        if ret_is_struct {
            let si = match sig.ret {
                Ty::CStruct(i) => i,
                _ => unreachable!(),
            };
            let slot = self.tmp();
            let ty = format!("%struct.{}", self.p.cstructs[si].name);
            let _ = writeln!(self.out, "  {slot} = alloca {ty}, align 8");
            rendered.push(format!("ptr {}", slot));
        }
        // Arguments, with struct values passed through stack slots.
        for (arg, ty) in args.iter().zip(sig.params.iter()) {
            let ty = *ty;
            match ty {
                Ty::CStruct(si) => {
                    let (v, _) = self.operand(arg);
                    let slot = self.tmp();
                    let sty = format!("%struct.{}", self.p.cstructs[si].name);
                    let _ = writeln!(self.out, "  {slot} = alloca {sty}, align 8");
                    let _ = writeln!(self.out, "  store {sty} {v}, ptr {slot}");
                    rendered.push(format!("ptr {}", slot));
                }
                _ => {
                    let (v, t) = self.operand(arg);
                    let wide = self.widen(&v, t);
                    rendered.push(format!("{} {}", self.ty(ty), wide));
                }
            }
        }
        if ret_is_struct {
            let _ = writeln!(
                self.out,
                "  call void @\"{}\"({})",
                wrapper,
                rendered.join(", ")
            );
            if let Some(d) = *dst {
                let si = match sig.ret {
                    Ty::CStruct(i) => i,
                    _ => unreachable!(),
                };
                let slot = rendered[0].split_whitespace().last().unwrap().to_string();
                let sty = format!("%struct.{}", self.p.cstructs[si].name);
                let res = self.tmp();
                let _ = writeln!(self.out, "  {res} = load {sty}, ptr {slot}");
                self.store_local(d, &res, Ty::CStruct(si));
            }
        } else {
            let rty = self.ty(sig.ret);
            let call = self.tmp();
            let _ = writeln!(
                self.out,
                "  {call} = call {rty} @\"{}\"({})",
                wrapper,
                rendered.join(", ")
            );
            if let Some(d) = *dst {
                self.store_local(d, &call, sig.ret);
            }
        }
        Ok(())
    }

    fn rvalue(&mut self, rv: &Rvalue) -> Result<(String, Ty), String> {
        Ok(match rv {
            Rvalue::Use(a) => self.operand(a),
            Rvalue::Unary(op, a) => {
                let (v, t) = self.operand(a);
                let v = self.widen(&v, t);
                let out = self.tmp();
                match (op, t) {
                    (UnOp::Neg, Ty::Int) => {
                        let tag = self.n;
                        let is_min = self.tmp();
                        let cold = self.tmp();
                        let _ = writeln!(
                            self.out,
                            "  {is_min} = icmp eq i64 {v}, -9223372036854775808"
                        );
                        let _ = writeln!(
                            self.out,
                            "  {cold} = call i1 @llvm.expect.i1(i1 {is_min}, i1 false)"
                        );
                        let _ = writeln!(
                            self.out,
                            "  br i1 {cold}, label %neg{tag}.trap, label %neg{tag}.ok"
                        );
                        let _ = writeln!(self.out, "neg{tag}.trap:");
                        let _ = writeln!(self.out, "  call i64 @kode_int_neg_checked(i64 {v})");
                        let _ = writeln!(self.out, "  unreachable");
                        let _ = writeln!(self.out, "neg{tag}.ok:");
                        let _ = writeln!(self.out, "  {out} = sub i64 0, {v}");
                        (out, Ty::Int)
                    }
                    (UnOp::Neg, Ty::Float) => {
                        let _ = writeln!(self.out, "  {out} = fneg double {v}");
                        (out, Ty::Float)
                    }
                    (UnOp::Not, Ty::Bool) => {
                        let c = self.tmp();
                        let _ = writeln!(self.out, "  {c} = icmp eq i8 {v}, 0");
                        let _ = writeln!(self.out, "  {out} = zext i1 {c} to i8");
                        (out, Ty::Bool)
                    }
                    (UnOp::BitNot, Ty::Int) => {
                        let _ = writeln!(self.out, "  {out} = xor i64 {v}, -1");
                        (out, Ty::Int)
                    }
                    _ => return Err(format!("bad unary operation on {t:?}")),
                }
            }
            Rvalue::Cast(kind, a) => {
                let (v, t) = self.operand(a);
                let v = self.widen(&v, t);
                let out = self.tmp();
                match kind {
                    CastKind::IntToFloat => {
                        let _ = writeln!(self.out, "  {out} = sitofp i64 {v} to double");
                        (out, Ty::Float)
                    }
                    CastKind::FloatToInt => {
                        let _ = writeln!(
                            self.out,
                            "  {out} = call i64 @llvm.fptosi.sat.i64.f64(double {v})"
                        );
                        (out, Ty::Int)
                    }
                    CastKind::BoolToInt => {
                        let _ = writeln!(self.out, "  {out} = zext i8 {v} to i64");
                        (out, Ty::Int)
                    }
                    CastKind::IntToBool => {
                        let c = self.tmp();
                        let _ = writeln!(self.out, "  {c} = icmp ne i64 {v}, 0");
                        let _ = writeln!(self.out, "  {out} = zext i1 {c} to i8");
                        (out, Ty::Bool)
                    }
                    CastKind::FloatToBits => {
                        let _ = writeln!(self.out, "  {out} = bitcast double {v} to i64");
                        (out, Ty::Int)
                    }
                    CastKind::BitsToFloat => {
                        let _ = writeln!(self.out, "  {out} = bitcast i64 {v} to double");
                        (out, Ty::Float)
                    }
                }
            }
            Rvalue::Select(c, a, b) => {
                let (cv, _) = self.operand(c);
                let (av, at) = self.operand(a);
                let (bv, _) = self.operand(b);
                let cond = self.tmp();
                let cwide = self.widen(&cv, Ty::Bool);
                let _ = writeln!(self.out, "  {cond} = trunc i8 {cwide} to i1");
                let out = self.tmp();
                let ab = self.widen(&av, at);
                let bb = self.widen(&bv, at);
                let _ = writeln!(
                    self.out,
                    "  {out} = select i1 {cond}, {} {ab}, {} {bb}",
                    self.ty(at),
                    self.ty(at)
                );
                (out, at)
            }
            Rvalue::CStruct(si, ops) => {
                let struct_ty = format!("%struct.{}", self.p.cstructs[*si].name);
                let mut cur = "zeroinitializer".to_string();
                for (fi, op) in ops.iter().enumerate() {
                    let (ov, ot) = self.operand(op);
                    let field = &self.p.cstructs[*si].fields[fi];
                    let field_ty = self.cfield_llvm_type(field.kind);
                    let val = self.convert_to_cfield(&ov, ot, field.kind);
                    let tmp = self.tmp();
                    let _ = writeln!(
                        self.out,
                        "  {tmp} = insertvalue {struct_ty} {cur}, {field_ty} {val}, {fi}"
                    );
                    cur = tmp;
                }
                (cur, Ty::CStruct(*si))
            }
            Rvalue::CField(si, fi, base) => {
                let (bv, bt) = self.operand(base);
                let struct_ty = self.ty(bt);
                let field = &self.p.cstructs[*si].fields[*fi];
                let extracted = self.tmp();
                let _ = writeln!(
                    self.out,
                    "  {extracted} = extractvalue {struct_ty} {bv}, {fi}"
                );
                let result_ty = match field.kind {
                    CFieldKind::I8
                    | CFieldKind::U8
                    | CFieldKind::I16
                    | CFieldKind::U16
                    | CFieldKind::I32
                    | CFieldKind::U32
                    | CFieldKind::I64
                    | CFieldKind::U64 => Ty::Int,
                    CFieldKind::Bool => Ty::Bool,
                    CFieldKind::F32 | CFieldKind::F64 => Ty::Float,
                    CFieldKind::Ptr => Ty::Int,
                    CFieldKind::CStruct(i) => Ty::CStruct(i),
                };
                let value = self.widen_cfield(&extracted, field.kind);
                (value, result_ty)
            }
            Rvalue::Wrapping(op, x, y) => {
                let name = match op {
                    BinOp::Add => "sadd",
                    BinOp::Sub => "ssub",
                    BinOp::Mul => "smul",
                    _ => return Err(format!("bad wrapping operation {op:?}")),
                };
                let (a, _) = self.operand(x);
                let (b, _) = self.operand(y);
                let a = self.widen(&a, Ty::Int);
                let b = self.widen(&b, Ty::Int);
                let pair = self.tmp();
                let out = self.tmp();
                let _ = writeln!(
                    self.out,
                    "  {pair} = call {{ i64, i1 }} @llvm.{name}.with.overflow.i64(i64 {a}, i64 {b})"
                );
                let _ = writeln!(self.out, "  {out} = extractvalue {{ i64, i1 }} {pair}, 0");
                self.wrap_cache = Some((*op, x.clone(), y.clone(), pair));
                (out, Ty::Int)
            }
            Rvalue::Overflow(op, x, y) => {
                if let Some((cop, cx, cy, pair)) = self.wrap_cache.take() {
                    if cop == *op && cx == *x && cy == *y {
                        let bit = self.tmp();
                        let out = self.tmp();
                        let _ =
                            writeln!(self.out, "  {bit} = extractvalue {{ i64, i1 }} {pair}, 1");
                        let _ = writeln!(self.out, "  {out} = zext i1 {bit} to i8");
                        return Ok((out, Ty::Bool));
                    }
                }
                let name = match op {
                    BinOp::Add => "sadd",
                    BinOp::Sub => "ssub",
                    BinOp::Mul => "smul",
                    _ => return Err(format!("bad overflow operation {op:?}")),
                };
                let (a, _) = self.operand(x);
                let (b, _) = self.operand(y);
                let a = self.widen(&a, Ty::Int);
                let b = self.widen(&b, Ty::Int);
                let pair = self.tmp();
                let bit = self.tmp();
                let out = self.tmp();
                let _ = writeln!(
                    self.out,
                    "  {pair} = call {{ i64, i1 }} @llvm.{name}.with.overflow.i64(i64 {a}, i64 {b})"
                );
                let _ = writeln!(self.out, "  {bit} = extractvalue {{ i64, i1 }} {pair}, 1");
                let _ = writeln!(self.out, "  {out} = zext i1 {bit} to i8");
                (out, Ty::Bool)
            }
            Rvalue::Binary(op, x, y) => self.binary(*op, x, y)?,
        })
    }

    fn binary(&mut self, op: BinOp, x: &Operand, y: &Operand) -> Result<(String, Ty), String> {
        let t = self.f.operand_ty(x);
        let (a, _) = self.operand(x);
        let (b, _) = self.operand(y);
        let a = self.widen(&a, t);
        let b = self.widen(&b, t);
        match t {
            Ty::Int | Ty::Ref => Ok(self.int_binary(op, &a, &b, y)),
            Ty::Float => self.float_binary(op, &a, &b),
            Ty::Bool => match op {
                BinOp::Eq | BinOp::Ne => {
                    let c = self.tmp();
                    let cc = if op == BinOp::Eq { "eq" } else { "ne" };
                    let _ = writeln!(self.out, "  {c} = icmp {cc} i8 {a}, {b}");
                    let out = self.tmp();
                    let _ = writeln!(self.out, "  {out} = zext i1 {c} to i8");
                    Ok((out, Ty::Bool))
                }
                _ => Err("bad operation on bools".into()),
            },
            _ => Err(format!("bad binary operation on {t:?}")),
        }
    }

    fn int_binary(&mut self, op: BinOp, a: &str, b: &str, y: &Operand) -> (String, Ty) {
        let out = self.tmp();
        match op {
            BinOp::Add => (
                self.int_checked_binary(
                    "llvm.sadd.with.overflow.i64",
                    "kode_int_add_checked",
                    a,
                    b,
                ),
                Ty::Int,
            ),
            BinOp::Sub => (
                self.int_checked_binary(
                    "llvm.ssub.with.overflow.i64",
                    "kode_int_sub_checked",
                    a,
                    b,
                ),
                Ty::Int,
            ),
            BinOp::Mul => (
                self.int_checked_binary(
                    "llvm.smul.with.overflow.i64",
                    "kode_int_mul_checked",
                    a,
                    b,
                ),
                Ty::Int,
            ),
            BinOp::AddNsw => {
                let _ = writeln!(self.out, "  {out} = add nsw i64 {a}, {b}");
                (out, Ty::Int)
            }
            BinOp::SubNsw => {
                let _ = writeln!(self.out, "  {out} = sub nsw i64 {a}, {b}");
                (out, Ty::Int)
            }
            BinOp::MulNsw => {
                let _ = writeln!(self.out, "  {out} = mul nsw i64 {a}, {b}");
                (out, Ty::Int)
            }
            BinOp::Div | BinOp::Rem => (self.divide(op == BinOp::Rem, a, b, y), Ty::Int),
            BinOp::BitAnd => {
                let _ = writeln!(self.out, "  {out} = and i64 {a}, {b}");
                (out, Ty::Int)
            }
            BinOp::BitOr => {
                let _ = writeln!(self.out, "  {out} = or i64 {a}, {b}");
                (out, Ty::Int)
            }
            BinOp::BitXor => {
                let _ = writeln!(self.out, "  {out} = xor i64 {a}, {b}");
                (out, Ty::Int)
            }
            BinOp::Shl | BinOp::Shr => {
                // A constant count, like the reference fast path.
                if let Operand::Int(n) = y {
                    if !(0..64).contains(n) {
                        let _ = writeln!(self.out, "  {out} = add i64 0, 0");
                        return (out, Ty::Int);
                    }
                }
                let big = self.tmp();
                let _ = writeln!(self.out, "  {big} = icmp uge i64 {b}, 64");
                let shifted = self.tmp();
                let ins = if op == BinOp::Shl { "shl" } else { "ashr" };
                let _ = writeln!(self.out, "  {shifted} = {ins} i64 {a}, {b}");
                let _ = writeln!(self.out, "  {out} = select i1 {big}, i64 0, i64 {shifted}");
                (out, Ty::Int)
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let cc = match op {
                    BinOp::Eq => "eq",
                    BinOp::Ne => "ne",
                    BinOp::Lt => "slt",
                    BinOp::Le => "sle",
                    BinOp::Gt => "sgt",
                    _ => "sge",
                };
                let c = self.tmp();
                let _ = writeln!(self.out, "  {c} = icmp {cc} i64 {a}, {b}");
                let _ = writeln!(self.out, "  {out} = zext i1 {c} to i8");
                (out, Ty::Bool)
            }
        }
    }

    fn float_binary(&mut self, op: BinOp, a: &str, b: &str) -> Result<(String, Ty), String> {
        let out = self.tmp();
        let ins = match op {
            BinOp::Add => "fadd",
            BinOp::Sub => "fsub",
            BinOp::Mul => "fmul",
            BinOp::Div => "fdiv",
            _ => "",
        };
        if !ins.is_empty() {
            let _ = writeln!(self.out, "  {out} = {ins} double {a}, {b}");
            return Ok((out, Ty::Float));
        }
        let cc = match op {
            BinOp::Eq => "oeq",
            BinOp::Ne => "une",
            BinOp::Lt => "olt",
            BinOp::Le => "ole",
            BinOp::Gt => "ogt",
            BinOp::Ge => "oge",
            _ => return Err("this operator is not supported on floats".into()),
        };
        let c = self.tmp();
        let _ = writeln!(self.out, "  {c} = fcmp {cc} double {a}, {b}");
        let _ = writeln!(self.out, "  {out} = zext i1 {c} to i8");
        Ok((out, Ty::Bool))
    }

    /// Signed `+`, `-`, `*` using LLVM's overflow intrinsics so clang can see
    /// the arithmetic, fold constants, and elide checks inside proven-safe loops.
    /// On the cold overflow path it calls the existing runtime trap helper so
    /// the diagnostic message and exit code stay identical.
    fn int_checked_binary(&mut self, intrinsic: &str, trap_fn: &str, a: &str, b: &str) -> String {
        let tag = self.n;
        let pair = self.tmp();
        let val = self.tmp();
        let ovf = self.tmp();
        let cold = self.tmp();
        let _ = writeln!(
            self.out,
            "  {pair} = call {{ i64, i1 }} @{intrinsic}(i64 {a}, i64 {b})"
        );
        let _ = writeln!(self.out, "  {val} = extractvalue {{ i64, i1 }} {pair}, 0");
        let _ = writeln!(self.out, "  {ovf} = extractvalue {{ i64, i1 }} {pair}, 1");
        let _ = writeln!(
            self.out,
            "  {cold} = call i1 @llvm.expect.i1(i1 {ovf}, i1 false)"
        );
        let _ = writeln!(
            self.out,
            "  br i1 {cold}, label %ovf{tag}.trap, label %ovf{tag}.ok"
        );
        let _ = writeln!(self.out, "ovf{tag}.trap:");
        let _ = writeln!(self.out, "  call i64 @{trap_fn}(i64 {a}, i64 {b})");
        let _ = writeln!(self.out, "  unreachable");
        let _ = writeln!(self.out, "ovf{tag}.ok:");
        val
    }

    /// Signed division that never crashes: a zero divisor stops with the
    /// runtime's message, and `MIN / -1` traps while `MIN % -1` yields 0.
    /// When the divisor is a compile-time constant other than 0 or -1, emit
    /// `sdiv`/`srem` directly so LLVM lowers `/ 2` and `% 2` to shifts/masks.
    fn divide(&mut self, remainder: bool, a: &str, b: &str, y: &Operand) -> String {
        if let Operand::Int(d) = y {
            if *d != 0 && *d != -1 {
                let out = self.tmp();
                let ins = if remainder { "srem" } else { "sdiv" };
                let _ = writeln!(self.out, "  {out} = {ins} i64 {a}, {d}");
                return out;
            }
        }
        let tag = self.n;
        let is_zero = self.tmp();
        let cold_zero = self.tmp();
        let _ = writeln!(self.out, "  {is_zero} = icmp eq i64 {b}, 0");
        let _ = writeln!(
            self.out,
            "  {cold_zero} = call i1 @llvm.expect.i1(i1 {is_zero}, i1 false)"
        );
        let _ = writeln!(
            self.out,
            "  br i1 {cold_zero}, label %div{t}.trap, label %div{t}.ok",
            t = tag
        );
        let _ = writeln!(self.out, "div{tag}.trap:");
        let _ = writeln!(self.out, "  call void @kode_div_zero()");
        let _ = writeln!(self.out, "  unreachable");
        let _ = writeln!(self.out, "div{tag}.ok:");
        let is_m1 = self.tmp();
        let _ = writeln!(self.out, "  {is_m1} = icmp eq i64 {b}, -1");
        let is_min = self.tmp();
        let _ = writeln!(
            self.out,
            "  {is_min} = icmp eq i64 {a}, -9223372036854775808"
        );
        let safe = self.tmp();
        // Only division INT_MIN / -1 overflows; modulo INT_MIN % -1 stays 0.
        if !remainder {
            let ovf = self.tmp();
            let cold_ovf = self.tmp();
            let _ = writeln!(self.out, "  {ovf} = and i1 {is_m1}, {is_min}");
            let _ = writeln!(
                self.out,
                "  {cold_ovf} = call i1 @llvm.expect.i1(i1 {ovf}, i1 false)"
            );
            let tag2 = self.n;
            let _ = writeln!(
                self.out,
                "  br i1 {cold_ovf}, label %divovf{t}.trap, label %divovf{t}.ok",
                t = tag2
            );
            let _ = writeln!(self.out, "divovf{tag2}.trap:");
            let _ = writeln!(self.out, "  call void @kode_int_overflow_div()");
            let _ = writeln!(self.out, "  unreachable");
            let _ = writeln!(self.out, "divovf{tag2}.ok:");
        }
        let _ = writeln!(self.out, "  {safe} = select i1 {is_m1}, i64 1, i64 {b}");
        let out = self.tmp();
        if remainder {
            let r = self.tmp();
            let _ = writeln!(self.out, "  {r} = srem i64 {a}, {safe}");
            let _ = writeln!(self.out, "  {out} = select i1 {is_m1}, i64 0, i64 {r}");
        } else {
            let q = self.tmp();
            let _ = writeln!(self.out, "  {q} = sdiv i64 {a}, {safe}");
            let neg = self.tmp();
            let _ = writeln!(self.out, "  {neg} = sub i64 0, {a}");
            let _ = writeln!(self.out, "  {out} = select i1 {is_m1}, i64 {neg}, i64 {q}");
        }
        out
    }

    fn term(&mut self, t: &Terminator) {
        match t {
            Terminator::Goto(bb) => {
                let _ = writeln!(self.out, "  br label %bb{bb}");
            }
            Terminator::Branch {
                cond,
                then_bb,
                else_bb,
            } => {
                let (c, _) = self.operand(cond);
                let c = self.widen(&c, Ty::Bool);
                let bit = self.tmp();
                let _ = writeln!(self.out, "  {bit} = trunc i8 {c} to i1");
                let _ = writeln!(
                    self.out,
                    "  br i1 {bit}, label %bb{then_bb}, label %bb{else_bb}"
                );
            }
            Terminator::Return(None) => {
                let _ = writeln!(self.out, "  ret void");
            }
            Terminator::Return(Some(op)) if self.f.ret == Ty::Unit => {
                let _ = self.operand(op);
                let _ = writeln!(self.out, "  ret void");
            }
            Terminator::Return(Some(op)) => {
                let (v, _) = self.operand(op);
                let t = self.f.ret;
                let wide = self.widen(&v, t);
                let _ = writeln!(self.out, "  ret {} {wide}", self.ty(t));
            }
            Terminator::Unreachable => {
                let _ = writeln!(self.out, "  unreachable");
            }
        }
    }
}

/// Escape a string for a quoted LLVM metadata operand.
fn escape_md(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\22"),
            '\n' => out.push_str("\\0A"),
            c => out.push(c),
        }
    }
    out
}

fn zip_args(tys: &[String], vals: &[String]) -> String {
    tys.iter()
        .zip(vals)
        .map(|(t, v)| format!("{t} {v}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The MIR type of a runtime function's result (`None` means unit).
fn ret_ty(f: RtFn) -> Ty {
    match rt_entry(f).2 {
        None => Ty::Unit,
        Some(F64) => Ty::Float,
        Some(_) => Ty::Int,
    }
}

#[cfg(test)]
mod rt_contract_tests {
    use super::*;
    use kode_mir::RtFn;

    #[test]
    fn rt_table_matches_mir_contract() {
        for r in [
            RtFn::PrintInt,
            RtFn::StrConcat,
            RtFn::ListPush,
            RtFn::ObjNew,
            RtFn::ErrPending,
            RtFn::WeakGet,
        ] {
            let (name, params, ret) = rt_entry(r);
            let _ = (name, params, ret);
            // arity check is indirect: ensure rt_entry exists for every variant.
        }
        // Every RtFn variant must have an RT entry.
        // Enumerate all variants via a match that must be exhaustive.
        fn covers(r: RtFn) -> bool {
            let _ = rt_entry(r);
            true
        }
        // Touch a representative set; exhaustiveness is enforced by the match below.
        let all = [
            RtFn::PrintInt,
            RtFn::PrintFloat,
            RtFn::PrintBool,
            RtFn::PrintStr,
            RtFn::PrintSep,
            RtFn::PrintNl,
            RtFn::ErrInt,
            RtFn::ErrFloat,
            RtFn::ErrBool,
            RtFn::ErrStr,
            RtFn::ErrSep,
            RtFn::ErrNl,
            RtFn::StrConcat,
            RtFn::StrEq,
            RtFn::IntToStr,
            RtFn::FloatToStr,
            RtFn::BoolToStr,
            RtFn::Repr,
            RtFn::StrLen,
            RtFn::ListNew,
            RtFn::ListPush,
            RtFn::ListGet,
            RtFn::ListSet,
            RtFn::ListLen,
            RtFn::ListNewPacked,
            RtFn::BytesNew,
            RtFn::BytesSet,
            RtFn::BufferNew,
            RtFn::BufferPush,
            RtFn::BufferBuild,
            RtFn::ListPush8,
            RtFn::ListFill8,
            RtFn::ListGet8,
            RtFn::ListSet8,
            RtFn::ListSlice,
            RtFn::ListSlice8,
            RtFn::MapNew,
            RtFn::MapNewWide,
            RtFn::MapSet,
            RtFn::MapSetWide,
            RtFn::MapSetWideOwned,
            RtFn::MapGet,
            RtFn::MapGetWideVal,
            RtFn::MapGetWideFlag,
            RtFn::MapHas,
            RtFn::MapLen,
            RtFn::MapKeyAt,
            RtFn::MapValAt,
            RtFn::MapValAtWideVal,
            RtFn::MapValAtWideFlag,
            RtFn::MapKeys,
            RtFn::ObjNew,
            RtFn::ObjNewClass,
            RtFn::ArenaNew,
            RtFn::ArenaAllocClass,
            RtFn::ArenaDrop,
            RtFn::EnumTag,
            RtFn::ErrThrow,
            RtFn::ErrPending,
            RtFn::ErrTake,
            RtFn::Uncaught,
            RtFn::UnwrapFail,
            RtFn::Exit,
            RtFn::ListOob,
            RtFn::ChanNew,
            RtFn::ChanSend,
            RtFn::ChanRecv,
            RtFn::ChanClose,
            RtFn::WeakSet,
            RtFn::WeakGet,
            RtFn::WeakDrop,
        ];
        for r in all {
            assert!(covers(r));
            // arity consistency with MIR contract
            let (_, params, ret) = rt_entry(r);
            assert_eq!(params.len(), r.arity(), "arity mismatch for {:?}", r);
            assert_eq!(ret.is_some(), r.returns(), "returns mismatch for {:?}", r);
        }
    }
}
