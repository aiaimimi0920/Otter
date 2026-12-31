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
}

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
} finally { $global:LASTEXITCODE = $savedExit }
Write-Output 'WORKSPACE_INVENTORY_TESTS_OK'
