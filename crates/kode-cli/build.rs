//! Builds the Kode runtime library (with all of its dependencies) and embeds it in
//! the compiler binary, so the compiler and the runtime can never get out of sync and
//! `kode` works from any folder.
//!
//! `kode-rt` is a build dependency of this crate, so by the time this build script
//! runs `kode-rt` and all of its transitive dependencies (including `rustls` and
//! `webpki-roots`) have already been compiled by cargo. We locate the resulting
//! `libkode_rt.a` and copy it into `OUT_DIR` so it can be embedded with
//! `include_bytes!`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    // `CARGO_WORKSPACE_WORKDIR` is the workspace root for crates that are members of a
    // workspace. Fall back to walking up from `CARGO_MANIFEST_DIR` only when that is not
    // set (for example when kode-cli is built outside the workspace).
    let workspace = env::var("CARGO_WORKSPACE_WORKDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
            manifest
                .parent()
                .expect("manifest dir has no parent")
                .parent()
                .expect("manifest dir has no grandparent")
                .to_path_buf()
        });

    let lib_name = "libkode_rt.a";
    let target_triple = env::var("TARGET").unwrap_or_else(|_| {
        if cfg!(target_os = "macos") && cfg!(target_arch = "aarch64") {
            "aarch64-apple-darwin".to_string()
        } else if cfg!(target_os = "macos") && cfg!(target_arch = "x86_64") {
            "x86_64-apple-darwin".to_string()
        } else {
            "host".to_string()
        }
    });

    // `CARGO_TARGET_DIR` overrides the workspace `target` folder, and the build
    // profile decides where the archive actually lands.
    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());

    // Deterministic selection. The runtime archive is the one cargo produced for
    // this exact triple and profile, and cargo itself names the path in its JSON
    // output. Nothing here scans a directory or compares timestamps, so a stale
    // `target/<profile>/libkode_rt.a` uplifted by an earlier build (which is what
    // grew the compiler from 14 MB to 34 MB), a debug archive, a foreign-target
    // archive or an rlib-era fat build cannot be reached at all.
    let lib_path = match env::var_os("KODE_RT_ARCHIVE") {
        // An explicit path, for tests and for a release script that already built
        // the runtime. It is verified like any other archive.
        Some(explicit) => PathBuf::from(explicit),
        None => runtime_or_panic(&workspace, &target_triple, &profile, Half::Whole),
    };

    // An archive built for another ABI or another list layout cannot serve this
    // compiler: generated code writes the list offsets it was built with, and the
    // runtime indexes lists with its own. Refusing it here names the reason;
    // embedding it would corrupt lists at run time instead.
    if let Err(why) = verify_runtime(&lib_path) {
        panic!("{why}");
    }

    fs::create_dir_all(&out_dir).expect("could not create OUT_DIR");
    fs::copy(lib_path, out_dir.join(lib_name)).expect("could not copy libkode_rt.a into OUT_DIR");

    println!(
        "cargo:rerun-if-changed={}",
        workspace.join("kode-rt").join("src").display()
    );
    // Split the archive so a program that never touches the network does not link
    // TLS, HTTP or PostgreSQL. `ar` and `nm` come with the C toolchain the compiler
    // already needs; when they are missing, core gets the whole archive and net a
    // copy, which links exactly as before (bigger, never broken).
    let core_lib = out_dir.join("libkode_rt_core.a");
    let net_lib = out_dir.join("libkode_rt_net.a");

    if target_triple.ends_with("windows-gnu") && env::var_os("KODE_RT_ARCHIVE").is_none() {
        // Splitting objects cannot separate the halves here: a PE linker reports
        // undefined symbols before it drops unused sections, so the one object
        // that holds the runtime always asks for TLS. Core is a build of its own,
        // without the `net` feature, and the whole runtime is the fallback
        // (ADR 0068).
        let core = runtime_or_panic(&workspace, &target_triple, &profile, Half::Core);
        fs::copy(core, &core_lib).expect("could not copy the core runtime");
        fs::copy(out_dir.join(lib_name), &net_lib).expect("could not copy the runtime");
        for lib in [&core_lib, &net_lib] {
            if profile == "release" {
                strip_debug(lib);
            }
            if let Err(why) = verify_runtime(lib) {
                panic!("{why}");
            }
        }
    } else if let Err(why) = split_archive(&out_dir.join(lib_name), &core_lib, &net_lib) {
        println!("cargo:warning=could not split the kode runtime ({why}); embedding it whole");
        // One copy, and an empty net archive. Copying the whole archive into both
        // halves embedded the same bytes twice: the linker merged the duplicates,
        // so the binary grew by one copy while `kode doctor` — which sums the two
        // blobs — reported twice the real size.
        fs::copy(out_dir.join(lib_name), &core_lib).expect("could not copy the runtime");
        fs::write(&net_lib, b"!<arch>\n").expect("could not write an empty net archive");
    }

    println!(
        "cargo:rerun-if-changed={}",
        workspace.join("kode-rt").join("Cargo.toml").display()
    );

    let repo_root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap())
        .parent()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| workspace.clone());
    let nano_src = repo_root.join("rt").join("nano").join("rt_nano.c");
    println!("cargo:rerun-if-changed={}", nano_src.display());

    let nano_lib = out_dir.join("libkode_rt_nano.a");
    if let Err(why) = build_nano_runtime(&nano_src, &out_dir, &nano_lib, &target_triple) {
        println!("cargo:warning=could not build C11 nano runtime ({why}); using core fallback");
        fs::copy(&core_lib, &nano_lib).expect("could not copy core fallback for nano runtime");
    }
}

