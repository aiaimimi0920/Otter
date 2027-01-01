# Validate the full-inventory shortcut without taking a real build lease or
# launching Cargo. An unrelated matching smoke test cannot cover a missing case.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$entry = Join-Path $PSScriptRoot '../run-native-workspace.ps1'
function Get-Process { }
function Get-CimInstance { [pscustomobject]@{ FreePhysicalMemory = 8MB } }
function cargo { throw 'Plan launched Cargo' }
function Assert-Failure([scriptblock]$Attempt, [string]$Message) {
    try { & $Attempt | Out-Null } catch {
        if ($_.Exception.Message -notmatch $Message) { throw }
        return
    }
    throw "Expected error: $Message"
}
$one = 'otter-native suite::first'
$two = 'otter-native::integration suite::second'
$expected = '(binary_id(=otter-native) & test(=suite::first)) | (binary_id(=otter-native::integration) & test(=suite::second))'
$plan = & $entry -Action Inventory -Cases "$one,$two" -PlanOnly
if ($plan.Count -ne 4 -or $plan[1] -notmatch '--lib --no-run$' -or
    $plan[2] -match ' -E |--features' -or $plan[2] -notmatch '--profile ci$' -or
    $plan[3] -cne "cargo nextest run --locked --offline --workspace --manifest-path native/Cargo.toml --config-file native/.config/nextest.toml --profile default --no-tests=fail -E '$expected'") {
    throw 'The list must remain unfiltered; only the run may select exact identities'
}
$many = (1..65 | ForEach-Object { "otter-core test_$_" }) -join ','
foreach ($bad in '', ' ', "$one,$one", "$one,", 'otter-native foo) | all()', "otter-native foo`nbar", ('a' * 6001), $many) {
    Assert-Failure { & $entry -Action Inventory -Cases $bad -PlanOnly } 'Invalid inventory cases'
}
foreach ($actionName in 'Check', 'Full') {
    Assert-Failure { & $entry -Action $actionName -Cases $one -PlanOnly } 'only valid for Inventory'
    Assert-Failure { & $entry -Action $actionName -LocalChanges -PlanOnly } 'only valid for Inventory'
}

# A library batch must not build product binaries, switch host features or
# silently consume the local CI selector. A mixed batch shares the warmed
# workspace harness while pure batches deduplicate just the named owners.
$other = 'otter-runtime suite::first'
$batch = & $entry -Action Batch -Cases "$one,$other" -PlanOnly
$batchScope = '--locked --offline --workspace --lib --manifest-path native/Cargo.toml --config-file native/.config/nextest.toml --profile default'
$exact = '(binary_id(=otter-native) & test(=suite::first)) | (binary_id(=otter-runtime) & test(=suite::first))'
if ($batch.Count -ne 3 -or $batch[1] -cne "cargo nextest list $batchScope -E '$exact'" -or
    $batch[2] -cne "cargo nextest run $batchScope --no-tests=fail -E '$exact'") {
    throw 'Mixed batch must list and run the same library identities without workspace preparation'
}
$pure = & $entry -Action Batch -Cases "$other,otter-core a,otter-core b" -PlanOnly
foreach ($line in $pure[1..2]) {
    if ($line -notmatch '--offline -p otter-core -p otter-runtime --lib --manifest-path' -or
        $line -match '--workspace|otter-native|--features') { throw "Unrelated batch target: $line" }
}
Assert-Failure { & $entry -Action Batch -PlanOnly } 'Batch requires'
Assert-Failure { & $entry -Action Batch -Cases $one -LocalChanges -PlanOnly } 'only valid for Inventory'
Assert-Failure { & $entry -Action Batch -Cases $one -Flow pin -PlanOnly } 'either -Cases or -Flow'
Assert-Failure { & $entry -Action Batch -Cases $one -LibrariesOnly -PlanOnly } 'requires Batch with a named'
Assert-Failure { & $entry -Action Inventory -Flow pin -LibrariesOnly -PlanOnly } 'requires Batch with a named'
foreach ($bad in $two, 'otter-native::bin/otter main', 'otter-unknown foo') {
    Assert-Failure { & $entry -Action Batch -Cases "$one,$bad" -PlanOnly } 'library tests only'
}
foreach ($sample in @(
    @{ Flow = 'locale'; HostCount = 16; Packages = @{ 'otter-ui-text' = 14; 'otter-relay-loom' = 3; 'otter-desktop-kit' = 3 } },
    @{ Flow = 'menu'; HostCount = 0; Packages = @{ 'otter-media' = 7; 'otter-desktop-kit' = 17 } },
    @{ Flow = 'annotation'; HostCount = 33; Packages = @{ 'otter-runtime' = 8 } },
    @{ Flow = 'toolbar'; HostCount = 23; Packages = @{ 'otter-interaction' = 7 } },
    @{ Flow = 'pin-settings'; HostCount = 9; Packages = @{ 'otter-core' = 2; 'otter-surface-ui' = 1 } },
    @{ Flow = 'pin'; HostCount = 28; Packages = @{ 'otter-core' = 10; 'otter-media' = 7 } }
)) {
    $flowPlan = & $entry -Action Batch -Flow $sample.Flow -PlanOnly
    $libPlan = & $entry -Action Batch -Flow $sample.Flow -LibrariesOnly -PlanOnly
    $ciPlan = & $entry -Action Inventory -Flow $sample.Flow -PlanOnly
    if ($ciPlan[2] -cne $plan[2] -or ($ciPlan[3] -split ' -E ')[1] -cne ($flowPlan[2] -split ' -E ')[1]) {
        throw 'A named flow must not narrow CI inventory or change its exact execution set'
    }
    if ($libPlan[2] -match 'otter-native|--workspace' -or
        [regex]::Matches($flowPlan[2], 'binary_id\(=otter-native\)').Count -ne $sample.HostCount) {
        throw "Wrong host coverage: $($sample.Flow)"
    }
    foreach ($owner in $sample.Packages.Keys) {
        foreach ($command in $libPlan[2], $flowPlan[2]) {
            if ([regex]::Matches($command, "binary_id\(=$owner\)").Count -ne $sample.Packages[$owner]) {
                throw "Wrong library coverage: $owner"
            }
        }
    }
}

