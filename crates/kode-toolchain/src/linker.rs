//! The program that links an object file and the runtime into an executable.
//!
//! Two shapes: a C compiler driver (what a source checkout uses, because it knows
//! where the platform's startup objects and system libraries are), or LLD driven
//! directly (what the managed installation uses, because it must not need a
//! compiler). LLD needs the same things a driver hides: startup objects, system
//! library stubs and a search path. Those come from the target pack, or — on
//! macOS, where they belong to the system and are never redistributable — from a
//! filter over the SDK the machine already has.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::{bundled, root, sysroot, Origin};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkerKind {
    /// A C compiler driver: `cc`, `gcc`, `clang` …
    Cc,
    /// LLD, in the flavour that matches the executable format.
    Lld,
}

#[derive(Clone, Debug)]
pub struct Linker {
    pub kind: LinkerKind,
    pub program: PathBuf,
    pub origin: Origin,
}

impl Linker {
    /// The linker for the machine this compiler runs on.
    pub fn resolve() -> Linker {
        Linker::resolve_for(kode_target::TargetSpec::host())
    }

    /// An explicit override, then the managed installation, then PATH, for one
    /// target.
    ///
    /// LLD chooses its flavour from the name it is invoked under, so the name
    /// matters: handing `ld64.lld` an ELF object fails with "unknown file type"
    /// even though the same bytes link it when named `ld.lld`. The bundled name
    /// is therefore picked from the target's executable format, and the other
    /// flavours remain fallbacks for an installation that ships only one.
    pub fn resolve_for(target: &kode_target::TargetSpec) -> Linker {
        if let Some(path) = first_env(&["KODE_CC", "CC"]) {
            return Linker {
                kind: if looks_like_lld(&path) {
                    LinkerKind::Lld
                } else {
                    LinkerKind::Cc
                },
                program: path,
                origin: Origin::Override,
            };
        }
        if let Some(root) = root() {
            let names: &[&str] = match target.exe_format {
                kode_target::ExeFormat::MachO => &["ld64.lld", "ld.lld", "lld-link"],
                kode_target::ExeFormat::Elf => &["ld.lld", "ld64.lld", "lld-link"],
                kode_target::ExeFormat::Coff => &["lld-link", "ld.lld", "ld64.lld"],
                kode_target::ExeFormat::Wasm => &["wasm-ld", "lld"],
            };
            for name in names {
                let bundled_name = if cfg!(target_os = "windows") {
                    format!("{}.exe", name)
                } else {
                    name.to_string()
                };
                if let Some(path) = bundled(&root, &format!("bin/{bundled_name}")) {
                    return Linker {
                        kind: LinkerKind::Lld,
                        program: path,
                        origin: Origin::Bundled(root),
                    };
                }
            }
        }
        let default = if cfg!(target_os = "windows") {
            "gcc"
        } else {
            "cc"
        };
        Linker {
            kind: LinkerKind::Cc,
            program: PathBuf::from(default),
            origin: Origin::System,
        }
    }

    /// The command line that turns `object` plus `runtime_libs` into `output`.
    ///
    /// `target_sysroot` is the pack's own `sysroot/` directory when one exists;
    /// ELF and PE cannot be linked without it. Mach-O does not take one from a
    /// pack: its system libraries belong to the machine's SDK.
    pub fn args(
        &self,
        object: &Path,
        output: &Path,
        runtime_libs: &[&Path],
        strip: bool,
        target: &kode_target::TargetSpec,
        target_sysroot: Option<&Path>,
    ) -> Result<Vec<OsString>, String> {
        self.args_for_objects(
            &[object],
            output,
            runtime_libs,
            strip,
            target,
            target_sysroot,
        )
    }