fn build_nano_runtime(
    src: &Path,
    out_dir: &Path,
    nano_lib: &Path,
    target_triple: &str,
) -> Result<(), String> {
    if !src.is_file() {
        return Err(format!("missing {}", src.display()));
    }
    let cc = env::var("CC").unwrap_or_else(|_| {
        if target_triple.ends_with("windows-gnu") && !cfg!(target_os = "windows") {
            "x86_64-w64-mingw32-gcc".to_string()
        } else if cfg!(target_os = "windows") {
            "gcc".to_string()
        } else {
            "clang".to_string()
        }
    });
    let obj = out_dir.join("rt_nano.o");
    let status = std::process::Command::new(&cc)
        .args([
            "-std=c11",
            "-O3",
            "-ffunction-sections",
            "-fdata-sections",
            "-fno-asynchronous-unwind-tables",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-c",
        ])
        .arg(src)
        .arg("-o")
        .arg(&obj)
        .status()
        .map_err(|e| format!("cannot run {cc}: {e}"))?;
    if !status.success() {
        return Err(format!("{cc} failed compiling {}", src.display()));
    }
    let _ = fs::remove_file(nano_lib);
    let ar = env::var("AR").unwrap_or_else(|_| "ar".to_string());
    let ar_status = std::process::Command::new(&ar)
        .args(["rcs"])
        .arg(nano_lib)
        .arg(&obj)
        .status()
        .map_err(|e| format!("cannot run {ar}: {e}"))?;
    if !ar_status.success() {
        return Err(format!("{ar} failed creating {}", nano_lib.display()));
    }
    verify_runtime(nano_lib)?;
    Ok(())
}

/// Which runtime to build.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Half {
    /// Everything.
    Whole,
    /// Without the `net` feature: no HTTP, TLS or PostgreSQL.
    Core,
}

/// Build one runtime archive, or stop the build with the reason.
///
/// Rust puts all the code of an object in one section on `windows-gnu`, which
/// leaves the linker nothing to drop: hello world was 2.07 MB. The flag that
/// changes it is unstable, so it is asked for on that target alone, and a
/// compiler that refuses it still gives a working, larger runtime.
fn runtime_or_panic(workspace: &Path, triple: &str, profile: &str, half: Half) -> PathBuf {
    let mut built = Err(String::new());
    if triple.ends_with("windows-gnu") {
        built = build_runtime(workspace, triple, profile, half, true);
        if let Err(why) = &built {
            let first = why.lines().find(|l| l.contains("error")).unwrap_or(why);
            println!("cargo:warning=no function sections in the kode runtime ({first}); programs will be larger");
        }
    }
    built
        .or_else(|_| build_runtime(workspace, triple, profile, half, false))
        .unwrap_or_else(|why| {
            panic!(
                "could not build the Kode runtime for {triple} ({profile}): {why}\n\
                 run `cargo build -p kode-rt{}` and try again",
                if profile == "release" {
                    " --release"
                } else {
                    ""
                }
            )
        })
}

