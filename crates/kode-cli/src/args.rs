//! Command-line parsing for the `kode` binary.
//!
//! `parse_from` takes any iterator of arguments so the rules can be tested
//! without spawning the process; `parse` is the one caller that reads the real
//! command line.

pub const HELP: &str = "\
kode - the Kode compiler

USAGE:
    kode run <file.kode> [-- args]    compile and run a program (args go to the program)
    kode build <file.kode> [-o out]   compile to a native binary
    kode check <file.kode>            check for errors only (fast)
    kode test [file-or-folder]        run the `test` blocks (default: current folder)
    kode fmt <file-or-folder>...      format source files (`--check` only reports)
    kode explain <CODE>               explain an error code, for example E0201
    kode tokens <file.kode>           print the tokens (debugging)
    kode ast <file.kode>              print the syntax tree (debugging)
    kode mir <file.kode>              print the MIR (debugging)
    kode lsp                          language server on stdio (for editors)
    kode doctor                       check the compiler, linker and package setup
    kode cache [status|prune]         inspect or prune the incremental cache
    kode show <name> [path]           show a definition (--callers lists call sites)
    kode lint [path] [--dead]         report unused private definitions
    kode self-update [--apply]         check for a newer release; --apply installs it
    kode completions <shell>          print a shell completion script (bash|zsh|fish|powershell)
    kode target list                  which platforms this installation builds for
    kode target add <dir>             install a target pack (checked, atomic)
    kode target remove <name>         remove an installed target pack
    kode doc <folder> [-o dir]        write an HTML reference for `pub` items
    kode init [name]                  make the current folder a package
    kode new <name>                   make a package in a new folder
    kode add <name> --path <folder>   add a path dependency
    kode add <name> --git <url> --rev <commit>
                                      add a Git dependency pinned to a commit
    kode add <name> --registry <url> --version <version>
                                      add a registry dependency
    kode remove <name>                remove a dependency
    kode install                      resolve dependencies, write kode.lock

