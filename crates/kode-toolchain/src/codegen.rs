//! The program that turns textual LLVM IR into a native object file.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::{bundled, root, OptLevel};

/// Where a resolved tool came from. Reported by `kode doctor` so a user can tell
/// a managed installation from a source checkout without reading code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// `KODE_CODEGEN` or `KODE_CLANG` said so.
    Override,
    /// Found inside the managed installation at this root.
    Bundled(PathBuf),
    /// A tool on PATH.
    System,
}

impl Origin {
    pub fn label(&self) -> &'static str {
        match self {
            Origin::Override => "KODE_CODEGEN/KODE_CLANG",
            Origin::Bundled(_) => "bundled",
            Origin::System => "system",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodegenKind {
    /// `kode-codegen`: our own driver on the LLVM C API.
    Kode,
    /// `clang` and anything that speaks its command line.
    Clang,
}

#[derive(Clone, Debug)]
pub struct Codegen {
    pub kind: CodegenKind,
    pub program: PathBuf,
    pub origin: Origin,
}

impl Codegen {
    /// Decide once, in this order: an explicit override, the managed
    /// installation the running binary belongs to, then PATH.
    pub fn resolve() -> Codegen {
        if let Some(path) = first_env(&["KODE_CODEGEN"]) {
            return Codegen {
                kind: CodegenKind::Kode,
                program: path,
                origin: Origin::Override,
            };
        }
        if let Some(path) = first_env(&["KODE_CLANG", "CLANG"]) {
            return Codegen {
                kind: kind_of(&path),
                program: path,
                origin: Origin::Override,
            };
        }
        if let Some(root) = root() {
            if let Some(path) = bundled(
                &root,
                &format!("bin/{}", bundled_executable_name("kode-codegen")),
            ) {
                return Codegen {
                    kind: CodegenKind::Kode,
                    program: path,
                    origin: Origin::Bundled(root),
                };
            }
            if let Some(path) = bundled(&root, &format!("bin/{}", bundled_executable_name("clang")))
            {
                return Codegen {
                    kind: CodegenKind::Clang,
                    program: path,
                    origin: Origin::Bundled(root),
                };
            }
        }
        Codegen {
            kind: CodegenKind::Clang,
            program: PathBuf::from("clang"),
            origin: Origin::System,
        }
    }

    /// The command line that turns `input` into `output`.
    ///
    /// One function, two vocabularies: `kode-codegen` takes our flags, clang takes
    /// its own. Keeping both here is what stops the two call sites drifting.
    pub fn args(
        &self,
        level: OptLevel,
        input: &Path,
        output: &Path,
        target: &kode_target::TargetSpec,
    ) -> Vec<OsString> {
        let mut args: Vec<OsString> = Vec::new();
        match self.kind {
            CodegenKind::Kode => {
                args.push("-o".into());
                args.push(output.into());
                args.push(level.flag().into());
                args.push(input.into());
            }
            CodegenKind::Clang => {
                args.push(level.flag().into());
                args.push("-c".into());
                // `-fPIC` is meaningless for Windows objects, and MSVC-target
                // clang rejects it as an error rather than ignoring it.
                if !matches!(
                    target.exe_format,
                    kode_target::ExeFormat::Coff | kode_target::ExeFormat::Wasm
                ) {
                    args.push("-fPIC".into());
                }
                // A named target decides the code the object holds. The emitted IR
                // already carries its own triple and data layout, so the
                // suppressor flag is gone: a real mismatch should be visible.
                if !target.triple.is_empty() {
                    args.push("-target".into());
                    args.push(target.triple.into());
                }
                args.push(input.into());
                args.push("-o".into());
                args.push(output.into());
            }
        }
        args
    }

    /// What to install when this tool cannot be started.
    pub fn install_hint(&self) -> String {
        match (&self.origin, self.kind) {
            (Origin::Bundled(root), _) => format!(
                "the installation at {} is incomplete: it has no usable bin/kode-codegen; \
                 reinstall Kode or set KODE_CODEGEN to a code generator",
                root.display()
            ),
            (_, CodegenKind::Kode) => {
                "set KODE_CODEGEN to the kode-codegen binary from a Kode SDK".to_string()
            }
            _ => "install LLVM (clang 15 or newer) or set KODE_CLANG to the compiler's path"
                .to_string(),
        }
    }

    /// One line for `kode doctor`: what it is, where it is, what it reports.
    pub fn describe(&self) -> String {
        let version = crate::version_line(&self.program).unwrap_or_else(|e| e);
        format!(
            "{} ({}): {version}",
            self.program.display(),
            self.origin.label()
        )
    }
}

/// A clang-compatible driver is assumed unless the file name says otherwise, so
/// `KODE_CLANG=/tmp/kode-codegen` still works and does not get clang's flags.
fn kind_of(path: &Path) -> CodegenKind {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.contains("kode-codegen") {
        CodegenKind::Kode
    } else {
        CodegenKind::Clang
    }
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

fn bundled_executable_name(name: &str) -> &'static str {
    if cfg!(target_os = "windows") {
        match name {
            "kode-codegen" => "kode-codegen.exe",
            "clang" => "clang.exe",
            _ => "",
        }
    } else {
        match name {
            "kode-codegen" => "kode-codegen",
            "clang" => "clang",
            _ => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kode_codegen_override_is_not_given_clang_flags() {
        let tool = Codegen {
            kind: kind_of(Path::new("/opt/kode/bin/kode-codegen")),
            program: PathBuf::from("/opt/kode/bin/kode-codegen"),
            origin: Origin::Override,
        };
        let args = tool.args(
            OptLevel::O2,
            Path::new("a.ll"),
            Path::new("a.o"),
            kode_target::TargetSpec::host(),
        );
        let text: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(text, ["-o", "a.o", "-O2", "a.ll"]);
    }

    #[test]
    fn a_clang_override_still_gets_clang_flags() {
        let tool = Codegen {
            kind: kind_of(Path::new("/usr/bin/clang")),
            program: PathBuf::from("/usr/bin/clang"),
            origin: Origin::System,
        };
        let args = tool.args(
            OptLevel::O3,
            Path::new("a.ll"),
            Path::new("a.o"),
            kode_target::TargetSpec::host(),
        );
        let text: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(text.contains(&"-c".to_string()), "{text:?}");
        assert!(text.contains(&"-O3".to_string()), "{text:?}");
        assert_eq!(text.last().unwrap(), "a.o");
    }

    #[test]
    fn bundled_windows_tools_use_exe_names() {
        assert_eq!(
            bundled_executable_name("kode-codegen"),
            if cfg!(target_os = "windows") {
                "kode-codegen.exe"
            } else {
                "kode-codegen"
            }
        );
    }
}