function python {
    if ($args[-1] -ne '--local-changes') { throw 'Expected local tier selection' }
    $global:LASTEXITCODE = $selectorExit
    return $decision
}
$originalExit = Get-Variable LASTEXITCODE -Scope Global -ValueOnly -ErrorAction SilentlyContinue
try {
    $script:selectorExit = 0
    $script:decision = '{"tier":"slim","filter":"package(otter-core) | test(/desktop::/)","reason":"model"}'
    $localPlan = { & $entry -Action Inventory -LocalChanges -Cases "$one,$two" -PlanOnly }
    $slim = & $localPlan
    if ($slim[2] -cne "$($plan[2]) -E 'package(otter-core) | test(/desktop::/)'" -or $slim[3] -cne $plan[3]) {
        throw 'Expected CI selector only on the list, and exact cases only on the run'
    }
    $script:decision = '{"tier":"full","filter":"","reason":"shared"}'
    if ((& $localPlan)[2] -cne $plan[2]) { throw 'Full tier must omit -E' }
    $script:decision = '{"tier":"slim","filter":"","reason":"broken"}'
    Assert-Failure $localPlan 'Invalid local inventory tier'
    $script:selectorExit = 1
    Assert-Failure $localPlan 'Cannot select local inventory tier'
} finally { $global:LASTEXITCODE = $originalExit }

# Exercise the production list/run sequence, including the real exit-code guard.
. $entry -Action Inventory -PlanOnly | Out-Null
$PlanOnly = $false
$script:prepareExit = 5
$script:lists = 0
$script:listExit = 0
$script:runExit = 0
$script:runs = 0
function cargo {
    if ($args[0] -eq 'test' -and $args[-1] -eq '--no-run') {
        $global:LASTEXITCODE = $script:prepareExit
        return
    }
    if ($args[1] -eq 'list') {
        $script:lists++
        $global:LASTEXITCODE = $script:listExit
        return $script:rows
    }
    $script:runs++
    if ($args[1] -ne 'run' -or $args[-2] -cne '-E' -or $args[-1] -cne $expected) { throw 'Filter split or broadened' }
    $global:LASTEXITCODE = $script:runExit
}
$savedExit = Get-Variable LASTEXITCODE -Scope Global -ValueOnly -ErrorAction SilentlyContinue
try {
    $attempt = { Invoke-OtterWorkspaceTests @('--workspace') @('--config-file', 'native/.config/nextest.toml') (New-OtterInventorySelection "$one,$two") }
    Assert-Failure $attempt 'failed: 5'
    if ($script:lists -or $script:runs) { throw 'Failed preparation continued to Nextest' }
    $script:prepareExit = 0
    $script:rows = @($one, 'otter-native suite::second', $two.ToUpperInvariant(), ($two + '_extra'))
    Assert-Failure $attempt 'Missing exact.*suite::second'
    $script:rows = @($two, 'otter-core unrelated', $one)
    $script:listExit = 7
    Assert-Failure $attempt 'failed: 7'
    if ($script:runs -ne 0) { throw 'Failed or incomplete inventory launched tests' }
    $script:listExit = 0
    $script:runExit = 4
    Assert-Failure $attempt 'failed: 4'
    $script:runExit = 0
    & $attempt | Out-Null
    if ($script:runs -ne 2) { throw 'Expected one batch per complete inventory' }
    $Action = 'Batch'
    $selection = New-OtterInventorySelection "$one,$other"
    $expected = $selection.Filter
    $script:rows = @($one, 'otter-runtime suite::first_extra')
    $attemptBatch = { Invoke-OtterInventory @('--workspace', '--lib') $selection $selection.Filter }
    Assert-Failure $attemptBatch 'Missing exact.*otter-runtime suite::first'
    if ($script:runs -ne 2) { throw 'Partial library batch ran tests' }
    $script:rows = @($one, $other)
    & $attemptBatch | Out-Null
    if ($script:runs -ne 3) { throw 'Expected exactly one mixed library run' }
} finally { $global:LASTEXITCODE = $savedExit }
Write-Output 'WORKSPACE_INVENTORY_TESTS_OK'