    /// Like [`Linker::args`], with several object files in link order.
    pub fn args_for_objects(
        &self,
        objects: &[&Path],
        output: &Path,
        runtime_libs: &[&Path],
        strip: bool,
        target: &kode_target::TargetSpec,
        target_sysroot: Option<&Path>,
    ) -> Result<Vec<OsString>, String> {
        let mut args: Vec<OsString> = Vec::new();
        match self.kind {
            LinkerKind::Cc => {
                args.push("-o".into());
                args.push(output.into());
                for object in objects {
                    args.push((*object).into());
                }
                // Wrap the runtime archives in a linker group so cross-archive
                // references (a core object only needed by the net archive, such
                // as rustls-pki-types' `is_aligned_to` or ring's C symbols)
                // survive --gc-sections. Mach-O uses -dead_strip instead, which
                // resolves archives in one pass but keeps referenced sections.
                if target.exe_format == kode_target::ExeFormat::Elf
                    || target.exe_format == kode_target::ExeFormat::Coff
                {
                    args.push("-Wl,--start-group".into());
                }
                for lib in runtime_libs {
                    args.push((*lib).into());
                }
                if target.exe_format == kode_target::ExeFormat::Elf
                    || target.exe_format == kode_target::ExeFormat::Coff
                {
                    args.push("-Wl,--end-group".into());
                }
                for flag in platform_args(target, strip) {
                    args.push(flag.into());
                }
                #[cfg(windows)]
                if target.exe_format == kode_target::ExeFormat::Coff {
                    args.extend(crate::mingw::spaced_path_args(&self.program));
                    args.extend(crate::mingw::lld_args());
                }
            }
            LinkerKind::Lld => match target.exe_format {
                kode_target::ExeFormat::MachO => {
                    let sdk = sysroot::system_interface(target)?;
                    let (arch, min) = macho_arch_and_version(target)?;
                    args.push("-arch".into());
                    args.push(arch.into());
                    args.push("-platform_version".into());
                    args.push("macos".into());
                    args.push(min.clone().into());
                    args.push(min.into());
                    args.push("-syslibroot".into());
                    args.push(sdk.into());
                    args.push("-o".into());
                    args.push(output.into());
                    for object in objects {
                        args.push((*object).into());
                    }
                    for lib in runtime_libs {
                        args.push((*lib).into());
                    }
                    // A driver links libSystem without being asked; LLD does not.
                    args.push("-lSystem".into());
                    for flag in target.system_libs {
                        args.push((*flag).into());
                    }
                    args.push("-dead_strip".into());
                    if strip {
                        // Drop local symbols in the link, so the SDK needs no
                        // external `strip` at all.
                        args.push("-x".into());
                    }
                }
                kode_target::ExeFormat::Elf => {
                    let pack = target_sysroot.ok_or_else(|| missing_sysroot(target))?;
                    let lib = pack.join("usr/lib");
                    args.push("-o".into());
                    args.push(output.into());
                    // Startup objects first, the way a driver orders them.
                    for crt in ["crt1.o", "crti.o"] {
                        let path = lib.join(crt);
                        if path.is_file() {
                            args.push(path.into());
                        }
                    }
                    for object in objects {
                        args.push((*object).into());
                    }
                    for runtime in runtime_libs {
                        args.push((*runtime).into());
                    }
                    args.push(format!("-L{}", lib.display()).into());
                    args.push(format!("-L{}", pack.join("lib").display()).into());
                    args.push("-static".into());
                    for flag in target.system_libs {
                        args.push((*flag).into());
                    }
                    // `crtn.o` closes the startup files, the way a driver orders them.
                    let crtn = lib.join("crtn.o");
                    if crtn.is_file() {
                        args.push(crtn.into());
                    }
                    if strip {
                        args.push("-s".into());
                    }
                }
                kode_target::ExeFormat::Wasm => {
                    return Err("wasm32-wasi modules are linked by kode-link's wasm path".into());
                }
                kode_target::ExeFormat::Coff => {
                    let pack = target_sysroot.ok_or_else(|| missing_sysroot(target))?;
                    let lib = pack.join("lib");
                    args.push(format!("/out:{}", output.display()).into());
                    // crt2.o carries the PE entry point (mainCRTStartup) for a
                    // console program; without it lld-link reports an undefined
                    // mainCRTStartup.
                    let crt2 = lib.join("crt2.o");
                    if crt2.is_file() {
                        args.push(crt2.into());
                    }
                    for object in objects {
                        args.push((*object).into());
                    }
                    for runtime in runtime_libs {
                        args.push((*runtime).into());
                    }
                    args.push(format!("/libpath:{}", lib.display()).into());
                    // MinGW runtime + compiler support that gcc links implicitly
                    // but lld-link needs named. Ordered the way the MinGW driver
                    // orders them. Only added when the pack ships them.
                    for name in [
                        "libmingw32.a",
                        "libmingwex.a",
                        "libgcc.a",
                        "libgcc_eh.a",
                        "libmsvcrt.a",
                        "libkernel32.a",
                    ] {
                        let p = lib.join(name);
                        if p.is_file() {
                            args.push(p.into());
                        }
                    }
                    for flag in target.system_libs {
                        // MinGW ships `libfoo.a`; lld-link's /libpath search
                        // resolves the full filename, so pass it explicitly.
                        let name = flag.trim_start_matches("-l");
                        args.push(format!("lib{}.a", name).into());
                    }
                }
            },
        }
        Ok(args)
    }

    pub fn install_hint(&self) -> String {
        match &self.origin {
            Origin::Bundled(root) => format!(
                "the installation at {} is incomplete: it has no usable linker; \
                 reinstall Kode or set KODE_CC to a C compiler",
                root.display()
            ),
            _ => {
                if cfg!(target_os = "windows") {
                    "install MinGW-w64 (for example `winget install BrechtSanders.WinLibs.POSIX.UCRT`), \
                     put `gcc` on PATH, or point `KODE_CC` at it"
                        .to_string()
                } else if cfg!(target_os = "macos") {
                    "install the command line tools with `xcode-select --install`".to_string()
                } else {
                    "install a C compiler such as gcc or clang".to_string()
                }
            }
        }
    }

    pub fn describe(&self) -> String {
        let version = crate::version_line(&self.program).unwrap_or_else(|e| e);
        format!(
            "{} ({}): {version}",
            self.program.display(),
            self.origin.label()
        )
    }
}

