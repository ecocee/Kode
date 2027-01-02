use super::*;

// ---- artifact and executable caches -------------------------------------

fn env_key() -> String {
    let mut s = String::new();
    for name in [
        "KODE_NO_STRIP",
        "KODE_STRIP",
        "KODE_WASM_CC",
        "KODE_WASM_LD",
        "KODE_CLANG",
        "KODE_HOME",
        "KODE_SDKROOT",
        "KODE_LINK_MAP",
    ] {
        if let Ok(v) = std::env::var(name) {
            s.push_str(&format!("{name}={}\u{1f}", esc(&v)));
        }
    }
    s
}

fn target_pack_key(target: &kode_target::TargetSpec) -> String {
    if target.is_host() || target.wasm {
        return String::new();
    }
    let Some(dir) = crate::target::pack_archive_dir(target) else {
        return "missing".into();
    };
    std::fs::read(dir.join("pack.toml"))
        .map(|b| kode_toolchain::sha256::hex(&b))
        .unwrap_or_else(|_| "missing".into())
}

pub(crate) fn exe_key_for(
    opts: &Options,
    ghash: &str,
    mode: Mode,
    target: &kode_target::TargetSpec,
) -> String {
    let s = format!(
        "{}|graph={ghash}|exe|release={}|link={}|runtime={}|env={}|pack={}",
        base_obj_config(opts, mode, target),
        opts.release,
        link_args_key(opts),
        runtime_hash(),
        env_key(),
        target_pack_key(target)
    );
    kode_toolchain::sha256::hex(s.as_bytes())
}

fn exe_cache_path(key: &str) -> Option<PathBuf> {
    Some(cache_root()?.join("exes").join(format!("{key}.bin")))
}

/// Path of a cached executable if it exists. The caller still links only after
/// re-validating the graph hash it passed in.
pub(crate) fn cached_exe_path(key: &str) -> Option<PathBuf> {
    let path = exe_cache_path(key)?;
    if path.is_file() {
        Some(path)
    } else {
        None
    }
}

fn set_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

pub(crate) fn save_cached_exe(key: &str, exe_path: &Path) -> Result<(), String> {
    let Some(dest) = exe_cache_path(key) else {
        return Ok(());
    };
    let bytes = match std::fs::read(exe_path) {
        Ok(b) => b,
        Err(e) => {
            if cfg!(windows) && exe_path.extension().is_none() {
                std::fs::read(exe_path.with_extension("exe"))
                    .map_err(|e2| format!("cannot read executable: {e2}"))?
            } else {
                return Err(format!("cannot read executable: {e}"));
            }
        }
    };
    let parent = dest.parent().ok_or("bad cache path")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("cannot create cache: {e}"))?;
    let tmp = dest.with_extension(format!(
        "tmp.{}.{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::write(&tmp, &bytes).map_err(|e| format!("cannot write cache: {e}"))?;
    set_executable(&tmp);
    if let Err(e) = std::fs::rename(&tmp, &dest) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("cannot store executable cache: {e}"));
    }
    Ok(())
}

pub(crate) fn copy_cached_exe(key: &str, out: &Path) -> Result<(), String> {
    let src = cached_exe_path(key).ok_or("cached executable is missing")?;
    let bytes = std::fs::read(&src).map_err(|e| format!("cannot read cached executable: {e}"))?;
    let target_out = if cfg!(windows) && out.extension().is_none() {
        out.with_extension("exe")
    } else {
        out.to_path_buf()
    };
    if let Some(parent) = target_out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    std::fs::write(&target_out, bytes)
        .map_err(|e| format!("cannot write {}: {e}", target_out.display()))?;
    set_executable(&target_out);
    Ok(())
}

pub(crate) fn run_cached_exe(key: &str, args: &[String]) -> Result<u8, String> {
    let path = cached_exe_path(key).ok_or("cached executable is missing")?;
    let status = std::process::Command::new(&path)
        .args(args)
        .status()
        .map_err(|e| format!("cannot run the program: {e}"))?;
    Ok(status.code().unwrap_or(1) as u8)
}

