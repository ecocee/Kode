# Install the Kode compiler on Windows from GitHub Releases.
#
#   irm https://raw.githubusercontent.com/ecocee/Kode/main/install.ps1 | iex
#   .\install.ps1 -Version 0.3.6
#   .\install.ps1 -Update
#   .\install.ps1 -Uninstall
#
# The release asset is kode-v<version>-windows-x86_64.tar.gz. It is verified
# against the release's SHA256SUMS.txt, unpacked with tar.exe (included in
# Windows 10 1803 and later), and installed under
# %LOCALAPPDATA%\Kode\versions\<tag> with %LOCALAPPDATA%\Kode\bin on the user
# PATH. The compiler embeds the runtime, so nothing else is installed.
#
# Works in Windows PowerShell 5.1 and PowerShell 7.

[CmdletBinding()]
param(
    [string]$Version,
    [switch]$Update,
    [switch]$Uninstall,
    [string]$InstallDir,
    [string]$BinDir,
    [switch]$NoPath
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2.0

$Repo = if ($env:KODE_REPO) { $env:KODE_REPO } else { 'ecocee/Kode' }
$DownloadBase = if ($env:KODE_RELEASES_URL) {
    $env:KODE_RELEASES_URL
} else {
    "https://github.com/$Repo/releases/download"
}
$ApiLatest = if ($env:KODE_API_URL) {
    "$env:KODE_API_URL/latest"
} else {
    "https://api.github.com/repos/$Repo/releases/latest"
}

$Root = if ($InstallDir) { $InstallDir } elseif ($env:KODE_INSTALL_DIR) { $env:KODE_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Kode' }
$Bin = if ($BinDir) { $BinDir } elseif ($env:KODE_BIN_DIR) { $env:KODE_BIN_DIR } else { Join-Path $Root 'bin' }
$Versions = Join-Path $Root 'versions'

function Write-Step([string]$Message) { Write-Host $Message }
function Fail([string]$Message) { throw "kode: $Message" }

# Windows PowerShell 5.1 defaults to TLS 1.0 on some builds; GitHub needs 1.2.
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch {
    # Older .NET without Tls12; Invoke-WebRequest will report the real error.
}

function Get-AssetArch {
    $arch = [Environment]::GetEnvironmentVariable('PROCESSOR_ARCHITECTURE')
    $real = [Environment]::GetEnvironmentVariable('PROCESSOR_ARCHITEW6432')
    if ($real) { $arch = $real }
    if (-not $arch) { Fail 'cannot determine the Windows architecture' }
    switch ($arch.ToUpperInvariant()) {
        'AMD64' { return 'x86_64' }
        'ARM64' {
            Fail "there is no prebuilt Windows arm64 release. Build from source: https://github.com/$Repo#install"
        }
        default {
            Fail "unsupported Windows architecture '$arch'. Prebuilt releases are x86_64 only; build from source: https://github.com/$Repo#install"
        }
    }
}

function Get-LatestTag {
    try {
        $release = Invoke-RestMethod -Uri $ApiLatest -UseBasicParsing -Headers @{
            'Accept'     = 'application/vnd.github+json'
            'User-Agent' = 'kode-install'
        } -TimeoutSec 20
        if ($release.tag_name) { return [string]$release.tag_name }
    } catch {
        Fail "cannot find the latest Kode release: $($_.Exception.Message). Pass -Version <tag>, or check your network connection."
    }
    Fail 'the release list did not name a tag; pass -Version <tag>'
}

function Resolve-Tag([string]$Value) {
    $tag = $Value.Trim()
    if ($tag -in @('latest', 'LATEST', 'stable')) { return Get-LatestTag }
    if ($tag.StartsWith('v')) { $tag = $tag.Substring(1) }
    if ($tag -notmatch '^[A-Za-z0-9][A-Za-z0-9._-]*$') {
        Fail "'$Value' is not a valid release version"
    }
    return "v$tag"
}

function Save-File([string]$Uri, [string]$Path, [string]$What) {
    try {
        Invoke-WebRequest -Uri $Uri -OutFile $Path -UseBasicParsing -TimeoutSec 120 `
            -Headers @{ 'User-Agent' = 'kode-install' }
    } catch {
        $response = $_.Exception.Response
        if ($response -and [int]$response.StatusCode -eq 404) {
            Fail "$What is not published: $Uri`nThis platform may not be built for that release. Files are listed at https://github.com/$Repo/releases/tag/$script:Tag"
        }
        Fail "could not download $What from $Uri`n$($_.Exception.Message)"
    }
}

function Get-ExpectedHash([string]$ManifestPath, [string]$Asset) {
    foreach ($line in Get-Content -LiteralPath $ManifestPath) {
        if ($line -match '^\s*([0-9a-fA-F]{64})\s+\*?(\S+)\s*$') {
            if ($Matches[2] -eq $Asset) {
                return $Matches[1].ToLowerInvariant()
            }
        }
    }
    Fail "SHA256SUMS.txt does not list $Asset; the release is incomplete"
}

function Install-Kode([string]$Tag) {
    $arch = Get-AssetArch
    $version = $Tag.Substring(1)
    $asset = "kode-$Tag-windows-$arch.tar.gz"

    Write-Step "Installing Kode $version (windows-$arch)"

    $tar = Get-Command tar.exe -ErrorAction SilentlyContinue
    if (-not $tar) {
        Fail 'tar.exe is required to unpack the release and was not found. It ships with Windows 10 1803 and later; on an older system, build from source: https://github.com/' + $Repo + '#install'
    }

    $temp = Join-Path ([IO.Path]::GetTempPath()) ("kode-install-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $temp | Out-Null
    try {
        $manifest = Join-Path $temp 'SHA256SUMS.txt'
        $archive = Join-Path $temp $asset
        Save-File "$DownloadBase/$Tag/SHA256SUMS.txt" $manifest "the checksum manifest for $Tag"
        Save-File "$DownloadBase/$Tag/$asset" $archive "the windows-$arch archive for $Tag"

        $expected = Get-ExpectedHash $manifest $asset
        $actual = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($expected -ne $actual) {
            Fail "checksum mismatch for $asset`n  expected $expected`n  got      $actual`nThe download is corrupt or has been tampered with; nothing was installed."
        }
        Write-Step "  checksum ok (sha256 $expected)"

        $unpack = Join-Path $temp 'unpack'
        New-Item -ItemType Directory -Path $unpack | Out-Null
        & $tar.Source -xzf $archive -C $unpack
        if ($LASTEXITCODE -ne 0) { Fail "cannot extract $asset" }

        $exe = Join-Path $unpack 'kode.exe'
        if (-not (Test-Path -LiteralPath $exe)) {
            Fail "$asset does not contain kode.exe; nothing was installed"
        }

        $reported = & $exe --version 2>$null
        if ($LASTEXITCODE -ne 0 -or "$reported" -notmatch "^kode $([regex]::Escape($version))") {
            Fail "the downloaded compiler did not run correctly (it reported '$reported'). Nothing was installed."
        }

        New-Item -ItemType Directory -Path $Versions -Force | Out-Null
        $dest = Join-Path $Versions $Tag
        if (Test-Path -LiteralPath $dest) { Remove-Item -LiteralPath $dest -Recurse -Force }
        New-Item -ItemType Directory -Path $dest -Force | Out-Null
        Copy-Item -Path (Join-Path $unpack '*') -Destination $dest -Recurse -Force

        New-Item -ItemType Directory -Path $Bin -Force | Out-Null
        Copy-Item -LiteralPath (Join-Path $dest 'kode.exe') -Destination (Join-Path $Bin 'kode.exe') -Force
        Set-Content -LiteralPath (Join-Path $Root 'current') -Value $Tag -Encoding ASCII

        if (-not $NoPath) {
            Add-UserPath $Bin
        }

        Write-Step ''
        Write-Step "Kode $version is installed."
        Write-Step "  kode --version"
        Write-Step "  kode run hello.kode"
    } finally {
        Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
    }
}

function Add-UserPath([string]$Directory) {
    $current = [Environment]::GetEnvironmentVariable('Path', 'User')
    $parts = @()
    if ($current) { $parts = $current -split ';' | Where-Object { $_ } }
    if ($parts -contains $Directory) {
        Write-Step "  $Directory is already on the user PATH"
    } else {
        $updated = (@($parts) + $Directory) -join ';'
        [Environment]::SetEnvironmentVariable('Path', $updated, 'User')
        Write-Step "  added $Directory to the user PATH"
    }
    if (($env:Path -split ';') -notcontains $Directory) {
        $env:Path = "$env:Path;$Directory"
    }
    Write-Step '  open a new terminal for the PATH change to reach other programs'
}

function Remove-UserPath([string]$Directory) {
    $current = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not $current) { return }
    $parts = $current -split ';' | Where-Object { $_ -and $_ -ne $Directory }
    [Environment]::SetEnvironmentVariable('Path', ($parts -join ';'), 'User')
}

function Uninstall-Kode {
    $exe = Join-Path $Bin 'kode.exe'
    if (Test-Path -LiteralPath $exe) {
        Remove-Item -LiteralPath $exe -Force
        Write-Step "removed $exe"
    }
    if (Test-Path -LiteralPath $Root) {
        if ($Root -eq $env:LOCALAPPDATA -or $Root.TrimEnd('\') -eq 'C:') {
            Fail "refusing to remove '$Root': not an installation directory"
        }
        Remove-Item -LiteralPath $Root -Recurse -Force
        Write-Step "removed $Root"
    } else {
        Write-Step "nothing installed at $Root"
    }
    if (-not $NoPath) { Remove-UserPath $Bin }
    Write-Step 'Kode uninstalled.'
}

try {
    if ($Uninstall) {
        Uninstall-Kode
        exit 0
    }

    if ($Version) {
        $script:Tag = Resolve-Tag $Version
    } else {
        Write-Step 'Finding the latest Kode release...'
        $script:Tag = Get-LatestTag
    }

    $previous = $null
    $currentFile = Join-Path $Root 'current'
    if (Test-Path -LiteralPath $currentFile) {
        $previous = (Get-Content -LiteralPath $currentFile -Raw).Trim()
    }

    Install-Kode $script:Tag

    if ($previous -and $previous -ne $script:Tag) {
        Write-Step "  replaced $previous"
    }
} catch {
    Write-Host $_.Exception.Message -ForegroundColor Red
    exit 1
}