/// Take the DWARF of Rust's own libraries out of an archive: more than half of
/// it, embedded twice. Only LLVM's tool will do. GNU `strip` loses the COMDAT
/// groups, and with them the linker's ability to drop unused functions. An
/// archive that cannot be stripped is only larger.
fn strip_debug(lib: &Path) {
    let slim = lib.with_extension("slim");
    let done = run(std::process::Command::new("llvm-objcopy")
        .arg("--strip-debug")
        .arg(lib)
        .arg(&slim))
    .and_then(|()| fs::rename(&slim, lib).map_err(|e| e.to_string()));
    if let Err(why) = done {
        let _ = fs::remove_file(&slim);
        println!("cargo:warning=kept debug info in {} ({why})", lib.display());
    }
}

/// Symbols only a networked program can reach.
const NET_SYMBOLS: [&str; 12] = [
    "aws_lc_",
    "rustls",
    "webpki",
    "ring_core",
    "scram",
    "sha256",
    "base64",
    "kode_http",
    "kode_tls",
    "kode_pg",
    "kode_router",
    "kode_https",
];

/// Symbols the program's entry point always needs, so their objects stay in core
/// even when they also define network entry points (the crate-root object does).
const CORE_SYMBOLS: [&str; 4] = [
    "kode_rt_init",
    "kode_rt_finish",
    "kode_retain",
    "kode_release",
];

fn run(cmd: &mut std::process::Command) -> Result<(), String> {
    let out = cmd.output().map_err(|e| format!("cannot run it: {e}"))?;

    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Global symbols of one object file: the ones it defines and the ones it needs.
/// Works for Mach-O (`nm -g` prints `addr T _name`, undefined entries are a
/// two-column `U _name` line) and ELF (`addr T name`).
fn symbols(nm: &str, object: &Path) -> Result<(Vec<String>, Vec<String>), String> {
    let out = std::process::Command::new(nm)
        .arg("-g")
        .arg(object)
        .output()
        .map_err(|e| format!("cannot run `{nm}`: {e}"))?;

    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }

    let mut defined = Vec::new();
    let mut undefined = Vec::new();

    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();

        match fields.as_slice() {
            // ELF undefined: `                 U name`
            [kind, name] if *kind == "U" => undefined.push(name.to_string()),
            // Defined: `addr T name`, or an undefined symbol with an address slot.
            [_addr, kind, name] if *kind == "U" => undefined.push(name.to_string()),
            [_addr, _kind, name] => defined.push(name.to_string()),
            _ => {}
        }
    }

    Ok((defined, undefined))
}