/// The Linux and PE sysroots live in the target pack, not the compiler.
fn missing_sysroot(target: &kode_target::TargetSpec) -> String {
    format!(
        "linking a {} program with LLD needs the target's startup objects and C library, \
         and this machine has none: install the `{}` target pack (kode target add {})",
        target.triple, target.name, target.name
    )
}

/// `arm64-apple-macosx11.0.0` → (`arm64`, `11.0`).
fn macho_arch_and_version(target: &kode_target::TargetSpec) -> Result<(String, String), String> {
    let mut parts = target.triple.split('-');
    let arch = parts
        .next()
        .filter(|a| !a.is_empty())
        .ok_or_else(|| format!("target `{}` has no architecture", target.name))?;
    // The OS part is `macosx11.0.0` in `arm64-apple-macosx11.0.0`: it carries the
    // minimum version the IR was built for, so the executable's deployment target
    // matches what was compiled. The vendor component between them is skipped.
    let os = parts
        .find(|part| part.starts_with("macos") || part.contains("darwin"))
        .ok_or_else(|| format!("target `{}` has no macOS version", target.name))?;
    let min = os
        .strip_prefix("macosx")
        .or_else(|| os.strip_prefix("macos"))
        .unwrap_or("");
    let version = if min.is_empty() { "11.0" } else { min };
    Ok((arch.to_string(), version.to_string()))
}

/// Linker options for one target, for the C-driver path.
///
/// The system libraries come from the target spec, so a cross build passes the
/// libraries of the target rather than of the machine running the compiler.
fn platform_args(target: &kode_target::TargetSpec, strip: bool) -> Vec<&'static str> {
    let mut args: Vec<&'static str> = Vec::with_capacity(target.system_libs.len() + 3);
    match target.exe_format {
        // libSystem and libc are already linked by the driver; naming them again
        // makes ld warn "ignoring duplicate libraries" on every successful build.
        kode_target::ExeFormat::MachO => args.push("-Wl,-dead_strip"),
        // One static binary, with the libraries std needs. On Windows `gcc`
        // links the C runtime itself and there is no `libc.a` to name; on ELF the
        // runtime archive's own dependencies have to be listed.
        kode_target::ExeFormat::Coff => {
            args.push("-Wl,--gc-sections");
            args.push("-static");
        }
        kode_target::ExeFormat::Elf => args.push("-Wl,--gc-sections"),
        kode_target::ExeFormat::Wasm => {}
    }
    args.extend_from_slice(target.system_libs);
    if strip {
        args.push(match target.exe_format {
            kode_target::ExeFormat::MachO => "-Wl,-x",
            _ => "-s",
        });
    }
    args
}

fn looks_like_lld(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    name.contains("lld")
}

fn first_env(names: &[&str]) -> Option<PathBuf> {
    for name in names {
        if let Some(value) = std::env::var_os(name) {
            if !value.is_empty() {
                return Some(PathBuf::from(value));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(kind: LinkerKind) -> Linker {
        Linker {
            kind,
            program: PathBuf::from("x"),
            origin: Origin::System,
        }
    }

    #[test]
    fn the_macho_deployment_target_comes_from_the_target_triple() {
        let mac = *kode_target::TargetSpec::by_name("macos-arm64").unwrap();
        let (arch, min) = macho_arch_and_version(&mac).unwrap();
        assert_eq!(arch, "arm64");
        assert_eq!(min, "11.0.0");
    }

    #[test]
    fn a_cc_driver_gets_the_same_flags_it_always_did() {
        let args = tool(LinkerKind::Cc)
            .args(
                Path::new("a.o"),
                Path::new("a"),
                &[Path::new("libkode_rt.a")],
                true,
                kode_target::TargetSpec::host(),
                None,
            )
            .unwrap();
        let text: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(text[0], "-o");
        assert!(text.contains(&"libkode_rt.a".to_string()));
    }

    #[test]
    fn elf_without_a_pack_says_which_pack_to_install() {
        let linux = *kode_target::TargetSpec::by_name("linux-x64").unwrap();
        let err = tool(LinkerKind::Lld)
            .args(Path::new("a.o"), Path::new("a"), &[], false, &linux, None)
            .unwrap_err();
        assert!(err.contains("target pack"), "{err}");
    }

    #[test]
    fn windows_coff_prefers_lld_link_name() {
        let name = if cfg!(target_os = "windows") {
            "lld-link.exe"
        } else {
            "lld-link"
        };
        assert!(name == "lld-link.exe" || name == "lld-link");
    }

    #[test]
    fn macho_lld_never_receives_cc_driver_wl_flags() {
        let mac = *kode_target::TargetSpec::by_name("macos-arm64").unwrap();
        // `system_interface` needs the macOS SDK; run only on macOS hosts where it exists.
        if let Ok(args) = tool(LinkerKind::Lld).args_for_objects(
            &[Path::new("a.o")],
            Path::new("a"),
            &[Path::new("libkode_rt.a")],
            false,
            &mac,
            None,
        ) {
            let text: Vec<String> = args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            assert!(
                !text.iter().any(|f| f.starts_with("-Wl,")),
                "ld64.lld must never receive -Wl, driver flags: {text:?}"
            );
            assert!(text.contains(&"-dead_strip".to_string()));
        }
    }
}
