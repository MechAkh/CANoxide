<#
.SYNOPSIS
    Helper steps of the release build (.github/workflows/release.yml).

.DESCRIPTION
    One action per call. Any failure throws, so the exit code is non-zero.
    Runs on Windows PowerShell 5.1 and on PowerShell 7.

    Version     Print the version of the [package] section of Cargo.toml.
    CheckTag    Fail unless -Tag is "v" + the version in Cargo.toml.
    Sums        Write -OutFile with the SHA-256 of each of -Files in -Dir:
                lower-case hex, two spaces, file name, one line per file, LF.
    VerifySums  Check each file listed in -SumsFile (in -Dir) against its sum.
    Notes       Print the CHANGELOG.md section of -Version (default: the
                Cargo.toml version), and with -SumsFile write -OutFile: the
                section followed by a "### SHA-256" block with the sums.
    CheckPaths  Fail when one of the -Needle strings (case-insensitive, with
                "\" or "/", as ASCII or UTF-16LE text) is in one of -Files.

.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File tools\release.ps1 -Action Notes -Version 0.6.0
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('Version', 'CheckTag', 'Sums', 'VerifySums', 'Notes', 'CheckPaths')]
    [string]$Action,
    [string]$Tag,
    [string]$Version,
    [string]$Dir,
    [string[]]$Files,
    [string]$SumsFile,
    [string]$OutFile,
    [string[]]$Needle
)

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

function Get-CargoVersion {
    $cargoToml = Join-Path $repoRoot 'Cargo.toml'
    $section = ''
    foreach ($line in Get-Content -LiteralPath $cargoToml) {
        $t = $line.Trim()
        if ($t -match '^\[(.+)\]$') { $section = $Matches[1].Trim(); continue }
        if ($section -eq 'package' -and $t -match '^version\s*=\s*"([^"]+)"') {
            $v = $Matches[1]
            if ($v -notmatch '^\d+\.\d+\.\d+([-+][0-9A-Za-z.-]+)?$') { throw "unexpected version in Cargo.toml: $v" }
            return $v
        }
    }
    throw 'no version in the [package] section of Cargo.toml'
}

function Require([string]$Name, $Value) {
    if (-not $Value) { throw "-$Name is required for -Action $Action" }
}

function Get-Sha256([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

# Sum lines of a SHA256SUMS file: @{ Hash; Name }.
function Read-Sums([string]$Path) {
    $text = [System.IO.File]::ReadAllText((Resolve-Path -LiteralPath $Path).ProviderPath)
    $result = @()
    foreach ($line in $text.Split("`n")) {
        if ($line -eq '') { continue }
        if ($line -notmatch '^([0-9a-f]{64})  ([^\\/\r]+)$') { throw "bad line in ${Path}: '$line'" }
        $result += New-Object PSObject -Property @{ Hash = $Matches[1]; Name = $Matches[2] }
    }
    if ($result.Count -eq 0) { throw "no sums in $Path" }
    return $result
}

function Get-ChangelogSection([string]$Ver) {
    $path = Join-Path $repoRoot 'CHANGELOG.md'
    $lines = [System.IO.File]::ReadAllText($path, [System.Text.Encoding]::UTF8).Replace("`r`n", "`n").Split("`n")
    $head = '^##\s+' + [regex]::Escape($Ver) + '(\s|$)'
    $start = -1
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i] -match $head) { $start = $i + 1; break }
    }
    if ($start -lt 0) { throw "CHANGELOG.md has no section '## $Ver'" }
    $end = $lines.Count
    for ($i = $start; $i -lt $lines.Count; $i++) {
        if ($lines[$i] -match '^##\s') { $end = $i; break }
    }
    $body = @()
    if ($end -gt $start) { $body = $lines[$start..($end - 1)] }
    $text = ($body -join "`n").Trim()
    if (-not $text) { throw "the CHANGELOG.md section '## $Ver' is empty" }
    return $text
}