/// Build `kode-rt` for one target and profile, and return the archive cargo says it
/// produced.
///
/// A separate target directory is required: cargo holds a lock on the outer one, so
/// reusing it would deadlock. The artifact path comes from cargo's own JSON rather
/// than from a directory listing, which is what makes the choice reproducible.
fn build_runtime(
    workspace: &Path,
    triple: &str,
    profile: &str,
    half: Half,
    sections: bool,
) -> Result<PathBuf, String> {
    let cargo = env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    // A caller-set `CARGO_TARGET_DIR` moves this too, or the archive would land
    // outside the tree that links against it.
    let base = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace.join("target"));
    let dir = base.join("runtime-embed").join(match half {
        Half::Whole => format!("{triple}-{profile}"),
        Half::Core => format!("{triple}-{profile}-core"),
    });

    // Exactly what `cargo build -p kode-rt --release` runs: the workspace profile,
    // the host target, no overrides. The release profile's LTO must stay on — an
    // un-LTO'd staticlib is 25.9 MB instead of 13.1 MB, and forcing LTO *off* was
    // only ever needed for a build-dependency build. Overriding the profile here
    // (in either direction) changes which monomorphisations survive, and a runtime
    // that lacks one links for nobody: `cargo test -p kode-llvm --test collections`
    // is the check that catches it.
    let mut cmd = std::process::Command::new(&cargo);
    // `rustc` is `build` plus flags for the last crate alone, which is the one
    // that generates the code of all of them under LTO.
    cmd.arg(if sections { "rustc" } else { "build" })
        .arg("-p")
        .arg("kode-rt")
        .arg("--target-dir")
        .arg(&dir)
        .arg("--message-format=json-render-diagnostics");

    if profile == "release" {
        cmd.arg("--release");
    }
    if half == Half::Core {
        cmd.arg("--no-default-features");
    }
    if sections {
        cmd.args(["--", "-Zfunction-sections=yes"]);
        cmd.env("RUSTC_BOOTSTRAP", "1");
    }

    let out = cmd.output().map_err(|e| format!("cannot run cargo: {e}"))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = stderr.lines().rev().take(12).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(format!(
            "cargo build -p kode-rt failed:\n{}",
            tail.join("\n")
        ));
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut found: Vec<PathBuf> = Vec::new();

    for line in stdout.lines() {
        // cargo prints one compact JSON object per line. Whitespace between
        // tokens is not significant, so compare against a compacted copy.
        let compact = compact_json(line);

        if !compact.contains("\"reason\":\"compiler-artifact\"")
            || !compact.contains("\"name\":\"kode_rt\"")
        {
            continue;
        }

        let Some(at) = compact.find("\"filenames\":[") else {
            continue;
        };
        for name in json_strings(&compact[at + "\"filenames\":[".len()..]) {
            if name.ends_with(".a") || name.ends_with(".lib") {
                found.push(PathBuf::from(name));
            }
        }
    }

    found.sort();
    found.dedup();

    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(format!(
            "cargo built kode-rt for {triple} ({profile}) but named no `.a` artifact"
        )),
        n => Err(format!(
            "cargo named {n} archives for {triple} ({profile}), so the runtime is \
             ambiguous: {found:?}"
        )),
    }
}

/// `line` without the whitespace between JSON tokens. Whitespace inside a string
/// is part of the value: a checkout under `C:\Users\First Last` has it in every path.
fn compact_json(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let (mut in_string, mut escaped) = (false, false);
    for c in line.chars() {
        if in_string || !c.is_whitespace() {
            out.push(c);
        }
        match c {
            _ if escaped => escaped = false,
            '\\' if in_string => escaped = true,
            '"' => in_string = !in_string,
            _ => {}
        }
    }
    out
}

/// The strings of a JSON array of strings, given the text after its `[`. Reads
/// the escapes a path can hold; a `,` or `]` inside a string does not end it.
fn json_strings(array: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut chars = array.chars();
    while let Some(c) = chars.next() {
        match c {
            ']' => break,
            '"' => {
                let mut value = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => value.extend(chars.next()),
                        _ => value.push(c),
                    }
                }
                found.push(value);
            }
            _ => {}
        }
    }
    found
}

/// Refuse an archive that cannot be the runtime this compiler emits against.
///
/// Every runtime object carries the record `kode-target` defines — ABI version,
/// list layout revision and offsets — so an archive that lacks it was built for
/// another compiler, another ABI or another target.
fn verify_runtime(archive: &Path) -> Result<(), String> {
    let bytes = fs::read(archive).map_err(|e| format!("cannot read {}: {e}", archive.display()))?;
    kode_target::check_layout(&bytes).map_err(|e| format!("{}: {e}", archive.display()))?;
    // Also verify the ABI marker symbol is present in the archive symbol table / bytes.
    let abi_sym = format!("kode_rt_abi_{}", kode_target::RUNTIME_ABI);
    if !bytes
        .windows(abi_sym.len())
        .any(|w| w == abi_sym.as_bytes())
    {
        return Err(format!(
            "{}: missing ABI marker symbol `{abi_sym}`",
            archive.display()
        ));
    }
    Ok(())
}

