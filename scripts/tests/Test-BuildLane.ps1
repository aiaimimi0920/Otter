# Use a real cross-thread Windows mutex with a fixture-only name. Never acquire
# the user's production lane or launch Cargo from these contract tests.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$laneScript = Join-Path $PSScriptRoot '..\dev\BuildLane.ps1'
. $laneScript
if ((Get-OtterTestTier @('otter-ui-text', 'otter-core')) -ne 'Light' -or
    (Get-OtterTestTier @('otter-ui-text', 'otter-runtime')) -ne 'Medium' -or
    (Get-OtterTestTier @('otter-runtime', 'otter-native')) -ne 'HeavyHost') {
    throw 'A batch must reserve for its heaviest owner.'
}
$name = 'Local\Otter.LaneFixture.' + [guid]::NewGuid().ToString('N')
function Get-OtterBuildLaneName { return $name }
$script:free = 5MB
$script:heavy = $null
function Get-Process { @($script:heavy | Where-Object { $_ -and -not $_.HasExited }) }
function Get-CimInstance { [pscustomobject]@{ FreePhysicalMemory = $script:free } }
$script:admissions = [Collections.Generic.List[string]]::new()
function Write-Host([string]$Object) {
    if ($Object -match '^Otter admission') { $script:admissions.Add($Object) }
}
$first = Enter-OtterBuildLane -TimeoutSeconds 0
$worker = [PowerShell]::Create()
try {
    [void]$worker.AddScript({
        param($Path, $Name)
        $ErrorActionPreference = 'Stop'
        . $Path
        function Get-OtterBuildLaneName { return $Name }
        function Get-Process { }
        try { $other = Enter-OtterBuildLane -TimeoutSeconds 0 }
        catch {
            if ($_.Exception.Message -notmatch 'timed out') { throw }
            return 'busy'
        }
        try { return 'acquired' } finally { Exit-OtterBuildLane $other }
    }).AddArgument($laneScript).AddArgument($name)
    $status = $worker.Invoke() -join ''
    if ($status -ne 'busy' -or $worker.Streams.Error.Count) { throw "Expected busy, got '$status': $($worker.Streams.Error)" }
    Exit-OtterBuildLane $first
    $first = $null
    $status = $worker.Invoke() -join ''
    if ($status -ne 'acquired' -or $worker.Streams.Error.Count) { throw "Expected acquired, got '$status': $($worker.Streams.Error)" }

    $script:heavy = [pscustomobject]@{
        Name = 'rustc'; PrivateMemorySize64 = 5GB; HasExited = $false; Disposals = 0
        Peer = $worker; Probe = ''; Waits = 0
    }
    $script:heavy | Add-Member ScriptMethod Dispose { $this.Disposals++ }
    $script:heavy | Add-Member ScriptMethod WaitForExit {
        param($Milliseconds)
        if ($Milliseconds -le 0 -or $Milliseconds -gt 3000) { throw 'Unbounded compiler wait' }
        $this.Waits++
        if ($this.Waits -eq 1) {
            # A blocked host must not hold the writer mutex while it waits for
            # external memory. The other runspace simulates an eligible library.
            $this.Probe = $this.Peer.Invoke() -join ''
            return $false
        }
        $this.HasExited = $true
        return $true
    }
    try { $first = Enter-OtterBuildLane -TimeoutSeconds 0; throw 'Low capacity did not block' }
    catch { if ($_.Exception.Message -notmatch 'capacity timed out') { throw } }
    if (($worker.Invoke() -join '') -ne 'acquired' -or $worker.Streams.Error.Count) { throw 'Capacity timeout leaked the lane' }
    $script:free = 6MB
    $first = Enter-OtterBuildLane -TimeoutSeconds 0
    Exit-OtterBuildLane $first
    $first = $null
    if ($script:heavy.HasExited) { throw 'Sufficient capacity should not wait' }
    # The workspace host test build now peaks around ~5 GiB; require 12 GiB headroom
    # against external compilers while smaller libraries remain admissible below it.
    $script:free = 12MB - 1
    try { $first = Enter-OtterBuildLane -HostTests -TimeoutSeconds 0; throw 'Host tests admitted without headroom' }
    catch { if ($_.Exception.Message -notmatch 'capacity timed out') { throw } }
    if (($worker.Invoke() -join '') -ne 'acquired' -or $worker.Streams.Error.Count) { throw 'Host timeout leaked the lane' }
    $script:free = 12MB
    $first = Enter-OtterBuildLane -HostTests -TimeoutSeconds 0
    Exit-OtterBuildLane $first
    $first = $null
    if ($script:heavy.HasExited) { throw 'Host tests should not wait at the capacity boundary' }
    $script:free = 8MB
    $first = Enter-OtterBuildLane -HostTests -TimeoutSeconds 15
    if ($script:heavy.Probe -ne 'acquired' -or $worker.Streams.Error.Count) { throw 'Waiting host blocked an eligible library' }
    if (-not $script:heavy.HasExited -or $script:heavy.Disposals -ne 6) { throw 'Compiler wait did not drain and release' }
    if (($worker.Invoke() -join '') -ne 'busy' -or $worker.Streams.Error.Count) { throw 'Admitted host lost exclusivity' }
    if ($script:admissions.Count -ne 4 -or
        @($script:admissions | Where-Object { $_ -notmatch '^Otter admission \(ms\): mutex=\d+ capacity=\d+$' }).Count) {
        throw 'Expected one split wait receipt for each successful admission only'
    }
    Exit-OtterBuildLane $first
    $first = $null
    # Multi-process aggregate memory: two 2.5 GiB compilers sum to 5 GiB (>= 4 GiB)
    # and must block Medium/default builds while still admitting Light library builds at >= 3 GiB.
    $p1 = [pscustomobject]@{ Name = 'rustc'; PrivateMemorySize64 = 2560MB; HasExited = $false; Disposals = 0 }
    $p2 = [pscustomobject]@{ Name = 'rustc'; PrivateMemorySize64 = 2560MB; HasExited = $false; Disposals = 0 }
    foreach ($p in $p1, $p2) {
        $p | Add-Member ScriptMethod Dispose { $this.Disposals++ }
        $p | Add-Member ScriptMethod WaitForExit { param($ms) return $false }
    }
    $script:heavy = @($p1, $p2)
    $script:free = 4MB
    try { $first = Enter-OtterBuildLane -Tier Medium -TimeoutSeconds 0; throw 'Aggregate compilers did not block Medium' }
    catch { if ($_.Exception.Message -notmatch 'capacity timed out') { throw } }
    $first = Enter-OtterBuildLane -Tier Light -TimeoutSeconds 0
    Exit-OtterBuildLane $first
    $first = $null
    $script:free = 8MB
    $first = Enter-OtterBuildLane -Tier Medium -TimeoutSeconds 0
    Exit-OtterBuildLane $first
    $first = $null
    if ($p1.Disposals -lt 3 -or $p2.Disposals -lt 3) { throw 'Multi-compiler handles were not all disposed' }
} finally {
    if ($null -ne $first) { Exit-OtterBuildLane $first }
    $worker.Dispose()
}

