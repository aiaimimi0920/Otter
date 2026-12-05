param(
    [switch]$Child,
    [string]$NextestProfile = 'ci',
    [string]$FilterExpr = '',
    [string]$PreviousFailures = '',
    [ValidateSet('Both', 'Standard', 'Interactive')][string]$AccountPartition = 'Both',
    [ValidatePattern('^(?:hash|balance):[12]/2$')][string]$Shard = '',
    [switch]$RetainTestReports,
    [string]$PlanDirectory = '',
    [switch]$PreflightOnly,
    [switch]$SlimHostLineTables
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$tools = Join-Path $root '.tmp-ci-runner'
# Complementary partitions of one tier and one metadata snapshot.
$restrictedMedia = 'test(/^image_decode::surface::tests::svg::/) | test(=image_decode::sticker::tests::sticker_webp_missing_codec_uses_bounded_child_and_preserves_errors) | test(=desktop::sticker_input::tests::webp_and_bmp_are_real_decodable_uploads_not_merely_extension_filters) | test(/application_images_(webp|svg)_/)'
$restrictedUia = 'test(/::live_source::observation::source_observation_/) | test(/^live_source_uia::process::tests::source_uia_(owned_edit|stalled_child)_/)'
# These callers launch the restricted geometry child but do not have "worker" in their names.
$captureUiaWorkers = @(
    'test(=desktop::capture_region::release::element::provider_tests::owned_list_rows_refine_the_quick_selector_and_crop_current_row)'
    'test(=capture_uia_probe::tests::owned_offscreen_control_returns_geometry_not_content)'
    'test(=capture_uia_probe::tests::stalled_geometry_child_times_out_and_releases_job_capacity)'
) -join ' | '
$ordinary = "(binary(integration) | package(otter-media) | test(javascript) | test(local_art) | test(art_local) | test(art_prepare) | test(worker) | test(shader) | test(surface_image) | test(surface_webp) | test(projection) | test(authorization) | $restrictedMedia | $restrictedUia | $captureUiaWorkers) - test(foreground_guard)"
$admin = ([Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if ($Child) {
    if ($admin -or $env:USERNAME -ne 'OtterTestUser') { throw 'Native tests require the provisioned standard account' }
    # Secondary logon starts with the new user's environment. Import only
    # verified non-secret CI markers and executable paths, not the runner environment.
    $context = Get-Content -Raw -LiteralPath "$tools/context.json" | ConvertFrom-Json
    $env:GITHUB_ACTIONS = $context.github
    $env:OTTER_CI_RUNNER_ENVIRONMENT = $context.hosted
    $env:RUNNER_OS = $context.os
    $env:USERPROFILE = [Environment]::GetFolderPath('UserProfile')
    $env:LOCALAPPDATA = [Environment]::GetFolderPath('LocalApplicationData')
    $env:APPDATA = [Environment]::GetFolderPath('ApplicationData')
    $env:TEMP = $env:TMP = Join-Path $env:LOCALAPPDATA 'Temp'
    $env:PATH = "$tools;$($context.rustBin);$env:PATH"
    Set-Location -LiteralPath $root
    $nextestArgs = @(
        'cargo', 'nextest', 'run',
        '--binaries-metadata', "$tools/binaries.json",
        '--cargo-metadata', "$tools/cargo.json",
        '--config-file', 'native/.config/nextest.toml',
        '--profile', [string]$context.profile,
        '--status-level', 'pass',
        [string]$context.emptyPolicy,
        '--no-fail-fast'
    )
    if ($context.filter) {
        $nextestArgs += @('-E', [string]$context.filter)
    }
    if ($context.shard) {
        $nextestArgs += @('--partition', [string]$context.shard)
    }
    & $context.python scripts/ci_hosted_foreground.py @nextestArgs
    exit $LASTEXITCODE
}
if (!$admin -or $env:GITHUB_ACTIONS -ne 'true' -or $env:OTTER_CI_RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'Only disposable GitHub-hosted Windows VMs may provision this fixture'
}
if ($PreflightOnly -and (!$PreviousFailures -or $FilterExpr -or $Shard -or $PlanDirectory -or
    $RetainTestReports -or $SlimHostLineTables -or $AccountPartition -ne 'Both')) {
    throw 'Preflight must cover the previous failures in both original accounts'
}
if ($SlimHostLineTables -and [string]::IsNullOrWhiteSpace($FilterExpr)) {
    throw 'Slim host line tables require a selected test filter'
}
if ($Shard -and $AccountPartition -ne 'Standard') {
    throw 'Only the standard-account inventory supports sharding'
}
if ($PlanDirectory -and ($Shard -or $AccountPartition -ne 'Interactive' -or !$RetainTestReports)) {
    throw 'An inventory needs unpartitioned exact-build metadata'
}
if ($PreviousFailures -and $AccountPartition -eq 'Standard') {
    throw 'Preflight must cover both original accounts'
}
# Compile once with the pinned toolchain. Run the resulting binaries as a real
# ordinary user; do not disable UAC, substitute a worker, or omit token tests.
New-Item -ItemType Directory -Path $tools | Out-Null
$utf8 = [Text.UTF8Encoding]::new($false)
function Write-NextestPlan {
    $inventory = @(
        'nextest', 'list',
        '--binaries-metadata', "$tools/binaries.json",
        '--cargo-metadata', "$tools/cargo.json",
        '--config-file', 'native/.config/nextest.toml', '--profile', $NextestProfile,
        '--message-format', 'json'
    )
    [IO.Directory]::CreateDirectory($PlanDirectory) | Out-Null
    foreach ($kind in 'selected','standard','interactive') {
        $expr = switch ($kind) {
            selected { $FilterExpr }
            standard { if ($FilterExpr) { "($FilterExpr) & ($ordinary)" } else { $ordinary } }
            interactive { if ($FilterExpr) { "($FilterExpr) - ($ordinary)" } else { "not ($ordinary)" } }
        }
        $options = if ($expr) { @('-E', $expr) } else { @() }
        $list = @(cargo @inventory @options)
        if ($LASTEXITCODE) { exit $LASTEXITCODE }
        [IO.File]::WriteAllText((Join-Path $PlanDirectory "$kind.json"), ($list -join "`n"), $utf8)
    }
}
$metadata = @(cargo metadata --locked --offline --manifest-path native/Cargo.toml --format-version 1)
if ($LASTEXITCODE) { exit $LASTEXITCODE }
[IO.File]::WriteAllText("$tools/cargo.json", ($metadata -join "`n"), $utf8)
# Scope line tables to this test build. Inventory, preflight and both accounts
# reuse its binaries; doctests and Release must not inherit the override.
$buildOptions = @()
if ($SlimHostLineTables) {
    $buildOptions = @('--config', "profile.test.package.otter-native.debug='line-tables-only'")
}
$compileTimer = [Diagnostics.Stopwatch]::StartNew()
$bins = @(cargo nextest list --locked --offline --workspace --manifest-path native/Cargo.toml --list-type binaries-only --message-format json @buildOptions)
if ($LASTEXITCODE) { exit $LASTEXITCODE }
Write-Host ('Otter CI phase nextest-build: {0:F3}s' -f $compileTimer.Elapsed.TotalSeconds)
[IO.File]::WriteAllText("$tools/binaries.json", ($bins -join "`n"), $utf8)
$cargo = rustup which cargo
if ($LASTEXITCODE) { exit $LASTEXITCODE }
Copy-Item -LiteralPath $cargo -Destination "$tools/cargo.exe"
$context = @{
    github = $env:GITHUB_ACTIONS
    hosted = $env:OTTER_CI_RUNNER_ENVIRONMENT
    os = $env:RUNNER_OS
    python = (Get-Command python.exe).Source
    rustBin = (Split-Path -Parent $cargo)
    profile = $NextestProfile
}

function Invoke-NextestPartitions([string]$Selection, [bool]$Preflight) {
    $context.emptyPolicy = if ($Preflight) { '--no-tests=warn' } else { '--no-tests=fail' }
    $timer = [Diagnostics.Stopwatch]::new()
    $standardExit = 0
    if ($Preflight -or $AccountPartition -ne 'Interactive') {
        $context.filter = if ($Selection) { "($Selection) & ($ordinary)" } else { $ordinary }
        # Split the measured serial hotspots; all other cases stay in the exact complement.
        # This is downstream of account/tier selection and does not change win32-serial.
        $hot = 'package(=otter-native) & test(/^desktop::application::authorization::tests::projection_inbox::receive_owner::(display_recovery|visible)::/)'
        if ($Shard -eq 'balance:1/2') { $context.filter = "($($context.filter)) & ($hot)" }
        if ($Shard -eq 'balance:2/2') { $context.filter = "($($context.filter)) - ($hot)" }
        [IO.File]::WriteAllText("$tools/context.json", ($context | ConvertTo-Json), $utf8)
        Write-Host "Starting standard-account Nextest partition (preflight=$Preflight)."
        $process = Start-Process -FilePath "$PSHOME/powershell.exe" -ArgumentList "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File `"$PSCommandPath`" -Child" -Credential $credentials -LoadUserProfile -WorkingDirectory $root -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru
        try {
            $null = $process.Handle # Retain the exit code after an asynchronous launch on Windows PowerShell.
            $timer.Start()
            while (-not $process.WaitForExit(60000)) {
                $progress = 'no recent test counter'
                foreach ($line in @(Get-Content -LiteralPath $stderr -Tail 30 -ErrorAction SilentlyContinue)) {
                    if ($line -match '^\s*(?:PASS|FAIL|SLOW)\s+\[[^\]]+\]\s+\(\s*(\d+)/(\d+)\)') {
                        $progress = "$($Matches[1])/$($Matches[2])"
                    }
                }
                Write-Host "Standard-account Nextest: $progress; $([int]$timer.Elapsed.TotalSeconds)s elapsed."
            }
            $process.WaitForExit()
            Get-Content -LiteralPath $stdout,$stderr | Out-Host
            $standardExit = $process.ExitCode
            Write-Host ('Otter CI phase nextest-standard (preflight={0}): {1:F3}s' -f $Preflight, $timer.Elapsed.TotalSeconds)
        } finally {
            $process.Dispose()
        }
        # A removed binary can invalidate yesterday's exact filter (94).
        if ($Preflight -and $standardExit -eq 94) {
            Write-Warning 'Prior filter no longer matches the test graph; running normal gates.'
            return 0
        }
        # 100 means test failure. Collect the other partition but never
        # continue after provisioning, discovery, foreground or runner failure.
        if ($standardExit -notin 0, 100) { throw "Standard-user runner failed: $standardExit" }
        if ($RetainTestReports -and !$Preflight -and !$standardExit) {
            Copy-TestReport 'standard'
        }
    }
    if ($AccountPartition -eq 'Standard') { return $standardExit }
    $interactive = if ($Selection) { "($Selection) - ($ordinary)" } else { "not ($ordinary)" }
    Write-Host "Standard-account exit=$standardExit. Starting original-desktop Nextest partition (preflight=$Preflight)."
    $timer.Restart()
    python scripts/ci_hosted_foreground.py cargo nextest run --binaries-metadata "$tools/binaries.json" --cargo-metadata "$tools/cargo.json" --config-file native/.config/nextest.toml --profile $NextestProfile --status-level pass $context.emptyPolicy --no-fail-fast -E $interactive | Out-Host
    $interactiveExit = $LASTEXITCODE
    if ($RetainTestReports -and !$Preflight -and !$interactiveExit) {
        Copy-TestReport 'interactive'
    }
    Write-Host ('Otter CI phase nextest-interactive (preflight={0}): {1:F3}s' -f $Preflight, $timer.Elapsed.TotalSeconds)
    if ($interactiveExit) { return $interactiveExit }
    return $standardExit
}

function Copy-TestReport([string]$Partition) {
    $report = Join-Path $root "native/target/nextest/$NextestProfile/junit.xml"
    $reports = Join-Path $env:RUNNER_TEMP 'otter-nextest-reports'
    [IO.Directory]::CreateDirectory($reports) | Out-Null
    Copy-Item -LiteralPath $report -Destination (Join-Path $reports "$Partition.xml")
}

$context.shard = if ($Shard -like 'hash:*') { $Shard } else { '' }
$account = $null
try {
    if ($PreviousFailures -or $AccountPartition -ne 'Interactive') {
        Copy-Item -LiteralPath (Get-Command cargo-nextest.exe).Source -Destination "$tools/cargo-nextest.exe"
        $user = 'OtterTestUser'
        $password = ConvertTo-SecureString ("T1!" + [guid]::NewGuid().ToString('N')) -AsPlainText -Force
        $account = New-LocalUser -Name $user -Password $password
        $sid = '*' + $account.SID.Value
        # No access to the runner's profile, credentials, or release toolchain.
        # Only these repository-owned test scratch/report directories are writable.
        foreach ($dir in '.tmp','native/target/nextest','native/target/test-fixtures') {
            $path = Join-Path $root $dir
            [IO.Directory]::CreateDirectory($path) | Out-Null
            icacls $path /grant "${sid}:(OI)(CI)M" | Out-Null
            if ($LASTEXITCODE) { exit $LASTEXITCODE }
        }
        $credentials = [PSCredential]::new("$env:COMPUTERNAME\$user", $password)
        $stdout = Join-Path $env:RUNNER_TEMP 'standard-tests.out'
        $stderr = Join-Path $env:RUNNER_TEMP 'standard-tests.err'
    }
    if ($PreviousFailures) {
        $retest = Invoke-NextestPartitions $PreviousFailures $true
        if ($retest -or $PreflightOnly) { exit $retest }
    }
    if ($PlanDirectory) { Write-NextestPlan }
    exit (Invoke-NextestPartitions $FilterExpr $false)
} finally {
    if ($account) { Remove-LocalUser -SID $account.SID }
    # Only remove the files this launcher created, never recurse a fixture tree.
    foreach ($name in 'cargo.json','binaries.json','context.json','cargo.exe','cargo-nextest.exe') {
        $path = Join-Path $tools $name
        if (Test-Path -LiteralPath $path -PathType Leaf) { Remove-Item -LiteralPath $path -Force }
    }
    [IO.Directory]::Delete($tools)
}