// ---- test result cache --------------------------------------------------

fn test_result_path(key: &str) -> Option<PathBuf> {
    Some(cache_root()?.join("tests").join(format!("{key}.res")))
}

pub(crate) fn load_test_result(key: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    let bytes = std::fs::read(test_result_path(key)?).ok()?;
    let mut rest = bytes.strip_prefix(b"KODET1\n")?;
    let nl = rest.iter().position(|&b| b == b'\n')?;
    let out_len: usize = std::str::from_utf8(&rest[..nl]).ok()?.parse().ok()?;
    rest = &rest[nl + 1..];
    if rest.len() < out_len {
        return None;
    }
    let stdout = rest[..out_len].to_vec();
    rest = &rest[out_len..];
    rest = rest.strip_prefix(b"\n")?;
    let nl = rest.iter().position(|&b| b == b'\n')?;
    let err_len: usize = std::str::from_utf8(&rest[..nl]).ok()?.parse().ok()?;
    rest = &rest[nl + 1..];
    if rest.len() < err_len {
        return None;
    }
    let stderr = rest[..err_len].to_vec();
    Some((stdout, stderr))
}

pub(crate) fn remove_test_result(key: &str) {
    if let Some(path) = test_result_path(key) {
        let _ = std::fs::remove_file(path);
    }
}

pub(crate) fn store_test_result(key: &str, stdout: &[u8], stderr: &[u8]) {
    let Some(path) = test_result_path(key) else {
        return;
    };
    let mut data = Vec::new();
    data.extend_from_slice(b"KODET1\n");
    data.extend_from_slice(format!("{}\n", stdout.len()).as_bytes());
    data.extend_from_slice(stdout);
    data.push(b'\n');
    data.extend_from_slice(format!("{}\n", stderr.len()).as_bytes());
    data.extend_from_slice(stderr);
    let _ = atomic_write(&path, &data);
}

// ---- per-function object cache ------------------------------------------

/// Per-function objects are only safe without debug info, wasm, or a request
/// to keep IR on disk. Works for both external `clang` and bundled `kode-codegen`.
pub(crate) fn function_cache_possible(opts: &Options, target: &kode_target::TargetSpec) -> bool {
    enabled(opts)
        && !opts.debug
        && !opts.debug_info
        && !target.wasm
        && std::env::var_os("KODE_LLVM_KEEP_IR").is_none()
}

fn func_cache_dir() -> Option<PathBuf> {
    Some(cache_root()?.join("functions"))
}

fn func_cache_path(key: &str) -> Option<PathBuf> {
    Some(func_cache_dir()?.join(format!("{key}.o")))
}

fn sym_func(mir: &MirProgram, i: usize) -> String {
    if i == mir.entry {
        "kode_script_main".to_string()
    } else {
        format!("kode_fn_{}", mir.funcs[i].name)
    }
}

fn func_sig_text(mir: &MirProgram, i: usize) -> String {
    let Some(f) = mir.funcs.get(i) else {
        return format!("func?{i}");
    };
    format!("{}|{:?}|{:?}", sym_func(mir, i), f.param_tys(), f.ret)
}

fn unit_sig_text(label: &str, f: &MirFunc) -> String {
    format!(
        "{label}|{:?}|{:?}|{:?}",
        f.param_tys(),
        f.ret,
        f.param_count
    )
}