fn split_archive(lib: &Path, core_lib: &Path, net_lib: &Path) -> Result<(), String> {
    // The split is attempted with each available tool pair in turn; the first
    // that succeeds wins. Trying more than one pair matters on Windows, where
    // the LLVM tools (`llvm-ar`/`llvm-nm`) are preferred but may be absent, and
    // MinGW's tools are the fallback. On every platform an explicit
    // `KODE_AR`/`KODE_NM` (when both are set) is the only pair tried.
    let pairs = candidate_tool_pairs();
    let mut last_err = String::from("no archiver/nm tool available");
    for (ar, nm) in &pairs {
        let work = lib.with_extension("split");
        let _ = fs::remove_dir_all(&work);
        if fs::create_dir_all(&work).is_err() {
            continue;
        }
        let outcome = try_split_with(lib, core_lib, net_lib, &work, ar, nm);
        let _ = fs::remove_dir_all(&work);
        match outcome {
            Ok(()) => return Ok(()),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

/// Tool pairs to try, in priority order.
fn candidate_tool_pairs() -> Vec<(String, String)> {
    if let (Ok(a), Ok(n)) = (std::env::var("KODE_AR"), std::env::var("KODE_NM")) {
        if !a.is_empty() && !n.is_empty() {
            return vec![(a, n)];
        }
    }
    if cfg!(target_os = "windows") {
        vec![
            ("llvm-ar".to_string(), "llvm-nm".to_string()),
            ("ar".to_string(), "nm".to_string()),
        ]
    } else {
        vec![("ar".to_string(), "nm".to_string())]
    }
}

/// One attempt at splitting `lib` with the given `ar`/`nm`.
fn try_split_with(
    lib: &Path,
    core_lib: &Path,
    net_lib: &Path,
    work: &Path,
    ar: &str,
    nm: &str,
) -> Result<(), String> {
    run(std::process::Command::new(ar)
        .arg("x")
        .arg(lib)
        .current_dir(work))
    .map_err(|e| format!("`{ar} x` failed: {e}"))?;

    let mut objects: Vec<PathBuf> = fs::read_dir(work)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "o"))
        .collect();
    objects.sort();
    if objects.is_empty() {
        return Err("the archive has no objects".to_string());
    }

    let mut core = Vec::new();
    let mut net = Vec::new();
    for obj in &objects {
        // An object whose symbols cannot be read stays in core: it is needed
        // somewhere, and missing it would break the link.
        let Ok((defined, _)) = symbols(nm, obj) else {
            core.push(obj.clone());
            continue;
        };
        let networked = defined
            .iter()
            .any(|s| NET_SYMBOLS.iter().any(|m| s.contains(m)));
        let essential = defined
            .iter()
            .any(|s| CORE_SYMBOLS.iter().any(|m| s.contains(m)));
        if networked && !essential {
            net.push(obj.clone());
        } else {
            core.push(obj.clone());
        }
    }
    if core.is_empty() || net.is_empty() {
        return Err("nothing to split".to_string());
    }

    let must_define = [
        "kode_rt_init",
        "kode_rt_finish",
        "kode_print_str",
        "kode_print_nl",
        "kode_retain",
        "kode_release",
    ];
    for needle in must_define {
        let found = core.iter().any(|obj| {
            symbols(nm, obj)
                .map(|(defined, _)| defined.iter().any(|d| d.contains(needle)))
                .unwrap_or(false)
        });
        if !found {
            return Err(format!("core would not define {needle}"));
        }
    }

    for (dest, members) in [(core_lib, &core), (net_lib, &net)] {
        let _ = fs::remove_file(dest);
        let names: Vec<String> = members
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .collect();
        run(std::process::Command::new(ar)
            .arg("rcs")
            .arg(dest)
            .args(&names)
            .current_dir(work))
        .map_err(|e| format!("`{ar} rcs` failed: {e}"))?;
    }
    Ok(())
}
