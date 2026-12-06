[CmdletBinding()]
param([switch]$RuntimeOnly, [switch]$CompareRuntime, [switch]$ScopedDefender)

$ErrorActionPreference = 'Stop'
$candidate = Join-Path $env:RUNNER_TEMP 'otter-native-candidate'
$target = Join-Path (Split-Path -Parent $env:GITHUB_WORKSPACE) 'otter-ci-release-target'
$package = Join-Path $env:RUNNER_TEMP 'otter-native-package'
$runtime = Join-Path $env:RUNNER_TEMP 'otter-runtime'

function Measure-Phase([string]$Name, [scriptblock]$Action) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    try { & $Action }
    finally { Write-Host ('Otter CI phase {0}: {1:F3}s' -f $Name, $timer.Elapsed.TotalSeconds) }
}

if ($RuntimeOnly -and $CompareRuntime) { throw 'Select only one runtime mode.' }
if ($ScopedDefender -and !$CompareRuntime) { throw 'Scoped Defender requires the verified candidate package mode.' }
Measure-Phase build {
    & "$PSScriptRoot/build-native-candidate.ps1" -OutputDirectory $candidate -TargetDirectory $target -ScopedDefender:$ScopedDefender
}
if ($RuntimeOnly -or $CompareRuntime) {
    $probe = if ($CompareRuntime) { "$runtime-direct" } else { $runtime }
    Measure-Phase candidate-startup {
        python scripts/tests/native-package-runtime.py --candidate-dir $candidate --evidence-dir $probe
        if ($LASTEXITCODE -ne 0) { throw "Candidate startup probe failed: $LASTEXITCODE" }
    }
    if ($RuntimeOnly) { exit 0 }
}

Measure-Phase archive {
    & "$PSScriptRoot/package-native-candidate.ps1" -CandidateDirectory $candidate -OutputDirectory $package
    $zip = @(Get-ChildItem -LiteralPath $package -Filter '*-internal.zip' -File)
    if ($zip.Count -ne 1) { throw 'Expected exactly one native ZIP' }
    & "$PSScriptRoot/verify-native-package.ps1" -ZipPath $zip[0].FullName
}
Measure-Phase archive-startup {
    python scripts/tests/native-package-runtime.py --package-dir $package --evidence-dir $runtime
    if ($LASTEXITCODE -ne 0) { throw "Packaged startup probe failed: $LASTEXITCODE" }
}
if ($CompareRuntime) {
    python scripts/ci_compare_runtime.py "$runtime-direct/runtime.json" "$runtime/runtime.json"
    if ($LASTEXITCODE -ne 0) { throw 'Release payload and extracted ZIP runtime receipts disagree.' }
}