OPTIONS:
    --format=json     print diagnostics as JSON (for editors and AI agents)
    --strict          treat warnings as errors
    --release         strip symbols from the built binary
    --debug           skip MIR optimization and emit line-table debug info (clang -O2)
    -g, --debug-info  emit DWARF line tables and a runtime backtrace; default off
    --opt=none        turn off optimisation in the MIR and in clang (for measurements)
    --no-cache        ignore and do not write the incremental caches
                      (`KODE_INCREMENTAL_CACHE=off` does the same, or set a folder)
    --backend=llvm    accepted for compatibility; LLVM is the only backend
    --target <name>   build for another platform (see `kode doctor` for this host's)
                      run|build|check; a target without a runtime archive is refused
    --check           with `fmt`: do not write, exit 1 if a file would change
                      with `install`: do not write kode.lock, exit 1 if it is stale
    --path <folder>   with `add`: the dependency's folder
                      with `target add`: the pack's folder
    --link-lib <name> link a C library for `extern fn` symbols (repeatable)
    --link-search <dir> add a library search folder for `extern fn` (repeatable)
    --git <url>       with `add`: a Git repository URL
    --rev <commit>    with `add`: the full commit hash for a Git dependency
    --registry <url>  with `add`: a registry base URL
    --version <ver>   with `add`: the version for a registry dependency
    --force           with `target add`: replace an installed pack
    --self-profile    print per-stage compiler timing breakdown
    --failed          with `test`: rerun only files that failed in the last run
    --last            with `test`: print the summary from the last test run
    --slowest <N>     with `test`: print the N slowest test files
    --list            with `test`: list discovered test files (or tests reaching a fn)
    --seed <N>        with `test`: run property tests with a specific seed
    --replay <token>  with `test`: replay a failing property test token (`kt1_...`)
    --deterministic-tasks  with `test`: use virtual clock for `sleep`/`time` in tasks
    --max-gb <N>      with `cache prune`: trim cache to at most N GiB (0 clears all)
    --dry-run         with `cache prune`: report what would be removed without deleting
    --callers         with `show`: list call sites and references to the symbol
    --dead            with `lint`: report unreachable private definitions
    -o <file>         output file for `build`
    -h, --help        show this help
    -V, --version     show the version
";

#[derive(Debug, Default)]
pub struct Options {
    pub command: String,
    pub files: Vec<String>,
    pub output: Option<String>,
    pub json: bool,
    pub strict: bool,
    pub release: bool,
    pub debug: bool,
    pub debug_info: bool,
    pub opt_none: bool,
    pub no_cache: bool,
    pub check: bool,
    pub force: bool,
    pub simple: bool,
    pub path: Option<String>,
    pub link_libs: Vec<String>,
    pub link_search: Vec<String>,
    pub git: Option<String>,
    pub rev: Option<String>,
    pub registry: Option<String>,
    pub version: Option<String>,
    pub target: Option<String>,
    pub program_args: Vec<String>,
    pub apply: bool,
    pub self_profile: bool,
    pub failed: bool,
    pub last: bool,
    pub list: bool,
    pub slowest: Option<usize>,
    pub seed: Option<String>,
    pub replay: Option<String>,
    pub deterministic_tasks: bool,
    pub max_gb: Option<u64>,
    pub dry_run: bool,
    pub callers: bool,
    pub dead: bool,
}

impl Options {
    pub fn file(&self) -> Option<&str> {
        self.files.first().map(|s| s.as_str())
    }
}

/// `std::env::args` panics on an argument that is not UTF-8, so a file name with
/// a Latin-1 byte crashed the compiler (exit 101). It is now a usage error.
pub fn parse() -> Result<Options, String> {
    let args = std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|arg| format!("`{}` is not valid UTF-8", arg.to_string_lossy()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    parse_from(args)
}

/// Parse the arguments after the program name.
pub fn parse_from<I>(args: I) -> Result<Options, String>
where
    I: IntoIterator<Item = String>,
{
    let mut args = args.into_iter();
    let mut opts = Options::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => opts.command = "help".into(),
            "-V" => opts.command = "version".into(),
            "--version" => {
                if opts.command == "add" {
                    opts.version = Some(args.next().ok_or("`--version` needs a version")?);
                } else {
                    opts.command = "version".into();
                }
            }
            "--format=json" => opts.json = true,
            "--strict" => opts.strict = true,
            "--release" => opts.release = true,
            "--debug" => opts.debug = true,
            "-g" | "--debug-info" => opts.debug_info = true,
            "--opt=none" => opts.opt_none = true,
            "--no-cache" => opts.no_cache = true,
            "--simple" => opts.simple = true,
            "--" => {
                opts.program_args = args.by_ref().collect();
                break;
            }
            "--check" => opts.check = true,
            "--force" => opts.force = true,
            "--apply" => opts.apply = true,
            "--self-profile" => opts.self_profile = true,
            "--failed" => opts.failed = true,
            "--last" => opts.last = true,
            "--list" => opts.list = true,
            "--dry-run" => opts.dry_run = true,
            "--callers" => opts.callers = true,
            "--dead" => opts.dead = true,
            "--slowest" => {
                let raw = args.next().ok_or("`--slowest` needs a count")?;
                opts.slowest = Some(
                    raw.parse::<usize>()
                        .map_err(|_| format!("invalid `--slowest` count `{raw}`"))?,
                );
            }
            other if other.starts_with("--slowest=") => {
                let raw = &other["--slowest=".len()..];
                opts.slowest = Some(
                    raw.parse::<usize>()
                        .map_err(|_| format!("invalid `--slowest` count `{raw}`"))?,
                );
            }
            "--max-gb" => {
                let raw = args.next().ok_or("`--max-gb` needs a size in GiB")?;
                opts.max_gb = Some(
                    raw.parse::<u64>()
                        .map_err(|_| format!("invalid `--max-gb` value `{raw}`"))?,
                );
            }
            "--seed" => {
                opts.seed = Some(args.next().ok_or("`--seed` needs a number")?);
            }
            other if other.starts_with("--seed=") => {
                opts.seed = Some(other["--seed=".len()..].to_string());
            }
            "--replay" => {
                opts.replay = Some(args.next().ok_or("`--replay` needs a token")?);
            }
            "--deterministic-tasks" => opts.deterministic_tasks = true,
            other if other.starts_with("--replay=") => {
                opts.replay = Some(other["--replay=".len()..].to_string());
            }
            other if other.starts_with("--max-gb=") => {
                let raw = &other["--max-gb=".len()..];
                opts.max_gb = Some(
                    raw.parse::<u64>()
                        .map_err(|_| format!("invalid `--max-gb` value `{raw}`"))?,
                );
            }
            "--stdio" => {}
            "-o" => opts.output = Some(args.next().ok_or("`-o` needs a file name")?),
            "--path" => opts.path = Some(args.next().ok_or("`--path` needs a folder")?),
            "--link-lib" => opts
                .link_libs
                .push(args.next().ok_or("`--link-lib` needs a library name")?),
            "--link-search" => opts
                .link_search
                .push(args.next().ok_or("`--link-search` needs a folder")?),
            "--git" => opts.git = Some(args.next().ok_or("`--git` needs a repository URL")?),
            "--rev" => opts.rev = Some(args.next().ok_or("`--rev` needs a commit hash")?),
            "--registry" => {
                opts.registry = Some(args.next().ok_or("`--registry` needs a base URL")?)
            }
            "--target" => opts.target = Some(args.next().ok_or("`--target` needs a target name")?),
            other if other.starts_with("--target=") => {
                opts.target = Some(other["--target=".len()..].to_string())
            }
            other if other.starts_with("--backend=") => {
                let name = &other["--backend=".len()..];
                match name {
                    "llvm" => {}
                    "cranelift" => {
                        return Err(
                            "the Cranelift backend was removed; LLVM is the only backend".into(),
                        )
                    }
                    _ => {
                        return Err(format!(
                            "unknown backend `{name}`; LLVM is the only backend"
                        ))
                    }
                }
            }
            other if other.starts_with("--opt=") => {
                let level = &other["--opt=".len()..];

                return Err(format!(
                    "unknown optimisation level `{level}`; the only value is `none`"
                ));
            }
            other if other.starts_with('-') => return Err(format!("unknown option `{other}`")),
            other => {
                if opts.command.is_empty() {
                    opts.command = other.to_string();
                } else {
                    opts.files.push(other.to_string());
                }
            }
        }
    }
    Ok(opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, String> {
        parse_from(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn the_first_positional_is_the_command_and_the_rest_are_files() {
        let opts = parse(&["fmt", "a.kode", "b.kode"]).unwrap();
        assert_eq!(opts.command, "fmt");
        assert_eq!(opts.files, ["a.kode", "b.kode"]);
        assert_eq!(opts.file(), Some("a.kode"));
    }

    #[test]
    fn arguments_after_a_double_dash_belong_to_the_program() {
        let opts = parse(&["run", "app.kode", "--", "--release", "x"]).unwrap();
        assert_eq!(opts.command, "run");
        assert_eq!(opts.files, ["app.kode"]);
        assert_eq!(opts.program_args, ["--release", "x"]);
        assert!(!opts.release, "a program argument is not a compiler flag");
    }

    #[test]
    fn the_target_is_accepted_attached_or_separate() {
        assert_eq!(
            parse(&["build", "a.kode", "--target=linux-x64"])
                .unwrap()
                .target
                .as_deref(),
            Some("linux-x64")
        );
        assert_eq!(
            parse(&["build", "a.kode", "--target", "linux-x64"])
                .unwrap()
                .target
                .as_deref(),
            Some("linux-x64")
        );
    }

    #[test]
    fn flags_that_take_a_value_report_a_missing_one() {
        assert!(parse(&["build", "a.kode", "-o"]).is_err());
        assert!(parse(&["build", "a.kode", "--path"]).is_err());
        assert!(parse(&["build", "a.kode", "--git"]).is_err());
        assert!(parse(&["build", "a.kode", "--rev"]).is_err());
        assert!(parse(&["build", "a.kode", "--registry"]).is_err());
        assert!(parse(&["add", "utils", "--version"]).is_err());
        assert!(parse(&["build", "a.kode", "--target"]).is_err());
    }

    #[test]
    fn every_flag_except_opt_none_is_refused_as_an_optimisation_level() {
        assert!(parse(&["build", "a.kode", "--opt=none"]).unwrap().opt_none);
        let error = parse(&["build", "a.kode", "--opt=2"]).unwrap_err();
        assert!(error.contains("`2`"), "{error}");
        assert!(error.contains("`none`"), "{error}");
    }

    #[test]
    fn the_removed_backend_is_named_in_the_error() {
        assert!(parse(&["build", "a.kode", "--backend=llvm"]).is_ok());
        let error = parse(&["build", "a.kode", "--backend=cranelift"]).unwrap_err();
        assert!(error.contains("LLVM is the only backend"), "{error}");
    }

    #[test]
    fn an_unknown_option_is_an_error_not_a_file() {
        let error = parse(&["build", "a.kode", "--fast"]).unwrap_err();
        assert!(error.contains("unknown option `--fast`"), "{error}");
    }
}
