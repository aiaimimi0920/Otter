$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$project = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..'))
. (Join-Path $project 'scripts/release/PathSafety.ps1')
. (Join-Path $project 'scripts/native-candidate/ScopedDefender.ps1')

# All Defender commands in this fixture are mocked; no local policy is read or written.
function Get-MpComputerStatus {
    [CmdletBinding()]param()
    $script:Reads++
    [pscustomobject]@{
        AMRunningMode = if ($script:Active) { 'Normal' } else { 'SxS Passive Mode' }
        RealTimeProtectionEnabled = $script:Active
        OnAccessProtectionEnabled = $script:Active
        AMProductVersion = $script:PlatformVersion
        AMEngineVersion = '1.1.19300.2'
    }
}
function Get-MpPreference {
    [CmdletBinding()]param()
    [pscustomobject]@{ ExclusionPath = $script:Rules.ToArray() }
}
function Add-MpPreference {
    [CmdletBinding()]param([string]$ExclusionPath)
    if (!$ExclusionPath.StartsWith($runnerTemp + '\', [StringComparison]::OrdinalIgnoreCase) -or
        $ExclusionPath -cnotmatch '\\otter-candidate-intermediates-[a-f0-9]{32}\\x86_64-pc-windows-msvc\\release\\deps\\\*\.(rlib|rmeta)\\:\{PathType:file,ScanTrigger:OnAccess\}$') {
        throw 'Unexpected scope.'
    }
    $script:Adds++
    $script:Rules.Add($ExclusionPath)
    if ($script:Adds -eq $script:FailAt) { throw 'Mock partial add failure.' }
}
function Remove-MpPreference {
    [CmdletBinding()]param([string]$ExclusionPath)
    if ($ExclusionPath -eq 'C:\keep-existing') { throw 'Pre-existing configuration touched.' }
    if (!$script:PreventRemoval) { [void]$script:Rules.Remove($ExclusionPath) }
}
function Assert-Restored {
    if (($script:Rules -join '|') -cne 'C:\keep-existing' -or $env:CARGO_BUILD_BUILD_DIR) {
        throw 'Scope or Cargo override leaked.'
    }
}
function Invoke-Fixture([scriptblock]$Build, [switch]$WithoutOptIn) {
    Invoke-OtterCandidateCompile -RepoRoot $repo -Target $target -Output $output -Build $Build -ScopedDefender:(!$WithoutOptIn)
}

$root = Join-Path $project ('.tmp/opt05-contract-' + [Guid]::NewGuid().ToString('N'))
$repo = Join-Path $root 'source'
$runnerTemp = Join-Path $root 'runner'
$target = Join-Path $root 'separate-reusable-target'
$output = Join-Path $runnerTemp 'package-candidate'
foreach ($dir in @($repo, $runnerTemp, $target, $output)) { [void][IO.Directory]::CreateDirectory($dir) }
$env:RUNNER_TEMP = $runnerTemp
$env:GITHUB_WORKSPACE = $repo
$env:GITHUB_ACTIONS = 'true'
$env:OTTER_CANDIDATE_RUNNER_ENVIRONMENT = 'github-hosted'
$env:RUNNER_OS = 'Windows'
$env:GITHUB_REPOSITORY = 'aiaimimi0920/Otter'
$env:GITHUB_EVENT_NAME = 'workflow_dispatch'
$env:GITHUB_REF = 'refs/heads/main'
$env:GITHUB_JOB = 'candidate'
$env:GITHUB_WORKFLOW_REF = 'aiaimimi0920/Otter/.github/workflows/windows-candidate.yml@refs/heads/main'
$env:GITHUB_SHA = 'a' * 40
$env:OTTER_CANDIDATE_EXPECTED_SHA = $env:GITHUB_SHA
$env:CARGO_BUILD_BUILD_DIR = $null
$env:CARGO_BUILD_DIR = $null
$script:Rules = [Collections.Generic.List[string]]::new()
$script:Rules.Add('C:\keep-existing')
$script:Reads = 0
$script:Adds = 0
$script:Active = $true
$script:PlatformVersion = '4.18.2205.7'
$script:FailAt = 0
$script:PreventRemoval = $false

Invoke-Fixture {
    if ($script:Rules.Count -ne 3 -or !$env:CARGO_BUILD_BUILD_DIR -or
        !(Test-Path -LiteralPath (Join-Path $env:CARGO_BUILD_BUILD_DIR 'x86_64-pc-windows-msvc\release\deps'))) {
        throw 'The verified scope is not active during this compiler invocation.'
    }
}
Assert-Restored
try {
    Invoke-Fixture { throw 'Mock compiler failure.' }
    throw 'Compiler failure was swallowed.'
} catch {
    if ($_.Exception.Message -cne 'Mock compiler failure.') { throw }
}
Assert-Restored
$script:FailAt = $script:Adds + 2
Invoke-Fixture { Assert-Restored }
Assert-Restored

$script:Active = $false
$addsBefore = $script:Adds
Invoke-Fixture { Assert-Restored }
if ($addsBefore -ne $script:Adds) { throw 'Inactive scan state was modified.' }
$script:Active = $true
$script:PlatformVersion = '4.18.2205.6'
Invoke-Fixture { Assert-Restored }
if ($addsBefore -ne $script:Adds) { throw 'Unsupported Defender platform was modified.' }
$script:PlatformVersion = '4.18.2205.7'
$readsBefore = $script:Reads
Invoke-Fixture { Assert-Restored } -WithoutOptIn
foreach ($case in @(
    @('GITHUB_ACTIONS', ''),
    @('GITHUB_EVENT_NAME', 'pull_request'),
    @('GITHUB_EVENT_NAME', 'push'),
    @('GITHUB_REF', 'refs/heads/ci/candidate'),
    @('GITHUB_REF', 'refs/tags/v0.3.2'),
    @('GITHUB_REPOSITORY', 'fork/Otter'),
    @('GITHUB_JOB', 'windows-release'),
    @('OTTER_CANDIDATE_RUNNER_ENVIRONMENT', 'self-hosted'),
    @('OTTER_CANDIDATE_EXPECTED_SHA', 'b'),
    @('GITHUB_WORKFLOW_REF', 'aiaimimi0920/Otter/.github/workflows/public-portable.yml@refs/heads/main')
)) {
    $old = [Environment]::GetEnvironmentVariable($case[0])
    [Environment]::SetEnvironmentVariable($case[0], $case[1])
    try {
        Invoke-Fixture { throw 'Untrusted context reached the compiler.' }
        throw 'Untrusted scoped request was not rejected.'
    } catch {
        if ($_.Exception.Message -cne 'Scoped Defender is restricted to the exact official hosted main candidate dispatch.') { throw }
    }
    finally { [Environment]::SetEnvironmentVariable($case[0], $old) }
}
if ($readsBefore -ne $script:Reads) { throw 'Untrusted context called Defender.' }

$script:PreventRemoval = $true
try {
    Invoke-Fixture {}
    throw 'The failure to restore did not block packaging.'
} catch {
    if ($_.Exception.Message -cne 'Temporary candidate Defender exclusions were not restored; refusing packaging.') { throw }
}
Write-Host 'Otter candidate Defender configuration and failure contracts: PASS'
