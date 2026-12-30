use super::interface::*;
use super::*;

// ---- cached diagnostics and check state ---------------------------------

#[derive(Clone, Debug)]
struct CachedDiag {
    file: String,
    severity: char,
    code: String,
    message: String,
    help: String,
    start: usize,
    end: usize,
}

#[derive(Clone, Debug, Default)]
struct CheckState {
    compiler: String,
    config: String,
    graph: ModuleGraph,
    errors: Vec<CachedDiag>,
    warnings: Vec<CachedDiag>,
    interfaces: HashMap<String, String>,
    names: HashMap<String, Vec<String>>,
    throws: HashMap<String, bool>,
    /// Files that mention a generic declaration. Changing such a file can add
    /// or remove a generic instantiation whose diagnostic lives in another
    /// file, so those changes use the full check.
    generic_files: BTreeSet<String>,
}

fn diag_to_cached(d: &Diagnostic, map: &SourceMap) -> Option<CachedDiag> {
    let (f, local) = map.file_at(d.span.start)?;
    let start = local.min(f.text.len());
    let end = d.span.end.saturating_sub(f.start).min(f.text.len());
    Some(CachedDiag {
        file: f.name.clone(),
        severity: if d.severity == Severity::Error {
            'e'
        } else {
            'w'
        },
        code: d.code.to_string(),
        message: d.message.clone(),
        help: d.help.clone().unwrap_or_default(),
        start,
        end: end.max(start),
    })
}

fn cached_to_diag(c: &CachedDiag, map: &SourceMap) -> Option<Diagnostic> {
    let base = map.start_of(&c.file)?;
    let code: &'static str = Box::leak(c.code.clone().into_boxed_str());
    let severity = if c.severity == 'e' {
        Severity::Error
    } else {
        Severity::Warning
    };
    let mut d = Diagnostic {
        severity,
        code,
        message: c.message.clone(),
        span: Span::new(base + c.start, base + c.end),
        help: if c.help.is_empty() {
            None
        } else {
            Some(c.help.clone())
        },
    };
    if d.help.is_none() {
        d.help = None;
    }
    Some(d)
}

