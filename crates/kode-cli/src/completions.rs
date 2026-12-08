use crate::args::Options;

pub fn run(opts: &Options) -> Result<u8, String> {
    let shell = opts
        .file()
        .ok_or("`kode completions` needs a shell: bash, zsh, fish or powershell")?;
    match shell {
        "bash" => print!("{}", BASH),
        "zsh" => print!("{}", ZSH),
        "fish" => print!("{}", FISH),
        "powershell" | "pwsh" => print!("{}", POWERSHELL),
        other => {
            return Err(format!(
                "unknown shell `{other}`; use bash, zsh, fish or powershell"
            ))
        }
    }
    Ok(0)
}

const BASH: &str = r#"# kode bash completion
_kode() {
    local cur prev
    cur="${COMP_WORDS[COMP_CWORD]}"
    prev="${COMP_WORDS[COMP_CWORD-1]}"
    local cmds="run build check test fmt explain tokens ast mir lsp doctor target doc init new add remove install self-update completions"
    if [ "$COMP_CWORD" -eq 1 ]; then
        COMPREPLY=( $(compgen -W "$cmds" -- "$cur") )
        return 0
    fi
    case "$prev" in
        --target) COMPREPLY=( $(compgen -W "linux-x86_64 linux-aarch64 macos-arm64" -- "$cur") ); return 0 ;;
        completions) COMPREPLY=( $(compgen -W "bash zsh fish powershell" -- "$cur") ); return 0 ;;
    esac
    COMPREPLY=( $(compgen -f -- "$cur") )
}
complete -F _kode kode
"#;

const ZSH: &str = r#"#compdef kode
_kode() {
    local -a cmds
    cmds=(run build check test fmt explain tokens ast mir lsp doctor target doc init new add remove install self-update completions)
    if (( CURRENT == 2 )); then
        _describe 'command' cmds
        return
    fi
    _files
}
compdef _kode kode
"#;

const FISH: &str = r#"# kode fish completion
complete -c kode -f
complete -c kode -n '__fish_use_subcommand' -a 'run build check test fmt explain tokens ast mir lsp doctor target doc init new add remove install self-update completions'
complete -c kode -n '__fish_seen_subcommand_from completions' -a 'bash zsh fish powershell'
"#;

const POWERSHELL: &str = r#"Register-ArgumentCompleter -Native -CommandName kode -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)
    $cmds = @('run','build','check','test','fmt','explain','tokens','ast','mir','lsp','doctor','target','doc','init','new','add','remove','install','self-update','completions')
    $cmds | Where-Object { $_ -like "$wordToComplete*" } | ForEach-Object {
        [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_)
    }
}
"#;