fn norm_operand(mir: &MirProgram, syms: &[String], op: &Operand) -> String {
    match op {
        Operand::Local(id) => format!("L{id:?}"),
        Operand::Int(v) => format!("I{v}"),
        Operand::Float(v) => format!("F{:016x}", v.to_bits()),
        Operand::Bool(v) => format!("B{v}"),
        Operand::Str(i) => format!(
            "S{}",
            syms.get(*i).cloned().unwrap_or_else(|| format!("?{i}"))
        ),
        Operand::NullRef => "N".into(),
        Operand::Thunk(i) => format!(
            "TH{}",
            mir.thunks
                .get(*i)
                .map(|f| unit_sig_text(&format!("kode_thunk_{i}"), f))
                .unwrap_or_else(|| format!("kode_thunk_{i}"))
        ),
        Operand::FuncAddr(i) => format!("FA{}", func_sig_text(mir, *i)),
        Operand::ClosureFn(i) => format!(
            "CF{}",
            mir.closures
                .get(*i)
                .map(|f| unit_sig_text(&format!("kode_closure_{i}"), f))
                .unwrap_or_else(|| format!("kode_closure_{i}"))
        ),
        Operand::FnVal(i) => format!(
            "FV{}",
            mir.fnvals
                .get(*i)
                .map(|f| unit_sig_text(&format!("kode_fnval_{i}"), f))
                .unwrap_or_else(|| format!("kode_fnval_{i}"))
        ),
    }
}

fn norm_rvalue(mir: &MirProgram, syms: &[String], r: &Rvalue) -> String {
    match r {
        Rvalue::Use(a) => format!("Use({})", norm_operand(mir, syms, a)),
        Rvalue::Unary(op, a) => {
            format!("Unary({op:?},{})", norm_operand(mir, syms, a))
        }
        Rvalue::Binary(op, a, b) => format!(
            "Binary({op:?},{},{})",
            norm_operand(mir, syms, a),
            norm_operand(mir, syms, b)
        ),
        Rvalue::Wrapping(op, a, b) => format!(
            "Wrap({op:?},{},{})",
            norm_operand(mir, syms, a),
            norm_operand(mir, syms, b)
        ),
        Rvalue::Overflow(op, a, b) => format!(
            "Ovf({op:?},{},{})",
            norm_operand(mir, syms, a),
            norm_operand(mir, syms, b)
        ),
        Rvalue::Cast(k, a) => {
            format!("Cast({k:?},{})", norm_operand(mir, syms, a))
        }
        Rvalue::Select(a, b, c) => format!(
            "Select({},{},{})",
            norm_operand(mir, syms, a),
            norm_operand(mir, syms, b),
            norm_operand(mir, syms, c)
        ),
        Rvalue::CStruct(si, ops) => format!(
            "CStruct({si},{})",
            ops.iter()
                .map(|o| norm_operand(mir, syms, o))
                .collect::<Vec<_>>()
                .join(",")
        ),
        Rvalue::CField(si, fi, a) => format!("CField({si},{fi},{})", norm_operand(mir, syms, a)),
    }
}

fn norm_callee(mir: &MirProgram, c: &Callee) -> String {
    match c {
        Callee::User(i) => format!("U{}", func_sig_text(mir, *i)),
        Callee::Rt(f) => format!("R{f:?}"),
        Callee::Std(i) => mir
            .std_sigs
            .get(*i)
            .map(|s| format!("SD{}|{:?}|{:?}", s.name, s.params, s.ret))
            .unwrap_or_else(|| format!("SD?{i}")),
        Callee::Extern(n) => {
            let sig = mir
                .externs
                .iter()
                .find(|e| e.name == *n)
                .map(|e| format!("|{:?}|{:?}", e.params, e.ret))
                .unwrap_or_default();
            format!("X{n}{sig}")
        }
    }
}

