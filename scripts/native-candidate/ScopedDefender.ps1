# Only an explicitly requested, exact-main internal candidate may enter this scope.
function Test-OtterDefenderCandidateContext {
    return ($env:GITHUB_ACTIONS -ceq 'true' -and
        $env:OTTER_CANDIDATE_RUNNER_ENVIRONMENT -ceq 'github-hosted' -and
        $env:RUNNER_OS -ceq 'Windows' -and
        $env:GITHUB_REPOSITORY -ceq 'aiaimimi0920/Otter' -and
        $env:GITHUB_EVENT_NAME -ceq 'workflow_dispatch' -and
        $env:GITHUB_REF -ceq 'refs/heads/main' -and $env:GITHUB_JOB -ceq 'candidate' -and
        $env:GITHUB_WORKFLOW_REF -ceq 'aiaimimi0920/Otter/.github/workflows/windows-candidate.yml@refs/heads/main' -and
        $env:GITHUB_SHA -cmatch '^[0-9a-f]{40}$' -and
        $env:OTTER_CANDIDATE_EXPECTED_SHA -ceq $env:GITHUB_SHA)
}

function Test-OtterDefenderActive($Status) {
    return ($Status.AMRunningMode -ceq 'Normal' -and
        $Status.RealTimeProtectionEnabled -eq $true -and $Status.OnAccessProtectionEnabled -eq $true)
}

function Test-OtterDefenderContextualRulesSupported($Status) {
    # Microsoft documents these minima for contextual exclusions. Never fall back to a plain path rule.
    return ([version]$Status.AMProductVersion -ge [version]'4.18.2205.7' -and
        [version]$Status.AMEngineVersion -ge [version]'1.1.19300.2')
}

function New-OtterDefenderBuildScope([string]$RepoRoot, [string]$Target, [string]$Output) {
    $temp = [IO.Path]::GetFullPath($env:RUNNER_TEMP)
    if ($temp -notmatch '^[A-Za-z]:\\' -or $temp -match '[*?%{}\[\]]' -or
        $temp -eq [IO.Path]::GetPathRoot($temp) -or
        $RepoRoot -ne [IO.Path]::GetFullPath($env:GITHUB_WORKSPACE) -or
        -not (Test-Path -LiteralPath $temp -PathType Container)) {
        throw 'Unexpected candidate runner paths.'
    }
    $build = Join-Path $temp ('otter-candidate-intermediates-' + [Guid]::NewGuid().ToString('N'))
    foreach ($other in @($RepoRoot, $Target, $Output)) {
        if ($build -eq $other -or $build.StartsWith($other + '\', [StringComparison]::OrdinalIgnoreCase) -or
            $other.StartsWith($build + '\', [StringComparison]::OrdinalIgnoreCase)) {
            throw 'Temporary build intermediates must not overlap source, reusable target, or candidate output.'
        }
    }
    $deps = Join-Path $build 'x86_64-pc-windows-msvc\release\deps'
    [void](Assert-OtterAbsolutePathNoReparsePoints -Path $deps -TrustedRootPath ([IO.Path]::GetPathRoot($deps)))
    if (Test-Path -LiteralPath $build) { throw 'Temporary candidate build directory is not new.' }
    [void][IO.Directory]::CreateDirectory($deps)
    return @{
        Directory = $build
        Rules = @(
            (Join-Path $deps '*.rlib') + '\:{PathType:file,ScanTrigger:OnAccess}'
            (Join-Path $deps '*.rmeta') + '\:{PathType:file,ScanTrigger:OnAccess}'
        )
    }
}

function Restore-OtterDefenderCandidateScope($Owned, [string]$Directory) {
    if (!$Owned.Count) { return }
    foreach ($rule in $Owned) {
        # Try removal even if a failed add or preference read left the state unknown.
        try { Remove-MpPreference -ExclusionPath $rule -ErrorAction Stop }
        catch { Write-Warning 'Removal reported an error; verifying whether any owned rule remains.' }
    }
    $current = @((Get-MpPreference -ErrorAction Stop).ExclusionPath)
    # Reject even a provider-normalized entry that no longer matches an exact owned string.
    if (@($current | Where-Object { $_ -and $_.StartsWith($Directory, [StringComparison]::OrdinalIgnoreCase) }).Count) {
        throw 'Temporary candidate Defender exclusions were not restored; refusing packaging.'
    }
    $Owned.Clear()
    if (!(Test-OtterDefenderActive (Get-MpComputerStatus -ErrorAction Stop))) {
        throw 'Defender active state changed during candidate build; refusing packaging.'
    }
    Write-Host 'Otter candidate Defender: restoration=verified'
}

function Invoke-OtterCandidateCompile {
    param([string]$RepoRoot, [string]$Target, [string]$Output, [scriptblock]$Build, [switch]$ScopedDefender)
    if (!$ScopedDefender) {
        & $Build
        return
    }
    if (!(Test-OtterDefenderCandidateContext)) {
        throw 'Scoped Defender is restricted to the exact official hosted main candidate dispatch.'
    }
    $oldBuild = $env:CARGO_BUILD_BUILD_DIR
    $owned = [Collections.Generic.List[string]]::new()
    $scope = $null
    try {
        $mode = 'unavailable'
        try {
            $status = Get-MpComputerStatus -ErrorAction Stop
            Write-Host ('Otter candidate Defender: running={0}; realtime={1}; onAccess={2}; platform={3}; engine={4}' -f
                $status.AMRunningMode, $status.RealTimeProtectionEnabled, $status.OnAccessProtectionEnabled,
                $status.AMProductVersion, $status.AMEngineVersion)
            if (!(Test-OtterDefenderActive $status)) {
                $mode = 'inactive-not-applied'
            } elseif (!(Test-OtterDefenderContextualRulesSupported $status)) {
                $mode = 'unsupported-not-applied'
            } else {
                if ($oldBuild -or $env:CARGO_BUILD_DIR) { throw 'Unexpected Cargo build-directory override.' }
                $scope = New-OtterDefenderBuildScope $RepoRoot $Target $Output
                $existing = @((Get-MpPreference -ErrorAction Stop).ExclusionPath)
                foreach ($rule in $scope.Rules) {
                    if ($existing -contains $rule) { throw 'Temporary scope unexpectedly already configured.' }
                    # Record ownership before mutating; a command can fail after a partial write.
                    $owned.Add($rule)
                    Add-MpPreference -ExclusionPath $rule -ErrorAction Stop
                }
                $actual = @((Get-MpPreference -ErrorAction Stop).ExclusionPath)
                if (@($owned | Where-Object { $actual -cnotcontains $_ }).Count -or
                    !(Test-OtterDefenderActive (Get-MpComputerStatus -ErrorAction Stop))) {
                    throw 'Could not verify the narrow exclusions and unchanged protection state.'
                }
                $env:CARGO_BUILD_BUILD_DIR = $scope.Directory
                $mode = 'scoped-configured'
            }
        } catch {
            if ($owned.Count) { Restore-OtterDefenderCandidateScope $owned $scope.Directory }
            Write-Warning "Optional scoped Defender configuration unavailable ($($_.CategoryInfo.Category)); building without it."
        }
        Write-Host "Otter candidate Defender: mode=$mode"
        & $Build
    } finally {
        $env:CARGO_BUILD_BUILD_DIR = $oldBuild
        if ($owned.Count) { Restore-OtterDefenderCandidateScope $owned $scope.Directory }
    }
}