fn encode_check_state(s: &CheckState) -> String {
    let mut lines = vec![
        CHECK_FORMAT.to_string(),
        format!("C\t{}\t{}", esc(&s.compiler), esc(&s.config)),
    ];
    encode_graph(&s.graph, &mut lines);
    for (file, hash) in &s.interfaces {
        lines.push(format!("I\t{}\t{}", esc(file), hash));
    }
    let mut names: Vec<String> = s.names.keys().cloned().collect();
    names.sort();
    for file in names {
        let mut ns = s.names.get(&file).cloned().unwrap_or_default();
        ns.sort();
        ns.dedup();
        for n in ns {
            lines.push(format!("N\t{}\t{}", esc(&file), esc(&n)));
        }
    }
    for d in &s.errors {
        lines.push(format!(
            "D\t{}\te\t{}\t{}\t{}\t{}\t{}",
            esc(&d.file),
            esc(&d.code),
            d.start,
            d.end,
            esc(&d.message),
            esc(&d.help)
        ));
    }
    for d in &s.warnings {
        lines.push(format!(
            "D\t{}\tw\t{}\t{}\t{}\t{}\t{}",
            esc(&d.file),
            esc(&d.code),
            d.start,
            d.end,
            esc(&d.message),
            esc(&d.help)
        ));
    }
    let mut throws: Vec<(&String, &bool)> = s.throws.iter().collect();
    throws.sort_by(|a, b| a.0.cmp(b.0));
    for (name, v) in throws {
        lines.push(format!("T\t{}\t{}", esc(name), usize::from(*v)));
    }
    for f in &s.generic_files {
        lines.push(format!("G\t{}", esc(f)));
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

fn decode_check_state(text: &str) -> Option<CheckState> {
    let mut lines = text.lines();
    if lines.next()? != CHECK_FORMAT {
        return None;
    }
    let mut s = CheckState::default();
    let mut seen_c = false;
    for line in lines {
        let mut it = line.split('\t');
        let tag = it.next().unwrap_or("");
        match tag {
            "C" => {
                s.compiler = unesc(it.next()?);
                s.config = unesc(it.next()?);
                seen_c = true;
            }
            "F" | "E" | "W" | "M" => decode_graph_line(line, &mut s.graph),
            "I" => {
                let file = unesc(it.next()?);
                let hash = it.next()?.to_string();
                s.interfaces.insert(file, hash);
            }
            "N" => {
                let file = unesc(it.next()?);
                let name = unesc(it.next()?);
                s.names.entry(file).or_default().push(name);
            }
            "D" => {
                let file = unesc(it.next()?);
                let sev = it.next()?.chars().next().unwrap_or('e');
                let code = unesc(it.next()?);
                let start: usize = it.next()?.parse().ok()?;
                let end: usize = it.next()?.parse().ok()?;
                let message = unesc(it.next()?);
                let help = unesc(it.next()?);
                let d = CachedDiag {
                    file,
                    severity: sev,
                    code,
                    message,
                    help,
                    start,
                    end,
                };
                if sev == 'e' {
                    s.errors.push(d);
                } else {
                    s.warnings.push(d);
                }
            }
            "T" => {
                let name = unesc(it.next()?);
                let v = it.next()? == "1";
                s.throws.insert(name, v);
            }
            "G" => {
                s.generic_files.insert(unesc(it.next()?));
            }
            _ => {}
        }
    }
    if !seen_c {
        return None;
    }
    Some(s)
}

fn check_state_path(entry: &str) -> Option<PathBuf> {
    Some(
        cache_root()?
            .join("check")
            .join(format!("{}.state", project_key(entry))),
    )
}

fn load_check_state(entry: &str) -> Option<CheckState> {
    let path = check_state_path(entry)?;
    let text = std::fs::read_to_string(path).ok()?;
    decode_check_state(&text)
}

fn fast_check_path(entry: &str) -> Option<PathBuf> {
    Some(
        cache_root()?
            .join("check")
            .join(format!("{}.fast", project_key(entry))),
    )
}

fn file_stat(path: &Path) -> Option<(u64, u64, u32)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let dur = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    let nsec = dur.subsec_nanos();
    // Coarse 1-second filesystems (nsec == 0) fall back to the SHA-256 cache.
    if nsec == 0 {
        return None;
    }
    Some((meta.len(), dur.as_secs(), nsec))
}

fn exe_stat() -> Option<(u64, u64, u32)> {
    let exe = std::env::current_exe().ok()?;
    file_stat(&exe)
}

fn fast_unesc(s: &str) -> std::borrow::Cow<'_, str> {
    if s.contains('\\') {
        std::borrow::Cow::Owned(unesc(s))
    } else {
        std::borrow::Cow::Borrowed(s)
    }
}

fn save_fast_check(opts: &Options, entry: &str, state: &CheckState) {
    if !enabled(opts) {
        return;
    }
    let Some(path) = fast_check_path(entry) else {
        return;
    };
    if !state.errors.is_empty() || !state.warnings.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    let Some((exe_len, exe_sec, exe_nsec)) = exe_stat() else {
        let _ = std::fs::remove_file(path);
        return;
    };
    let target = opts.target.as_deref().unwrap_or("");
    let mut out = String::from("KODEICF 2\n");
    out.push_str(&format!(
        "E\t{}\t{exe_len}\t{exe_sec}\t{exe_nsec}\t{}\n",
        esc(env!("CARGO_PKG_VERSION")),
        esc(target)
    ));
    for m in &state.graph.manifests {
        let Some((len, sec, nsec)) = file_stat(&m.path) else {
            let _ = std::fs::remove_file(path);
            return;
        };
        let m_str = m.path.to_string_lossy();
        out.push_str(&format!("M\t{len}\t{sec}\t{nsec}\t{}\n", esc(&m_str)));
    }
    for w in &state.graph.watch {
        let existed = u8::from(w.existed);
        let w_str = w.path.to_string_lossy();
        out.push_str(&format!("W\t{existed}\t{}\n", esc(&w_str)));
    }
    for f in &state.graph.files {
        if f.embedded {
            out.push_str("F\t1\t0\t0\t0\t\n");
        } else {
            let Some((len, sec, nsec)) = file_stat(&f.path) else {
                let _ = std::fs::remove_file(path);
                return;
            };
            let f_str = f.path.to_string_lossy();
            out.push_str(&format!("F\t0\t{len}\t{sec}\t{nsec}\t{}\n", esc(&f_str)));
        }
    }
    let _ = atomic_write(&path, out.as_bytes());
}