fn norm_inst(mir: &MirProgram, syms: &[String], i: &Inst) -> String {
    match i {
        Inst::Assign { dst, rv } => {
            format!("A({dst:?}={})", norm_rvalue(mir, syms, rv))
        }
        Inst::Call { dst, callee, args } => {
            let a: Vec<String> = args.iter().map(|x| norm_operand(mir, syms, x)).collect();
            format!("C({dst:?},{},{})", norm_callee(mir, callee), a.join(","))
        }
        Inst::Load {
            dst,
            base,
            offset,
            ty,
        } => format!(
            "L({dst:?},{},{offset},{ty:?})",
            norm_operand(mir, syms, base)
        ),
        Inst::CallIndirect { dst, callee, args } => {
            let a: Vec<String> = args.iter().map(|x| norm_operand(mir, syms, x)).collect();
            format!(
                "CI({dst:?},{},{})",
                norm_operand(mir, syms, callee),
                a.join(",")
            )
        }
        Inst::Store {
            base,
            offset,
            value,
        } => format!(
            "S({},{offset},{})",
            norm_operand(mir, syms, base),
            norm_operand(mir, syms, value)
        ),
        Inst::Retain(a) => format!("R({})", norm_operand(mir, syms, a)),
        Inst::Release(a) => format!("D({})", norm_operand(mir, syms, a)),
    }
}

fn norm_term(mir: &MirProgram, syms: &[String], t: &Terminator) -> String {
    match t {
        Terminator::Goto(b) => format!("G{b:?}"),
        Terminator::Branch {
            cond,
            then_bb,
            else_bb,
        } => format!(
            "Br({},{then_bb:?},{else_bb:?})",
            norm_operand(mir, syms, cond)
        ),
        Terminator::Return(v) => format!(
            "Ret({})",
            v.as_ref()
                .map(|x| norm_operand(mir, syms, x))
                .unwrap_or_default()
        ),
        Terminator::Unreachable => "U".into(),
    }
}

fn normalized_func(mir: &MirProgram, syms: &[String], label: &str, f: &MirFunc) -> String {
    let mut s = format!("{label}|{}|{}|{:?}|locals=", f.name, f.param_count, f.ret);
    for l in &f.locals {
        s.push_str(&format!("{:?},", l.ty));
    }
    s.push_str("|blocks=");
    for (bi, b) in f.blocks.iter().enumerate() {
        s.push_str(&format!("B{bi}{{"));
        for inst in &b.insts {
            s.push_str(&norm_inst(mir, syms, inst));
            s.push(';');
        }
        s.push_str(&norm_term(mir, syms, &b.term));
        s.push('}');
    }
    s
}

