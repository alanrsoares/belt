# belt installer for Windows PowerShell
#
#   irm https://raw.githubusercontent.com/alanrsoares/belt/main/install.ps1 | iex
#
# Install a subset:
#   & ([scriptblock]::Create((irm https://raw.githubusercontent.com/alanrsoares/belt/main/install.ps1))) webdriver jwt
#
# Options (env vars):
#   GITHUB_TOKEN / GH_TOKEN   auth to lift anonymous GitHub API rate limits
#   BELT_VERSION              install a specific release tag: <crate>-vX.Y.Z
#                             (e.g. webdriver-v0.4.0) installs that tool at that
#                             version; v0.1.0-v0.3.0 are the old all-in-one bundles.
#                             Default: the newest release of each tool.
#   BELT_BIN_DIR              install destination (default $HOME\.local\bin)
#   BELT_API_URL              override release endpoint
[CmdletBinding()]
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$Tools
)

$ErrorActionPreference = 'Stop'

$Repo = "alanrsoares/belt"
$AllTools = @("belt", "belt-portkill", "belt-jwt", "belt-fanout", "belt-webdriver", "belt-pr")
$LegacyTools = @("portkill", "jwt", "fanout", "webdriver", "belt")
$DefaultBinDir = Join-Path $HOME ".local\bin"
$BinDir = if ($env:BELT_BIN_DIR) { $env:BELT_BIN_DIR } else { $DefaultBinDir }
$Token = if ($env:GITHUB_TOKEN) { $env:GITHUB_TOKEN } elseif ($env:GH_TOKEN) { $env:GH_TOKEN } else { "" }

# Accept either the crate name (jwt, pr) or the binary name (belt-jwt, belt-pr).
function Normalize-Tool($Name) {
    if ($Name -eq 'belt' -or $Name.StartsWith('belt-')) { return $Name }
    return "belt-$Name"
}

# Releases are per crate (<crate>-vX.Y.Z) and carry one tool each, so "latest"
# means the newest release of every tool. v0.1.0-v0.3.0 predate that and ship
# one bundle holding all tools.
$Mode = if (-not $env:BELT_VERSION) { 'latest' }
    elseif ($env:BELT_VERSION -match '^v?(0\.1\.|0\.2\.|0\.3\.0$)') { 'bundle' }
    else { 'tag' }

$Explicit = $Tools.Count -gt 0
if ($Explicit) {
    $SelectedTools = @()
    foreach ($raw in $Tools) {
        $tool = Normalize-Tool $raw
        if ($AllTools -notcontains $tool) {
            Write-Error "unknown tool: $raw (available: $($AllTools -join ' '))"
            exit 1
        }
        $SelectedTools += $tool
    }
} elseif ($Mode -eq 'bundle') {
    $SelectedTools = $LegacyTools
} elseif ($Mode -eq 'tag') {
    # <crate>-vX.Y.Z; every tool crate except `belt` builds a `belt-<crate>` binary.
    $Crate = Normalize-Tool ($env:BELT_VERSION -replace '-v[0-9][^-]*$', '')
    if ($AllTools -notcontains $Crate) {
        Write-Error "BELT_VERSION '$($env:BELT_VERSION)' is not a <tool>-vX.Y.Z tag (available: $($AllTools -join ' '))"
        exit 1
    }
    $SelectedTools = @($Crate)
} else {
    $SelectedTools = $AllTools
}

$Arch = if ([Environment]::Is64BitOperatingSystem) { "x64" } else {
    Write-Error "unsupported architecture: only 64-bit Windows is supported"
    exit 1
}

$Headers = @{
    "User-Agent" = "belt-installer"
}
if ($Token) {
    $Headers["Authorization"] = "Bearer $Token"
}

# Latest mode reads the recent releases, newest first, and takes each tool's
# first asset.
$ApiUrl = if ($env:BELT_API_URL) {
    $env:BELT_API_URL
} elseif ($Mode -eq 'latest') {
    "https://api.github.com/repos/$Repo/releases?per_page=100"
} else {
    "https://api.github.com/repos/$Repo/releases/tags/$($env:BELT_VERSION)"
}

$ReleaseVersion = if ($env:BELT_VERSION) { $env:BELT_VERSION } else { 'the latest releases' }
Write-Host ">> platform: windows-$Arch"
Write-Host ">> looking up $ReleaseVersion..."

