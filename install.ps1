# Install the Kode compiler on Windows from GitHub Releases.
#
#   irm https://raw.githubusercontent.com/ecocee/Kode/main/install.ps1 | iex
#   .\install.ps1 -Version <version>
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
    [switch]$NoPath,
    [string]$From,
    [string]$Sums,
    [switch]$DryRun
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


function Write-Step([string]$Message) { Write-Host $Message }
function Fail([string]$Message) { throw "kode: $Message" }

# Windows PowerShell 5.1 defaults to TLS 1.0 on some builds; GitHub needs 1.2.
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch {
    # Older .NET without Tls12; Invoke-WebRequest will report the real error.
}

function Get-AssetArch {
    $arch = [Environment]::GetEnvironmentVariable('PROCESSOR_ARCHITEW6432')
    if (-not $arch) { $arch = [Environment]::GetEnvironmentVariable('PROCESSOR_ARCHITECTURE') }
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
    } catch {
        Fail "cannot find the latest Kode release: $($_.Exception.Message). Pass -Version <tag>, or check your network connection."
    }
    $tag = [string]$release.tag_name
    if (-not $tag) { Fail 'the release list did not name a tag; pass -Version <tag>' }
    return Resolve-Tag $tag
}

function Resolve-Tag([string]$Value) {
    $tag = $Value.Trim()
    if ($tag -in @('latest', 'LATEST', 'stable')) { return Get-LatestTag }
    $tag = $tag -replace '^v', ''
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
        $status = 0
        try {
            $response = $_.Exception.Response
            if ($response) { $status = [int]$response.StatusCode }
        } catch {
            # Some exceptions (e.g. HttpRequestException on PowerShell 7) have no
            # Response property; ignore and fall through to the generic message.
        }
        if ($status -eq 404) {
            Fail "$What is not published: $Uri`nFiles are listed at https://github.com/$Repo/releases"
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

# A recursive delete is the one irreversible thing in this script, so refuse a
# path that is a drive root, a bare directory name, or one of the user's own
# folders before touching it.
function Assert-Removable([string]$Path) {
    $full = $Path.TrimEnd('\', '/')
    $parent = if ($full) { Split-Path -Parent $full } else { $null }
    $dangerous = (-not $full) -or (-not $parent) -or ($full -match '^[A-Za-z]:$') -or ($full -eq '/')
    if (-not $dangerous) {
        foreach ($guard in @($env:LOCALAPPDATA, $env:USERPROFILE, $env:SystemDrive)) {
            if ($guard -and ($full -eq $guard.TrimEnd('\', '/'))) { $dangerous = $true }
        }
    }
    if ($dangerous) { Fail "refusing to remove '$Path': not an installation directory" }
}

function Install-Kode([string]$Tag) {
    $arch = Get-AssetArch
    $version = $Tag -replace '^v', ''
    $asset = "kode-$Tag-windows-$arch.tar.gz"

    $offline = [bool]$From
    $dryRun = [bool]$DryRun

    # Offline mode: the archive and manifest are already on disk.
    $archive = $null
    $manifest = $null
    if ($offline) {
        if (-not (Test-Path -LiteralPath $From)) { Fail "no archive at $From" }
        # Derive tag from the file name when --version was not given.
        if (-not $Tag) {
            $stem = [IO.Path]::GetFileName($From)
            $stem = $stem -replace '\.tar\.gz$', ''
            $rest = $stem -replace '^kode-v', ''
            if ($rest -eq $stem) { Fail "cannot read a version from $From; pass -Version" }
            $derived = $rest
            foreach ($cand in @('windows-x86_64')) {
                if ($rest -like "*-$cand") { $derived = $rest -replace "-$cand$", '' }
            }
            $Tag = Resolve-Tag $derived
            $version = $Tag -replace '^v', ''
            $asset = "kode-$Tag-windows-$arch.tar.gz"
        }
        $archive = $From
        if ($Sums) { $manifest = $Sums } else { $manifest = Join-Path (Split-Path -Parent $From) 'SHA256SUMS.txt' }
        if (-not (Test-Path -LiteralPath $manifest)) {
            Fail "no checksum manifest at $manifest`nPut SHA256SUMS.txt beside the archive, or pass -Sums <file>."
        }
    }

    if ($dryRun) { Write-Step "Dry run for Kode $version (windows-$arch)" } else { Write-Step "Installing Kode $version (windows-$arch)" }

    $tar = Get-Command tar.exe -ErrorAction SilentlyContinue
    if (-not $tar) {
        Fail "tar.exe is required to unpack the release and was not found. It ships with Windows 10 1803 and later; on an older system, build from source: https://github.com/$Repo#install"
    }
    $tarPath = if ($tar.Source) { $tar.Source } else { $tar.Definition }

    if (-not $offline) {
        if (-not $dryRun -or -not $Tag) {
            # need network for latest or real download
        }
        if (-not $Version -and -not $Tag) {
            # resolved by caller; nothing
        }
    }

    # Network path (non-offline): download unless dry-running with a version.
    if (-not $offline) {
        $temp = Join-Path ([IO.Path]::GetTempPath()) ("kode-install-" + [Guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Path $temp | Out-Null
        $manifest = Join-Path $temp 'SHA256SUMS.txt'
        $archive = Join-Path $temp $asset
        if (-not $dryRun -or -not $Version) {
            Save-File "$DownloadBase/$Tag/SHA256SUMS.txt" $manifest "the checksum manifest for $Tag"
            if (-not $dryRun) {
                Save-File "$DownloadBase/$Tag/$asset" $archive "the windows-$arch archive for $Tag"
            }
        }
    }

    # Checksum verification (if we have an archive).
    if ($archive -and (Test-Path -LiteralPath $archive)) {
        $expected = Get-ExpectedHash $manifest $asset
        $actual = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($expected -ne $actual) {
            Fail "checksum mismatch for $asset`n  expected $expected`n  got      $actual`nThe download is corrupt or has been tampered with; nothing was installed."
        }
        Write-Step "  checksum ok (sha256 $expected)"
    } elseif ($dryRun) {
        Write-Step "  manifest   $manifest (would be downloaded and verified)"
    }

    if ($dryRun) {
        Write-Step "  source     $(if ($offline) { $From } else { "$DownloadBase/$Tag/$asset" })"
        Write-Step "  manifest   $manifest"
        $dest = Join-Path $Versions $Tag
        $installed = Join-Path $Bin 'kode.exe'
        Write-Step "  install    $dest"
        Write-Step "  link       $installed -> $dest\kode.exe"
        if (-not $NoPath) { Write-Step "  PATH       would ensure $Bin is on the user PATH" }
        Write-Step ''
        Write-Step 'Dry run: nothing was changed.'
        # cleanup temp if created
        if (-not $offline -and $temp) { Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue }
        return
    }

    $temp = if ($offline) { Join-Path ([IO.Path]::GetTempPath()) ("kode-install-" + [Guid]::NewGuid().ToString('N')) } else { $temp }
    if ($offline) { New-Item -ItemType Directory -Path $temp | Out-Null }
    # For offline, copy archive/manifest into temp for extraction? We'll extract from $archive directly.
    $unpack = Join-Path $temp 'unpack'
    New-Item -ItemType Directory -Path $unpack | Out-Null
    try {
        & $tarPath -xzf $archive -C $unpack
        if ($LASTEXITCODE -ne 0) { Fail "cannot extract $asset" }

        # Two layouts: the managed SDK (bin\kode.exe beside bin\kode-codegen.exe
        # and lib\) or the older single-binary archive (kode.exe at the root).
        $sdkExe = Join-Path $unpack 'bin\kode.exe'
        if (Test-Path -LiteralPath $sdkExe) {
            $exe = $sdkExe
        } else {
            $exe = Join-Path $unpack 'kode.exe'
        }
        if (-not (Test-Path -LiteralPath $exe)) {
            Fail "$asset does not contain kode.exe (at the root or under bin\); nothing was installed"
        }

        $reported = & $exe --version 2>$null
        if ($LASTEXITCODE -ne 0 -or -not ("$reported" -match "^kode $([regex]::Escape($version))")) {
            Fail "the compiler in $asset did not run correctly (it reported '$reported'). Nothing was installed."
        }

        New-Item -ItemType Directory -Path $Versions -Force | Out-Null
        $dest = Join-Path $Versions $Tag
        if (Test-Path -LiteralPath $dest) { Remove-Item -LiteralPath $dest -Recurse -Force }
        New-Item -ItemType Directory -Path $dest -Force | Out-Null
        Copy-Item -Path (Join-Path $unpack '*') -Destination $dest -Recurse -Force

        New-Item -ItemType Directory -Path $Bin -Force | Out-Null
        $installed = Join-Path $Bin 'kode.exe'
        $destExe = if (Test-Path -LiteralPath (Join-Path $dest 'bin\kode.exe')) {
            Join-Path $dest 'bin\kode.exe'
        } else {
            Join-Path $dest 'kode.exe'
        }
        Copy-Item -LiteralPath $destExe -Destination $installed -Force
        Set-Content -LiteralPath (Join-Path $Root 'current') -Value $Tag -Encoding ASCII
        Write-Step "  installed $installed"

        if (-not $NoPath) { Add-UserPath $Bin }

        Write-Step ''
        Write-Step "Kode $version is installed."
        Write-Step '  kode --version'
        Write-Step '  kode run hello.kode'
    } finally {
        Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
    }
}

function Add-UserPath([string]$Directory) {
    $Directory = $Directory.TrimEnd('\', '/')
    $current = [Environment]::GetEnvironmentVariable('Path', 'User')
    $parts = @()
    if ($current) { $parts = @($current -split ';' | Where-Object { $_ }) }

    $present = @($parts | Where-Object { $_.TrimEnd('\', '/') -eq $Directory }).Count -gt 0
    if ($present) {
        Write-Step "  $Directory is already on the user PATH"
    } else {
        $updated = (@($parts) + $Directory) -join ';'
        [Environment]::SetEnvironmentVariable('Path', $updated, 'User')
        Write-Step "  added $Directory to the user PATH"
        Write-Step '  open a new terminal for the PATH change to reach other programs'
    }

    if (@($env:Path -split ';' | Where-Object { $_ -and $_.TrimEnd('\', '/') -eq $Directory }).Count -eq 0) {
        $env:Path = "$env:Path;$Directory"
    }
}

function Remove-UserPath([string]$Directory) {
    $Directory = $Directory.TrimEnd('\', '/')
    $current = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not $current) { return }
    $parts = @($current -split ';' | Where-Object { $_ -and ($_.TrimEnd('\', '/') -ne $Directory) })
    # Leaving an empty variable behind is worse than removing it.
    if ($parts.Count -eq 0) {
        [Environment]::SetEnvironmentVariable('Path', $null, 'User')
    } else {
        [Environment]::SetEnvironmentVariable('Path', ($parts -join ';'), 'User')
    }
}

function Uninstall-Kode {
    Assert-Removable $Root
    $exe = Join-Path $Bin 'kode.exe'
    if (Test-Path -LiteralPath $exe) {
        Remove-Item -LiteralPath $exe -Force
        Write-Step "removed $exe"
    }
    if (Test-Path -LiteralPath $Root) {
        Remove-Item -LiteralPath $Root -Recurse -Force
        Write-Step "removed $Root"
    } else {
        Write-Step "nothing installed at $Root"
    }
    if (-not $NoPath) { Remove-UserPath $Bin }
    Write-Step 'Kode uninstalled.'
}

try {
    $Root = if ($InstallDir) { $InstallDir } elseif ($env:KODE_INSTALL_DIR) { $env:KODE_INSTALL_DIR } elseif ($env:LOCALAPPDATA) { Join-Path $env:LOCALAPPDATA 'Kode' } else { Fail 'LOCALAPPDATA is not set; pass -InstallDir <directory>' }
    $Bin = if ($BinDir) { $BinDir } elseif ($env:KODE_BIN_DIR) { $env:KODE_BIN_DIR } else { Join-Path $Root 'bin' }
    $Versions = Join-Path $Root 'versions'

    if ($Uninstall) {
        Uninstall-Kode
        return
    }

    if ($Update -and $Version) {
        Fail '-Update installs the latest release; use -Version or -Update, not both.'
    }

    if ($From) {
        if ($Version) { $tag = Resolve-Tag $Version } else { $tag = '' }
    } elseif ($Version) {
        $tag = Resolve-Tag $Version
    } else {
        Write-Step 'Finding the latest Kode release...'
        $tag = Get-LatestTag
    }

    $previous = $null
    $currentFile = Join-Path $Root 'current'
    if (Test-Path -LiteralPath $currentFile) {
        $previous = ([string](Get-Content -LiteralPath $currentFile -Raw)).Trim()
        if (-not $previous) { $previous = $null }
    }

    Install-Kode $tag

    if ($previous -and $previous -ne $tag) {
        Write-Step "  replaced $previous"
    }
} catch {
    Write-Host $_.Exception.Message -ForegroundColor Red
    if ($PSCommandPath) { exit 1 }
    # `irm | iex` runs in the caller's session: exit would close the window.
    return
}