fn try_fast_check(opts: &Options, entry: &str) -> bool {
    if std::env::var_os("KODE_INCREMENTAL_STRICT_HASH").is_some() {
        return false;
    }
    let Some(path) = fast_check_path(entry) else {
        return false;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let mut lines = text.lines();
    if lines.next() != Some("KODEICF 2") {
        return false;
    }
    let Some((cur_exe_len, cur_exe_sec, cur_exe_nsec)) = exe_stat() else {
        return false;
    };
    let cur_target = opts.target.as_deref().unwrap_or("");
    let mut saw_header = false;
    let mut saw_file = false;
    for line in lines {
        let mut p = line.split('\t');
        match p.next() {
            Some("E") => {
                let (Some(ver), Some(l), Some(s), Some(ns), Some(tgt), None) =
                    (p.next(), p.next(), p.next(), p.next(), p.next(), p.next())
                else {
                    return false;
                };
                let (Ok(len), Ok(sec), Ok(nsec)) =
                    (l.parse::<u64>(), s.parse::<u64>(), ns.parse::<u32>())
                else {
                    return false;
                };
                if fast_unesc(ver).as_ref() != env!("CARGO_PKG_VERSION")
                    || (len, sec, nsec) != (cur_exe_len, cur_exe_sec, cur_exe_nsec)
                    || fast_unesc(tgt).as_ref() != cur_target
                {
                    return false;
                }
                saw_header = true;
            }
            Some("M") => {
                let (Some(l), Some(s), Some(ns), Some(m), None) =
                    (p.next(), p.next(), p.next(), p.next(), p.next())
                else {
                    return false;
                };
                let (Ok(len), Ok(sec), Ok(nsec)) =
                    (l.parse::<u64>(), s.parse::<u64>(), ns.parse::<u32>())
                else {
                    return false;
                };
                if file_stat(Path::new(fast_unesc(m).as_ref())) != Some((len, sec, nsec)) {
                    return false;
                }
            }
            Some("W") => {
                let (Some(e), Some(w), None) = (p.next(), p.next(), p.next()) else {
                    return false;
                };
                if Path::new(fast_unesc(w).as_ref()).exists() != (e == "1") {
                    return false;
                }
            }
            Some("F") => {
                let (Some(emb), Some(l), Some(s), Some(ns), Some(name), None) =
                    (p.next(), p.next(), p.next(), p.next(), p.next(), p.next())
                else {
                    return false;
                };
                if emb != "1" {
                    let (Ok(len), Ok(sec), Ok(nsec)) =
                        (l.parse::<u64>(), s.parse::<u64>(), ns.parse::<u32>())
                    else {
                        return false;
                    };
                    if file_stat(Path::new(fast_unesc(name).as_ref())) != Some((len, sec, nsec)) {
                        return false;
                    }
                }
                saw_file = true;
            }
            _ => return false,
        }
    }
    saw_header && saw_file
}

fn save_check_state(opts: &Options, entry: &str, state: &CheckState) {
    if !enabled(opts) {
        return;
    }
    let Some(path) = check_state_path(entry) else {
        return;
    };
    let _ = atomic_write(&path, encode_check_state(state).as_bytes());
    save_fast_check(opts, entry, state);
}

// ---- kode check ---------------------------------------------------------

fn finish_check(
    opts: &Options,
    file: &str,
    map: &SourceMap,
    errors: &[Diagnostic],
    warnings: &[Diagnostic],
    started: Instant,
) -> Result<u8, String> {
    if !errors.is_empty() {
        report(opts.json, map, errors);
        return Ok(1);
    }
    report(opts.json, map, warnings);
    if opts.strict && !warnings.is_empty() {
        return Ok(1);
    }
    if !opts.json {
        let on = crate::style::on_stderr();
        eprintln!("{} {file} has no errors", crate::style::green(on, "ok:"));
        eprintln!(
            "{}",
            crate::style::dim(
                on,
                &format!("checked in {}", crate::style::millis(started.elapsed()))
            )
        );
    }
    Ok(0)
}

/// `kode check`, using the cached diagnostics when the whole graph is unchanged
/// and selective semantic checking when only bodies changed.
pub(crate) fn check_command(opts: &Options, file: &str) -> Result<u8, String> {
    let started = Instant::now();
    if !enabled(opts) {
        let checked = match compile::front_end(opts, file) {
            Ok(f) => f,
            Err(code) => return Ok(code),
        };
        report(opts.json, &checked.map, &checked.checked.warnings);
        if opts.strict && !checked.checked.warnings.is_empty() {
            return Ok(1);
        }
        if !opts.json {
            let on = crate::style::on_stderr();
            eprintln!("{} {file} has no errors", crate::style::green(on, "ok:"));
            eprintln!(
                "{}",
                crate::style::dim(
                    on,
                    &format!("checked in {}", crate::style::millis(started.elapsed()))
                )
            );
        }
        return Ok(0);
    }

    // Sub-millisecond fast path: when the previous check was completely clean
    // (no errors or warnings) and every file/manifest still matches (size,
    // nanosecond mtime) and watched import paths, no hashing or parsing is needed.
    if try_fast_check(opts, file) {
        if opts.self_profile {
            let on = crate::style::on_stderr();
            eprintln!(
                "{}",
                crate::style::dim(
                    on,
                    &format!(
                        "profile: fast_cache={} total={}",
                        crate::style::millis(started.elapsed()),
                        crate::style::millis(started.elapsed())
                    )
                )
            );
        }
        if !opts.json {
            let on = crate::style::on_stderr();
            eprintln!("{} {file} has no errors", crate::style::green(on, "ok:"));
            eprintln!(
                "{}",
                crate::style::dim(
                    on,
                    &format!("checked in {}", crate::style::millis(started.elapsed()))
                )
            );
        }
        return Ok(0);
    }

    let compiler = compiler_id();
    let config = check_config(opts);

    let t_probe_done = Instant::now();
    // Fast path: every file, manifest and watched import path still matches
    // the last check, so no parsing or checking is needed.
    if let Some(state) = load_check_state(file) {
        if state.compiler == compiler && state.config == config {
            if let Some(map) = validate_graph_with_map(&state.graph) {
                if opts.self_profile {
                    let on = crate::style::on_stderr();
                    eprintln!(
                        "{}",
                        crate::style::dim(
                            on,
                            &format!(
                                "profile: state_cache={} total={}",
                                crate::style::millis(t_probe_done.elapsed()),
                                crate::style::millis(started.elapsed())
                            )
                        )
                    );
                }
                let errors: Vec<Diagnostic> = state
                    .errors
                    .iter()
                    .filter_map(|d| cached_to_diag(d, &map))
                    .collect();
                let warnings: Vec<Diagnostic> = state
                    .warnings
                    .iter()
                    .filter_map(|d| cached_to_diag(d, &map))
                    .collect();
                return finish_check(opts, file, &map, &errors, &warnings, started);
            }
        }
    }

    let t_load_start = Instant::now();
    let loaded = match driver::load(Path::new(file)) {
        Ok(l) => l,
        Err((map, errs)) => {
            if let Some(p) = fast_check_path(file) {
                let _ = std::fs::remove_file(p);
            }
            report(opts.json, &map, &errs);
            return Ok(1);
        }
    };
    let t_load = t_load_start.elapsed();
    save_graph_snapshot(opts, file, &loaded.graph);

    let previous = load_check_state(file).filter(|s| {
        s.compiler == compiler && s.config == config && same_graph_shape(&s.graph, &loaded.graph)
    });
    let new_interfaces = interface_hashes(&loaded.program, &loaded.map);
    let new_names = file_names(&loaded.program, &loaded.map);
    let new_generic_files = generic_use_files(&loaded.program, &loaded.map);
    let changed: BTreeSet<String> = loaded
        .graph
        .files
        .iter()
        .filter(|f| {
            previous
                .as_ref()
                .and_then(|s| s.graph.files.iter().find(|o| o.name == f.name))
                .map(|o| o.hash != f.hash)
                .unwrap_or(true)
        })
        .map(|f| f.name.clone())
        .collect();

    let mut state = CheckState {
        compiler,
        config,
        graph: loaded.graph.clone(),
        errors: Vec::new(),
        warnings: Vec::new(),
        interfaces: new_interfaces.clone(),
        names: new_names.clone(),
        throws: HashMap::new(),
        generic_files: new_generic_files.clone(),
    };

    let old = previous.as_ref().filter(|s| {
        // An interface change (or a changed constant/evaluation input) falls
        // back to checking everything. A change in a generic-using file also
        // falls back, because instantiating a generic can place diagnostics in
        // the generic declaration's own file.
        changed.iter().all(|f| {
            s.interfaces.get(f).map(|h| h.as_str()) == new_interfaces.get(f).map(|h| h.as_str())
                && !s.generic_files.contains(f)
                && !new_generic_files.contains(f)
        })
    });

    let t_sema_start = Instant::now();
    let outcome = if let Some(old) = old {
        let mut affected: BTreeSet<String> = changed.clone();
        let mut relevant: BTreeSet<String> = BTreeSet::new();
        for f in &changed {
            if let Some(ns) = old.names.get(f) {
                relevant.extend(ns.iter().cloned());
            }
            if let Some(ns) = new_names.get(f) {
                relevant.extend(ns.iter().cloned());
            }
        }
        for f in &loaded.map.files {
            if changed.contains(&f.name) || f.name.is_empty() {
                continue;
            }
            if relevant.iter().any(|n| !n.is_empty() && f.text.contains(n)) {
                affected.insert(f.name.clone());
            }
        }
        let top_level = loaded
            .map
            .files
            .first()
            .map(|f| changed.contains(&f.name))
            .unwrap_or(true);
        let map = &loaded.map;
        let affected_ref = &affected;
        let should_check = |span: Span| {
            map.file_at(span.start)
                .map(|(f, _)| affected_ref.contains(&f.name))
                .unwrap_or(false)
        };
        let mut outcome = kode_sema::check_selective(
            &loaded.program,
            &loaded.modules,
            &should_check,
            top_level,
            &old.throws,
            false,
        );
        // A changed throw status can change callers' throw information. The
        // conservative fallback keeps the cached throws map exact.
        if !outcome.full && outcome.throws != old.throws {
            outcome = kode_sema::check_outcome(&loaded.program, &loaded.modules);
            outcome.full = true;
        }
        if outcome.full {
            full_state_from_outcome(&mut state, &outcome, &loaded.map);
        } else {
            merge_selective_state(old, &mut state, &outcome, &loaded.map, &affected);
        }
        outcome
    } else {
        let mut outcome = kode_sema::check_outcome(&loaded.program, &loaded.modules);
        outcome.full = true;
        full_state_from_outcome(&mut state, &outcome, &loaded.map);
        outcome
    };

    // `full_state_from_outcome` also copies throws; selective merges may have
    // updated throws only. Keep the final map from the outcome either way.
    state.throws = outcome.throws;
    let t_sema = t_sema_start.elapsed();

    let t_save_start = Instant::now();
    save_check_state(opts, file, &state);
    let t_save = t_save_start.elapsed();

    if opts.self_profile {
        let on = crate::style::on_stderr();
        eprintln!(
            "{}",
            crate::style::dim(
                on,
                &format!(
                    "profile: cache_probe={} load={} sema={} save={} total={}",
                    crate::style::millis(t_probe_done.duration_since(started)),
                    crate::style::millis(t_load),
                    crate::style::millis(t_sema),
                    crate::style::millis(t_save),
                    crate::style::millis(started.elapsed()),
                )
            )
        );
    }

    let errors: Vec<Diagnostic> = state
        .errors
        .iter()
        .filter_map(|d| cached_to_diag(d, &loaded.map))
        .collect();
    let warnings: Vec<Diagnostic> = state
        .warnings
        .iter()
        .filter_map(|d| cached_to_diag(d, &loaded.map))
        .collect();
    finish_check(opts, file, &loaded.map, &errors, &warnings, started)
}

fn full_state_from_outcome(
    state: &mut CheckState,
    outcome: &kode_sema::CheckOutcome,
    map: &SourceMap,
) {
    state.errors = outcome
        .errors
        .iter()
        .filter_map(|d| diag_to_cached(d, map))
        .collect();
    state.warnings = outcome
        .warnings
        .iter()
        .filter_map(|d| diag_to_cached(d, map))
        .collect();
    state.throws = outcome.throws.clone();
}

fn merge_selective_state(
    old: &CheckState,
    state: &mut CheckState,
    outcome: &kode_sema::CheckOutcome,
    map: &SourceMap,
    affected: &BTreeSet<String>,
) {
    let new_errors: Vec<CachedDiag> = outcome
        .errors
        .iter()
        .filter_map(|d| diag_to_cached(d, map))
        .collect();
    let new_warnings: Vec<CachedDiag> = outcome
        .warnings
        .iter()
        .filter_map(|d| diag_to_cached(d, map))
        .collect();
    state.errors = merge_diags(&old.errors, &new_errors, affected);
    state.warnings = merge_diags(&old.warnings, &new_warnings, affected);
    state.throws = outcome.throws.clone();
}

fn merge_diags(
    old: &[CachedDiag],
    new: &[CachedDiag],
    affected: &BTreeSet<String>,
) -> Vec<CachedDiag> {
    let mut out: Vec<CachedDiag> = old
        .iter()
        .filter(|d| !affected.contains(&d.file))
        .cloned()
        .collect();
    let mut seen: BTreeSet<String> = out
        .iter()
        .map(|d| {
            format!(
                "{}|{}|{}|{}|{}|{}|{}",
                d.file, d.severity, d.code, d.start, d.end, d.message, d.help
            )
        })
        .collect();
    for d in new {
        let key = format!(
            "{}|{}|{}|{}|{}|{}|{}",
            d.file, d.severity, d.code, d.start, d.end, d.message, d.help
        );
        if seen.insert(key) {
            out.push(d.clone());
        }
    }
    out
}

fn same_graph_shape(old: &ModuleGraph, new: &ModuleGraph) -> bool {
    if old.files.len() != new.files.len() {
        return false;
    }
    for (a, b) in old.files.iter().zip(&new.files) {
        if a.name != b.name || a.path != b.path || a.embedded != b.embedded {
            return false;
        }
    }
    if sorted_edges(old) != sorted_edges(new) {
        return false;
    }
    let ow = sorted_watch(old);
    let nw = sorted_watch(new);
    if ow.len() != nw.len()
        || ow
            .iter()
            .zip(&nw)
            .any(|(a, b)| a.path != b.path || a.existed != b.existed)
    {
        return false;
    }
    let om = sorted_manifests(old);
    let nm = sorted_manifests(new);
    om.len() == nm.len()
        && om
            .iter()
            .zip(&nm)
            .all(|(a, b)| a.path == b.path && a.hash == b.hash)
}