try {
    $Response = Invoke-RestMethod -Uri $ApiUrl -Headers $Headers -Method Get
} catch {
    Write-Error "failed to look up release from $($ApiUrl): $_"
    exit 1
}

# One release object, or an array of them; flatten to a list of assets.
$Assets = @(foreach ($release in @($Response)) { foreach ($a in @($release.assets)) { $a } })

function Find-AssetUrl($Name) {
    $hit = $Assets | Where-Object { $_.name -eq $Name } | Select-Object -First 1
    if (-not $hit) { return $null }
    if ($Token) { return $hit.url } else { return $hit.browser_download_url }
}

$DownloadHeaders = @{ "User-Agent" = "belt-installer" }
if ($Token) {
    $DownloadHeaders["Authorization"] = "Bearer $Token"
    $DownloadHeaders["Accept"] = "application/octet-stream"
}

$TarExe = if (Test-Path "$env:SystemRoot\System32\tar.exe") { "$env:SystemRoot\System32\tar.exe" } else { "tar" }

# Download, verify (when the release has a sidecar) and unpack into $Dir.
# Returns $false when the release has no such asset.
function Get-Asset($Name, $Dir) {
    $url = Find-AssetUrl $Name
    if (-not $url) { return $false }

    New-Item -ItemType Directory -Path $Dir -Force | Out-Null
    $TarFile = Join-Path $Dir $Name
    Write-Host ">> downloading $Name..."
    Invoke-RestMethod -Uri $url -Headers $DownloadHeaders -OutFile $TarFile

    $shaUrl = Find-AssetUrl "$Name.sha256"
    if ($shaUrl) {
        $ShaFile = "$TarFile.sha256"
        Invoke-RestMethod -Uri $shaUrl -Headers $DownloadHeaders -OutFile $ShaFile
        $ExpectedSha = (Get-Content $ShaFile).Trim().Split(" ")[0]
        $ActualSha = (Get-FileHash -Path $TarFile -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($ExpectedSha.ToLowerInvariant() -ne $ActualSha) {
            Write-Error "checksum mismatch for $($Name):`n expected: $ExpectedSha`n actual:   $ActualSha"
            exit 1
        }
        Write-Host ">> checksum ok"
    }

    & $TarExe -xzf $TarFile -C $Dir | Out-Null
    return $true
}

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("belt-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $TmpDir -Force | Out-Null

try {
    if (-not (Test-Path $BinDir)) {
        New-Item -ItemType Directory -Path $BinDir -Force | Out-Null
    }

    $Installed = @()
    foreach ($tool in $SelectedTools) {
        $Asset = if ($Mode -eq 'bundle') { "belt-windows-$Arch.tar.gz" } else { "$tool-windows-$Arch.tar.gz" }
        $Dir = Join-Path $TmpDir "$Asset.d"
        if (-not (Test-Path $Dir)) {
            if (-not (Get-Asset $Asset $Dir)) {
                # A tool that has not shipped yet should not block installing the rest.
                if ($Mode -eq 'latest' -and -not $Explicit) {
                    Write-Host "- ${tool}: no windows-$Arch release yet, skipped"
                    continue
                }
                Write-Error "no $Asset in this release"
                exit 1
            }
        }

        $ExeName = "$tool.exe"
        $Src = Join-Path $Dir $ExeName
        $Dest = Join-Path $BinDir $ExeName
        if (-not (Test-Path $Src)) {
            Write-Error "$ExeName is missing from $Asset"
            exit 1
        }
        Copy-Item -Path $Src -Destination $Dest -Force
        $Installed += $tool
        Write-Host "[ok] $Dest"
    }

    if ($Installed.Count -eq 0) {
        Write-Error "nothing was installed"
        exit 1
    }

    $PathDirs = ($env:PATH -split [System.IO.Path]::PathSeparator)
    if ($PathDirs -notcontains $BinDir) {
        Write-Host "note: $BinDir is not in your PATH. Add it to your User PATH environment variable."
    }
} finally {
    if (Test-Path $TmpDir) {
        Remove-Item -Recurse -Force $TmpDir -ErrorAction SilentlyContinue
    }
}
