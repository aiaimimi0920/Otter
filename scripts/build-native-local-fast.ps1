[CmdletBinding()]
param(
    [switch]$PlanOnly,
    [switch]$Timings,
    [Alias('Profile')][ValidateSet('local-fast', 'dev-instant')][string]$BuildProfile = 'local-fast',
    [ValidateRange(0, 6)][int]$Jobs = 0,
    [string]$RepoRoot = '',
    [string]$TargetDirectory = ''
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'release/PathSafety.ps1')
. (Join-Path $PSScriptRoot 'dev/BuildLane.ps1')
$BuildProfile = $BuildProfile.ToLowerInvariant()

function Get-LocalPath([string]$Value) {
    if ($Value -notmatch '^C:[\\/]' -or $Value.Substring(2) -match '[:*?"<>|]') {
        throw 'Expected an absolute local C: path.'
    }
    $full = [IO.Path]::GetFullPath($Value).TrimEnd('\', '/')
    if ($full.Length -le 3) { throw 'Drive roots are not build directories.' }
    [void](Assert-OtterSafeRelativePath -RelativePath $full.Substring(3))
    return $full
}
if ([string]::IsNullOrWhiteSpace($RepoRoot)) { $RepoRoot = Join-Path $PSScriptRoot '..' }
$repo = Get-LocalPath $RepoRoot
if ($repo -match '\\linshi(\\|$)') { throw 'A temporary folder cannot own the repository.' }
Assert-OtterLocalBuildPath $repo
$local = Get-LocalPath ([Environment]::GetFolderPath('LocalApplicationData'))
$cache = [IO.Path]::Combine($local, 'Otter', 'DevBuildCache')
if ([string]::IsNullOrWhiteSpace($TargetDirectory)) { $TargetDirectory = Get-OtterWorktreeCache $repo $cache }
$target = Get-LocalPath $TargetDirectory
if (($target -ine $cache -and -not $target.StartsWith($cache + '\', [StringComparison]::OrdinalIgnoreCase)) -or
    $target -ieq $repo -or $target.StartsWith($repo + '\', [StringComparison]::OrdinalIgnoreCase) -or
    $repo.StartsWith($target + '\', [StringComparison]::OrdinalIgnoreCase) -or $target -match '\\linshi(\\|$)') {
    throw 'Use only the dedicated Otter DevBuildCache or a subdirectory outside the repository.'
}
Assert-OtterLocalBuildPath $target

$config = Join-Path $PSScriptRoot 'local-fast-cargo.toml'
$manifest = Join-Path $repo 'native\Cargo.toml'
Assert-OtterLocalBuildPath $manifest
Assert-OtterLocalBuildPath $config
if (-not (Test-Path -LiteralPath $manifest -PathType Leaf)) { throw 'Otter native manifest missing.' }
if (-not (Test-Path -LiteralPath $config -PathType Leaf)) { throw 'Local-only profile missing.' }

$exe = Join-Path $target "x86_64-pc-windows-msvc\$BuildProfile\otter.exe"
$dll = Join-Path $target "x86_64-pc-windows-msvc\$BuildProfile\otter_live_hover_hook.dll"
$lockPath = Join-Path $target '.otter-local-fast.lock'
$outputs = @($exe, $dll, $lockPath, (Join-Path $target $BuildProfile), (Join-Path $target 'cargo-timings'))
foreach ($profilePath in @($BuildProfile, "x86_64-pc-windows-msvc\$BuildProfile")) {
    foreach ($child in @('deps', 'build', '.fingerprint', 'incremental', 'examples')) {
        $outputs += Join-Path $target "$profilePath\$child"
    }
}
foreach ($path in $outputs) { Assert-OtterLocalBuildPath $path }

function Get-LocalBuildArguments {
    $effectiveJobs = Get-OtterBuildJobs
    if ($Jobs) { $effectiveJobs = [Math]::Min($Jobs, $effectiveJobs) }
    $arguments = @(
        'build', '--manifest-path', $manifest, '--locked', '--offline',
        '--profile', $BuildProfile, '--config', $config,
        '--target', 'x86_64-pc-windows-msvc', '--target-dir', $target,
        '--jobs', "$effectiveJobs",
        '-p', 'otter-native', '-p', 'otter-live-hover-hook', '--lib', '--bin', 'otter'
    )
    if ($Timings) { $arguments += '--timings' }
    return $arguments
}

$lease = if (-not $PlanOnly) { Enter-OtterBuildLane -Tier Medium }
$cacheLock = $null
try {
    $arguments = Get-LocalBuildArguments
    Write-Output 'LOCAL HAND-TEST ONLY. Not release/package/provenance evidence.'
    $display = foreach ($arg in $arguments) {
        if ($arg -match '^[a-zA-Z0-9_./:\\-]+$') { $arg }
        else { "'" + $arg.Replace("'", "''") + "'" }
    }
    Write-Output "cargo $($display -join ' ')"
    Write-Output "EXE: $exe`nDLL: $dll"
    if ($PlanOnly) { return }

    Assert-OtterLocalBuildPath $target
    [void][IO.Directory]::CreateDirectory($target)
    Assert-OtterLocalBuildPath $lockPath
    try {
        $cacheLock = [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
    } catch [IO.IOException] {
        throw "Another local build already holds $lockPath; wait until it finishes."
    }

    foreach ($path in $outputs) { Assert-OtterLocalBuildPath $path }
    foreach ($artifact in @($exe, $dll)) {
        if (Test-Path -LiteralPath $artifact -PathType Leaf) {
            [void](Assert-OtterAbsolutePathNoReparsePoints -Path $artifact -TrustedRootPath $target)
            try {
                $probe = [IO.File]::Open($artifact, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
                $probe.Dispose()
            } catch [IO.IOException] {
                throw "Output file is locked by a running process (exit $BuildProfile Otter or unhook windows first): $artifact"
            }
        }
    }

    $resource = $env:OTTER_NATIVE_RC
    if (-not $resource) {
        $rc = Get-Command rc.exe,llvm-rc.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($rc) {
            $resource = $rc.Source
        } else {
            $kitsBin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
            if (Test-Path -LiteralPath $kitsBin -PathType Container) {
                $kitRc = Get-ChildItem -LiteralPath $kitsBin -Directory -Filter '10.*' -ErrorAction SilentlyContinue |
                    Where-Object { $version = $null; [version]::TryParse($_.Name, [ref]$version) } |
                    Sort-Object { [version]$_.Name } -Descending |
                    ForEach-Object { Join-Path $_.FullName 'x64\rc.exe' } |
                    Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
                    Select-Object -First 1
                if ($kitRc) { $resource = $kitRc }
            }
        }
    }
    if (-not $resource -or $resource -notmatch '^C:[\\/]' -or -not (Test-Path -LiteralPath $resource -PathType Leaf)) { throw 'Local Windows resource compiler unavailable.' }

    $oldResource = $env:OTTER_NATIVE_RC
    $savedProfileVars = @{}
    $pushed = $false
    try {
        foreach ($entry in @(Get-ChildItem Env:CARGO_PROFILE_* -ErrorAction SilentlyContinue)) {
            $savedProfileVars[$entry.Name] = $entry.Value
            Remove-Item -LiteralPath "Env:$($entry.Name)"
        }
        $stopwatch = [Diagnostics.Stopwatch]::StartNew()
        Push-Location -LiteralPath $repo
        $pushed = $true
        $env:OTTER_NATIVE_RC = [IO.Path]::GetFullPath($resource)
        $global:LASTEXITCODE = 0
        & cargo @arguments
        if ($global:LASTEXITCODE -ne 0) { throw "$BuildProfile Cargo build failed: $global:LASTEXITCODE" }
        foreach ($artifact in @($exe, $dll)) {
            if (-not (Test-Path -LiteralPath $artifact -PathType Leaf)) { throw "Expected output missing: $artifact" }
            [void](Assert-OtterAbsolutePathNoReparsePoints -Path $artifact -TrustedRootPath $target)
        }
        Write-Output "Local hand-test build complete in $($stopwatch.Elapsed.TotalSeconds.ToString('F1')) seconds."
        Get-Item -LiteralPath $exe,$dll | Select-Object FullName,Length,LastWriteTime
    } finally {
        try {
            $env:OTTER_NATIVE_RC = $oldResource
            foreach ($kv in $savedProfileVars.GetEnumerator()) {
                Set-Item -LiteralPath "Env:$($kv.Key)" -Value $kv.Value
            }
        } finally { if ($pushed) { Pop-Location } }
    }
} finally {
    try { if ($null -ne $cacheLock) { $cacheLock.Dispose() } }
    finally { if ($null -ne $lease) { Exit-OtterBuildLane $lease } }
}