function Get-Process { }
function Get-CimInstance { [pscustomobject]@{ FreePhysicalMemory = 8MB } }
function cargo { throw 'Plans cannot invoke Cargo' }
$entry = Join-Path $PSScriptRoot '..\run-native-workspace.ps1'
$savedEnv = @($env:CARGO_TARGET_DIR, $env:CARGO_BUILD_JOBS, $env:RUSTFLAGS) -join '|'
$inventory = & $entry -Action Inventory -PlanOnly
$check = & $entry -Action Check -PlanOnly
$full = & $entry -Action Full -PlanOnly
$prepare = 'cargo test --locked --workspace --manifest-path native/Cargo.toml --lib --no-run'
if ($inventory.Count -ne 3 -or $inventory[1] -cne $prepare.Replace('--locked', '--locked --offline') -or
    $inventory[2] -cne 'cargo nextest list --locked --offline --workspace --manifest-path native/Cargo.toml --config-file native/.config/nextest.toml --profile ci') {
    throw 'Inventory must include the full unscoped workspace'
}
if ($check.Count -ne 2 -or $check[0] -notmatch 'target-nightly-check' -or $check[1] -notmatch 'cargo \+nightly check --locked --offline --workspace') {
    throw 'Nightly must stay separate'
}
if ($full.Count -ne 4 -or $full[1] -cne $prepare -or
    $full[2] -notmatch 'nextest run --locked --workspace.*--profile default --no-tests=fail' -or
    $full[3] -notmatch 'test --doc --locked --workspace.*--test-threads=1') { throw 'Missing full gate' }
if ((@($env:CARGO_TARGET_DIR, $env:CARGO_BUILD_JOBS, $env:RUSTFLAGS) -join '|') -cne $savedEnv) {
    throw 'Workspace environment leaked'
}
Write-Output 'BUILD_LANE_TESTS_OK'
