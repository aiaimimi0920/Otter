param(
    [switch]$Child,
    [string]$NextestProfile = 'ci',
    [string]$FilterExpr = ''
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$tools = Join-Path $root '.tmp-ci-runner'
# Complementary partitions of one tier and one metadata snapshot.
$ordinary = '(binary(integration) | package(otter-media) | test(javascript) | test(local_art) | test(art_local) | test(worker) | test(shader) | test(surface_image) | test(surface_webp) | test(projection) | test(authorization)) - test(foreground_guard)'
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
        '--no-tests=fail',
        '--fail-fast'
    )
    if ($context.filter) {
        $nextestArgs += @('-E', [string]$context.filter)
    }
    & $context.python scripts/ci_hosted_foreground.py @nextestArgs
    exit $LASTEXITCODE
}
if (!$admin -or $env:GITHUB_ACTIONS -ne 'true' -or $env:OTTER_CI_RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'Only disposable GitHub-hosted Windows VMs may provision this fixture'
}
# Compile once with the pinned toolchain. Run the resulting binaries as a real
# ordinary user; do not disable UAC, substitute a worker, or omit token tests.
New-Item -ItemType Directory -Path $tools | Out-Null
$utf8 = [Text.UTF8Encoding]::new($false)
$metadata = @(cargo metadata --locked --offline --manifest-path native/Cargo.toml --format-version 1)
if ($LASTEXITCODE) { exit $LASTEXITCODE }
[IO.File]::WriteAllText("$tools/cargo.json", ($metadata -join "`n"), $utf8)
$bins = @(cargo nextest list --locked --offline --workspace --manifest-path native/Cargo.toml --list-type binaries-only --message-format json)
if ($LASTEXITCODE) { exit $LASTEXITCODE }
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
    filter = if ($FilterExpr) { "($FilterExpr) & ($ordinary)" } else { $ordinary }
}
[IO.File]::WriteAllText("$tools/context.json", ($context | ConvertTo-Json), $utf8)
Copy-Item -LiteralPath (Get-Command cargo-nextest.exe).Source -Destination "$tools/cargo-nextest.exe"
$user = 'OtterTestUser'
$password = ConvertTo-SecureString ("T1!" + [guid]::NewGuid().ToString('N')) -AsPlainText -Force
$account = New-LocalUser -Name $user -Password $password
try {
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
    Write-Host 'Test binaries compiled. Starting standard-account Nextest partition.'
    $process = Start-Process -FilePath "$PSHOME/powershell.exe" -ArgumentList "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File `"$PSCommandPath`" -Child" -Credential $credentials -LoadUserProfile -WorkingDirectory $root -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru
    $null = $process.Handle # Retain the exit code after an asynchronous launch on Windows PowerShell.
    $timer = [Diagnostics.Stopwatch]::StartNew()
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
    Get-Content -LiteralPath $stdout,$stderr
    if ($process.ExitCode -ne 0) { throw "Standard-user test gate failed: $($process.ExitCode)" }
    $interactive = if ($FilterExpr) { "($FilterExpr) - ($ordinary)" } else { "not ($ordinary)" }
    Write-Host 'Standard-account partition passed. Starting original-desktop Nextest partition.'
    python scripts/ci_hosted_foreground.py cargo nextest run --binaries-metadata "$tools/binaries.json" --cargo-metadata "$tools/cargo.json" --config-file native/.config/nextest.toml --profile $NextestProfile --status-level pass --no-tests=fail --fail-fast -E $interactive
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
} finally {
    Remove-LocalUser -SID $account.SID
    # Only remove the files this launcher created, never recurse a fixture tree.
    foreach ($name in 'cargo.json','binaries.json','context.json','cargo.exe','cargo-nextest.exe') {
        Remove-Item -LiteralPath (Join-Path $tools $name) -Force
    }
    [IO.Directory]::Delete($tools)
}