switch ($Action) {
    'Version' {
        Write-Output (Get-CargoVersion)
    }
    'CheckTag' {
        Require 'Tag' $Tag
        $v = Get-CargoVersion
        if ($Tag -cne "v$v") { throw "tag '$Tag' does not match the version in Cargo.toml (expected 'v$v')" }
        Write-Output "Tag $Tag matches Cargo.toml version $v"
    }
    'Sums' {
        Require 'Dir' $Dir; Require 'Files' $Files; Require 'OutFile' $OutFile
        $names = @($Files | Sort-Object -Unique)
        $names = [string[]]$names
        [Array]::Sort($names, [StringComparer]::OrdinalIgnoreCase)
        $out = ''
        foreach ($n in $names) {
            if ($n -match '[\\/]') { throw "file name with a folder: $n (use -Dir)" }
            $p = Join-Path $Dir $n
            if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { throw "file not found: $p" }
            $out += (Get-Sha256 $p) + '  ' + $n + "`n"
        }
        $full = [System.IO.Path]::GetFullPath([System.IO.Path]::Combine((Get-Location).ProviderPath, $OutFile))
        [System.IO.File]::WriteAllText($full, $out, $utf8NoBom)
        Write-Output $out.TrimEnd("`n")
    }
    'VerifySums' {
        Require 'Dir' $Dir; Require 'SumsFile' $SumsFile
        $bad = 0
        foreach ($s in Read-Sums $SumsFile) {
            $p = Join-Path $Dir $s.Name
            if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { Write-Output "MISSING   $($s.Name)"; $bad++; continue }
            $h = Get-Sha256 $p
            if ($h -ne $s.Hash) { Write-Output "MISMATCH  $($s.Name) ($h)"; $bad++ }
            else { Write-Output "OK        $($s.Name)" }
        }
        if ($bad -ne 0) { throw "$bad file(s) do not match $SumsFile" }
    }
    'Notes' {
        if (-not $Version) { $Version = Get-CargoVersion }
        $section = Get-ChangelogSection $Version
        if (-not $SumsFile) {
            Write-Output $section
            break
        }
        Require 'OutFile' $OutFile
        $sums = (Read-Sums $SumsFile | ForEach-Object { $_.Hash + '  ' + $_.Name }) -join "`n"
        $notes = $section + "`n`n### SHA-256`n`n" + '```' + "`n" + $sums + "`n" + '```' + "`n"
        $full = [System.IO.Path]::GetFullPath([System.IO.Path]::Combine((Get-Location).ProviderPath, $OutFile))
        [System.IO.File]::WriteAllText($full, $notes, $utf8NoBom)
        Write-Output $notes.TrimEnd("`n")
    }
    'CheckPaths' {
        Require 'Files' $Files; Require 'Needle' $Needle
        $latin1 = [System.Text.Encoding]::GetEncoding(28591)
        $patterns = @()
        foreach ($n in $Needle) {
            if (-not $n -or $n.Length -lt 4) { throw "needle too short: '$n'" }
            foreach ($variant in @($n.Replace('/', '\'), $n.Replace('\', '/')) | Sort-Object -Unique) {
                $patterns += New-Object PSObject -Property @{ Text = $variant; Kind = 'ASCII'; Bytes = $variant }
                $wide = $latin1.GetString([System.Text.Encoding]::Unicode.GetBytes($variant))
                $patterns += New-Object PSObject -Property @{ Text = $variant; Kind = 'UTF-16LE'; Bytes = $wide }
            }
        }
        $found = 0
        foreach ($f in $Files) {
            $content = $latin1.GetString([System.IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $f).ProviderPath))
            foreach ($pat in $patterns) {
                $at = $content.IndexOf($pat.Bytes, [StringComparison]::OrdinalIgnoreCase)
                if ($at -ge 0) {
                    Write-Output "FOUND  $f  '$($pat.Text)' ($($pat.Kind)) at byte $at"
                    $found++
                }
            }
            Write-Output "checked $f"
        }
        if ($found -ne 0) { throw "$found build path(s) found in the release files" }
    }
}