/// Emit (or reuse) one object per MIR function plus the shared strings object.
/// Only changed units are compiled, in one clang invocation.
pub(crate) fn objects_incremental(
    _opts: &Options,
    mir: &MirProgram,
    mode: Mode,
    opt_flag: &str,
    target: &kode_target::TargetSpec,
) -> Result<Vec<Vec<u8>>, String> {
    let base = format!(
        "func-v1|{}|{}|mode={}|opt={opt_flag}|sanitize={}|codegen={}",
        compiler_id(),
        target_key(target),
        mode_key(mode),
        sanitize_env(),
        codegen_id()
    );
    let ctx = base.as_str();
    let syms = kode_llvm::string_symbols(mir);

    // Normalize every function once. The normalized text is the per-function
    // identity; groups of functions are the compilation unit, because clang
    // pays a fixed per-input cost that made tens of thousands of one-function
    // modules slow on a cold build.
    let mut units: Vec<(kode_llvm::Unit, String)> = Vec::with_capacity(
        mir.funcs.len() + mir.thunks.len() + mir.closures.len() + mir.fnvals.len(),
    );
    let mut texts: Vec<String> = Vec::new();
    let push =
        |u: kode_llvm::Unit, label: &str, f: &MirFunc, units: &mut Vec<_>, texts: &mut Vec<_>| {
            units.push((u, label.to_string()));
            texts.push(normalized_func(mir, &syms, label, f));
        };
    for (i, f) in mir.funcs.iter().enumerate() {
        let label = format!("func:{}", sym_func(mir, i));
        push(kode_llvm::Unit::Func(i), &label, f, &mut units, &mut texts);
    }
    for (i, f) in mir.thunks.iter().enumerate() {
        push(
            kode_llvm::Unit::Thunk(i),
            &format!("thunk:{i}"),
            f,
            &mut units,
            &mut texts,
        );
    }
    for (i, f) in mir.closures.iter().enumerate() {
        push(
            kode_llvm::Unit::Closure(i),
            &format!("closure:{i}"),
            f,
            &mut units,
            &mut texts,
        );
    }
    for (i, f) in mir.fnvals.iter().enumerate() {
        push(
            kode_llvm::Unit::FnVal(i),
            &format!("fnval:{i}"),
            f,
            &mut units,
            &mut texts,
        );
    }

    const GROUP: usize = 128;
    let mut groups: Vec<(String, Vec<kode_llvm::Unit>)> = Vec::new();
    let mut keys_in_order: Vec<String> = Vec::new();
    for chunk in 0..units.len().div_ceil(GROUP) {
        let start = chunk * GROUP;
        let end = (start + GROUP).min(units.len());
        let mut body = String::new();
        let mut group_units = Vec::with_capacity(end - start);
        for i in start..end {
            body.push_str(&texts[i]);
            body.push('\n');
            group_units.push(units[i].0);
        }
        let key = kode_toolchain::sha256::hex(format!("{ctx}\nGROUP\n{body}").as_bytes());
        keys_in_order.push(key.clone());
        groups.push((key, group_units));
    }

    // Shared string table object, ordered first.
    let strings_key = if !mir.strings.is_empty() {
        let mut pairs: Vec<String> = syms
            .iter()
            .zip(&mir.strings)
            .map(|(sym, text)| format!("{sym}={text:?}"))
            .collect();
        pairs.sort();
        pairs.dedup();
        let key = kode_toolchain::sha256::hex(
            format!("{base}\nSTRINGS\n{}", pairs.join("\n")).as_bytes(),
        );
        keys_in_order.insert(0, key.clone());
        Some(key)
    } else {
        None
    };

    // Read cached objects; collect misses.
    let mut cached: HashMap<String, Vec<u8>> = HashMap::new();
    let mut missing_groups: Vec<(String, Vec<kode_llvm::Unit>)> = Vec::new();
    let mut missing_strings = false;
    for key in &keys_in_order {
        let hit = func_cache_path(key)
            .and_then(|p| std::fs::read(p).ok())
            .filter(|b| !b.is_empty());
        if let Some(bytes) = hit {
            cached.insert(key.clone(), bytes);
        } else if Some(key) == strings_key.as_ref() {
            missing_strings = true;
        } else if let Some((_, us)) = groups.iter().find(|(k, _)| k == key) {
            missing_groups.push((key.clone(), us.clone()));
        }
    }

    if missing_strings || !missing_groups.is_empty() {
        let dir = crate::tmpdir::private_dir("inc")?;
        let mut irs: Vec<String> = Vec::new();
        let mut keys: Vec<String> = Vec::new();
        if missing_strings {
            if let Some(key) = &strings_key {
                irs.push(kode_llvm::emit_strings_table(mir, target)?);
                keys.push(key.clone());
            }
        }
        for (key, group_units) in &missing_groups {
            irs.push(kode_llvm::emit_units(mir, group_units, target)?);
            keys.push(key.clone());
        }
        let objs: Vec<PathBuf> = keys.iter().map(|k| dir.join(format!("{k}.o"))).collect();
        let inputs: Vec<(&str, &Path)> = irs
            .iter()
            .zip(&objs)
            .map(|(s, p)| (s.as_str(), p.as_path()))
            .collect();
        let result = kode_llvm::compile_ir_batch_for(&inputs, opt_flag, target);
        if let Err(e) = result {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e.to_string());
        }
        for (key, obj) in keys.iter().zip(&objs) {
            let bytes =
                std::fs::read(obj).map_err(|e| format!("cannot read compiled object: {e}"))?;
            cached.insert(key.clone(), bytes.clone());
            if let Some(dest) = func_cache_path(key) {
                let _ = atomic_write(&dest, &bytes);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    let mut objects = Vec::new();
    for key in &keys_in_order {
        if let Some(bytes) = cached.get(key) {
            objects.push(bytes.clone());
        }
    }
    Ok(objects)
}
