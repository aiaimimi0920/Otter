# No build, real mutex acquisition, or writes. Exercise the normal script entry
# for plans and pass its exact args to the runner with local queue/Cargo stubs.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$entry = Join-Path $PSScriptRoot '..\test-native-focused.ps1'
function Get-Process { }
function Get-CimInstance { [pscustomobject]@{ FreePhysicalMemory = 8MB } }
function cargo { throw 'A plan must not invoke Cargo.' }
function Assert-Rejected([scriptblock]$Action, [string]$Pattern) {
    try { & $Action | Out-Null } catch {
        if ($_.Exception.Message -notmatch $Pattern) { throw }
        return
    }
    throw "Expected failure matching: $Pattern"
}

$prefix = 'cargo nextest run --locked --offline --manifest-path native/Cargo.toml ' +
    '--config-file native/.config/nextest.toml --profile default --target-dir native/target -p '
foreach ($kind in 'live', 'surface', 'save', 'capture', 'loom', 'canvas') {
    $expected = $prefix + "otter-native --lib --no-tests=fail --features test-$kind --build-jobs 6"
    $plan = (& $entry -Domain $kind -PlanOnly)[1]
    if ($plan -cne $expected) { throw "Wrong scoped plan for ${kind}: $plan" }
}
foreach ($kind in 'core', 'media', 'runtime', 'updater', 'host') {
    $owner = if ($kind -eq 'host') { 'otter-native' } else { "otter-$kind" }
    $expected = $prefix + "$owner --lib --no-tests=fail --build-jobs 6"
    $plan = (& $entry -Domain $kind -PlanOnly)[1]
    if ($plan -cne $expected) { throw "Wrong package plan for ${kind}: $plan" }
}
$plan = (& $entry -Domain export -PlanOnly)[1]
$expected = $prefix + "otter-native --lib --no-tests=fail --features 'test-capture,test-save' --build-jobs 6"
if ($plan -cne $expected) { throw "Wrong export plan: $plan" }
# Named slices select a library even if the nearest host workflow uses other features.
foreach ($case in @(
    @{ name = 'prefs-model'; owner = 'core'; root = 'preferences_model::' },
    @{ name = 'ocr-scan'; owner = 'core'; root = 'sensitive_patterns::ocr::' },
    @{ name = 'beautify'; owner = 'media'; root = 'export_beautify::' },
    @{ name = 'surface-layout'; owner = 'media'; root = 'surface_(native_measure|text|text_node|text_styles|viewport)::' }
)) {
    $base = $prefix + "otter-$($case.owner) --lib --no-tests=fail -E '"
    $scope = "test(/^$($case.root)/)"
    $plan = (& $entry -Domain $case.name -PlanOnly)[1]
    if ($plan -cne ($base + $scope + "' --build-jobs 6")) { throw "Wrong library slice: $plan" }
    $query = 'test(one) | test(two)'
    $plan = (& $entry -Domain $case.name -Filter $query -PlanOnly)[1]
    if ($plan -cne ($base + "$scope & ($query)' --build-jobs 6")) { throw "Lost slice: $plan" }
}
Assert-Rejected { & $entry -PlanOnly } 'Choose a -Domain'
Assert-Rejected { & $entry -Domain bogus -PlanOnly } 'Domain'
foreach ($bad in '', ' ', '--ignore-default-filter', 'test(a)" --no-tests=pass', "test(a)`n--profile ci") {
    Assert-Rejected { & $entry -Domain live -Filter $bad -PlanOnly } 'filterset'
}
$query = "test(silent_ocr) | test(/capture_history'case/)"
$plan = (& $entry -Domain OCR -Filter $query -Headless -Timings -PlanOnly)[1]
$expected = $prefix.Replace('profile default', 'profile headless') +
    "otter-native --lib --no-tests=fail --features 'test-capture,test-loom' " +
    "-E 'test(silent_ocr) | test(/capture_history''case/)' --timings --build-jobs 6"
if ($plan -cne $expected) { throw "Wrong OCR plan: $plan" }

. $entry -Domain ocr -Filter $query -Headless -Timings -PlanOnly | Out-Null
$script:events = [Collections.Generic.List[string]]::new()
function Enter-OtterBuildLane([switch]$HostTests) {
    $script:events.Add('enter')
    $script:hostReservation = $HostTests.IsPresent
    return 'fixture'
}
function Get-OtterBuildJobs { $script:events.Add('jobs'); return 3 }
function Exit-OtterBuildLane([string]$Lease) {
    if ($Lease -ne 'fixture') { throw 'Wrong build lease' }
    $script:events.Add('exit')
}
function cargo {
    $script:events.Add('cargo')
    if ((Get-Location).Path -ne $repo) { throw 'Wrong directory' }
    $script:argv = @($args)
    $global:LASTEXITCODE = $script:result
}
Invoke-OtterFocusedRun -Root $repo -CargoArgs $arguments -PlanOnly | Out-Null
if (($script:events -join ',') -ne 'jobs') { throw 'Plan took a lease or ran Cargo' }
$previousExitCode = Get-Variable LASTEXITCODE -Scope Global -ValueOnly -ErrorAction SilentlyContinue
Push-Location -LiteralPath $PSScriptRoot
try {
    foreach ($script:result in 4, 0) {
        $script:events.Clear()
        $run = { Invoke-OtterFocusedRun -Root $repo -CargoArgs $arguments -HostTests }
        if ($script:result) { Assert-Rejected $run 'Focused Nextest run failed: 4' }
        else { & $run | Out-Null }
        if (($script:events -join ',') -ne 'enter,jobs,cargo,exit') { throw 'Broken build lease lifecycle' }
        if (-not $script:hostReservation) { throw 'Host admission was not requested' }
        if ((Get-Location).Path -ne $PSScriptRoot) { throw 'Caller location not restored' }
        if (($script:argv -join "`n") -cne (($arguments + @('--build-jobs', '3')) -join "`n")) {
            throw 'Argument splitting or stale build pressure check'
        }
        $index = [array]::IndexOf($script:argv, '-E')
        if ($index -lt 0 -or $script:argv[$index + 1] -cne $query) { throw 'Filter not preserved as one argument' }
    }
    Invoke-OtterFocusedRun -Root $repo -CargoArgs $arguments | Out-Null
    if ($script:hostReservation) { throw 'Default library run reserved host memory' }
} finally {
    Pop-Location
    $global:LASTEXITCODE = $previousExitCode
}
Write-Output 'NATIVE_FOCUSED_TESTS_OK'
