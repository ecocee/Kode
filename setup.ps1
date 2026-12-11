# One-command Windows setup for Kode.
#
#   irm https://raw.githubusercontent.com/ecocee/Kode/main/setup.ps1 | iex
#
# Installs the `kode` compiler, then the two programs a build needs on Windows:
# LLVM's `clang` (the backend that turns Kode's IR into an object) and
# MinGW-w64's `gcc` (the linker driver). It points KODE_CLANG and KODE_CC at
# them, so neither has to be on PATH, and finishes with `kode doctor`.
#
# The installers come from winget. Windows shows its normal permission prompt
# for the machine-wide LLVM package; accept it. Linux and macOS use their own
# package manager instead (see docs/guides/install.md).
#
# Options:
#   -Version <tag>     install a specific Kode release
#   -SkipToolchain     install only Kode; do not install clang or gcc
#   -NoPersist         set KODE_CLANG/KODE_CC for this session only
#
# Works in Windows PowerShell 5.1 and PowerShell 7. Exit status is 0 only when
# `kode doctor` reports a working toolchain.

[CmdletBinding()]
param(
    [string]$Version,
    [switch]$SkipToolchain,
    [switch]$NoPersist
)

$ErrorActionPreference = 'Stop'

# Windows PowerShell 5.1 may still default to TLS 1.0; GitHub needs 1.2.
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch {
    # Older .NET without Tls12; Invoke-RestMethod will report the real error.
}

function Say([string]$Message) { Write-Host $Message }
function Have([string]$Name) { Get-Command $Name -ErrorAction SilentlyContinue }

# winget installs into machine and user locations; this process may have been
# started before the PATH entry existed, so merge both registry values in.
function Sync-Path {
    $machine = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $user = [Environment]::GetEnvironmentVariable('Path', 'User')
    $current = $env:Path
    $env:Path = (@($machine, $user, $current) | Where-Object { $_ }) -join ';'
}

function Install-Winget([string]$Id, [string]$What) {
    if (-not (Have 'winget')) {
        Say "winget is not available; install $What yourself, then run this script again."
        return $false
    }
    Say "Installing $What ($Id) with winget..."
    winget install --id $Id --exact --silent --accept-source-agreements --accept-package-agreements
    if ($LASTEXITCODE -ne 0) {
        # A portable package may reject --silent; retry with the package default.
        winget install --id $Id --exact --accept-source-agreements --accept-package-agreements
    }
    if ($LASTEXITCODE -ne 0) {
        Say "winget could not install $Id (exit $LASTEXITCODE)."
        return $false
    }
    Sync-Path
    return $true
}

function Find-Program([string]$Name, [string[]]$Fallbacks) {
    $cmd = Have $Name
    if ($cmd) { return $cmd.Source }
    foreach ($path in $Fallbacks) {
        if ($path -and (Test-Path -LiteralPath $path)) { return $path }
    }
    return $null
}

function Find-Gcc {
    $cmd = Have 'gcc'
    if ($cmd) { return $cmd.Source }
    $winlibs = Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Packages'
    if (Test-Path -LiteralPath $winlibs) {
        $found = Get-ChildItem -LiteralPath $winlibs -Directory -Filter 'BrechtSanders.WinLibs*' -ErrorAction SilentlyContinue |
            ForEach-Object { Get-ChildItem -LiteralPath $_.FullName -Recurse -Filter 'gcc.exe' -ErrorAction SilentlyContinue } |
            Select-Object -First 1
        if ($found) { return $found.FullName }
    }
    foreach ($path in @('C:\msys64\mingw64\bin\gcc.exe', 'C:\mingw64\bin\gcc.exe')) {
        if (Test-Path -LiteralPath $path) { return $path }
    }
    return $null
}

function Set-ToolVar([string]$Name, [string]$Value) {
    Set-Item -Path "env:$Name" -Value $Value
    if (-not $NoPersist) {
        [Environment]::SetEnvironmentVariable($Name, $Value, 'User')
    }
}

# --- 1. Kode ---------------------------------------------------------------

Sync-Path
$kodePath = $null
$kode = Have 'kode'
if ($kode) { $kodePath = $kode.Source }
if (-not $kodePath) {
    Say 'Installing Kode...'
    $installer = Invoke-RestMethod 'https://raw.githubusercontent.com/ecocee/Kode/main/install.ps1'
    $installArgs = @{}
    if ($Version) { $installArgs['Version'] = $Version }
    & ([scriptblock]::Create($installer)) @installArgs
    Sync-Path
    $kode = Have 'kode'
    if ($kode) { $kodePath = $kode.Source }
}
if (-not $kodePath) {
    $fallback = Join-Path $env:LOCALAPPDATA 'Kode\bin\kode.exe'
    if (Test-Path -LiteralPath $fallback) { $kodePath = $fallback }
}
if (-not $kodePath) { throw 'Kode was not installed; run install.ps1 -DryRun to see why.' }

if ($SkipToolchain) {
    Say 'Skipping clang and MinGW (-SkipToolchain).'
} else {
    # --- 2. clang (the LLVM backend) --------------------------------------
    $clang = Find-Program 'clang' @((Join-Path $env:ProgramFiles 'LLVM\bin\clang.exe'))
    if (-not $clang) {
        Install-Winget 'LLVM.LLVM' 'LLVM (clang)' | Out-Null
        $clang = Find-Program 'clang' @((Join-Path $env:ProgramFiles 'LLVM\bin\clang.exe'))
    }

    # --- 3. gcc (the linker driver) ---------------------------------------
    $gcc = Find-Gcc
    if (-not $gcc) {
        Install-Winget 'BrechtSanders.WinLibs.POSIX.UCRT' 'MinGW-w64 (gcc)' | Out-Null
        $gcc = Find-Gcc
    }

    if ($clang) { Set-ToolVar 'KODE_CLANG' $clang; Say "  clang      $clang" }
    else { Say '  clang      NOT FOUND; install LLVM: winget install LLVM.LLVM' }
    if ($gcc) { Set-ToolVar 'KODE_CC' $gcc; Say "  gcc        $gcc" }
    else { Say '  gcc        NOT FOUND; install MinGW-w64: winget install BrechtSanders.WinLibs.POSIX.UCRT' }
}

# --- 4. Prove it -----------------------------------------------------------

Say ''
Say 'Checking the toolchain (this compiles a three-line program)...'
& $kodePath doctor
if ($LASTEXITCODE -ne 0) {
    Write-Host 'Kode is installed but the toolchain is not ready yet.' -ForegroundColor Yellow
    Write-Host 'Open a new terminal and run `kode doctor`; the paths above say what is missing.' -ForegroundColor Yellow
    # `irm | iex` runs in the caller's session, where `exit` would close the window.
    if ($PSCommandPath) { exit 1 }
    return
}

Say ''
Say 'Done. Try:'
Say '  kode --version'
Say '  kode run hello.kode'
