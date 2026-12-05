param(
    [Parameter(Mandatory=$true)][ValidateSet('Build', 'Restore')][string]$Mode,
    [Parameter(Mandatory=$true)][string]$Bundle
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root 'native/target'
$archive = Join-Path $Bundle 'tests.tar.zst'
$receipt = Join-Path $Bundle 'archive.json'
Set-Location -LiteralPath $root

if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_OS -cne 'Windows' -or
    $env:OTTER_CI_RUNNER_ENVIRONMENT -cne 'github-hosted' -or
    $env:GITHUB_SHA -cnotmatch '^[0-9a-f]{40}$' -or $env:GITHUB_RUN_ID -notmatch '^[0-9]+$' -or
    $env:GITHUB_RUN_ATTEMPT -notmatch '^[0-9]+$') {
    throw 'Test archives require an identified disposable Windows runner'
}
$head = git rev-parse HEAD
if ($LASTEXITCODE -or $head -cne $env:GITHUB_SHA) { throw 'Unexpected archive checkout' }
function Read-Sha256([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
}
$identity = [ordered]@{
    sha = $head
    run = $env:GITHUB_RUN_ID
    attempt = $env:GITHUB_RUN_ATTEMPT
    workspace = $root
    lock = Read-Sha256 'native/Cargo.lock'
    config = Read-Sha256 'native/.config/nextest.toml'
}
$timer = [Diagnostics.Stopwatch]::StartNew()
if ($Mode -eq 'Build') {
    New-Item -ItemType Directory -Path $Bundle | Out-Null
    cargo nextest archive --locked --offline --workspace --manifest-path native/Cargo.toml `
        --config-file native/.config/nextest.toml --profile ci --archive-file $archive --zstd-level 1
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    $identity.archive = Read-Sha256 $archive
    $identity.bytes = (Get-Item -LiteralPath $archive).Length
    [IO.File]::WriteAllText($receipt, ($identity | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
    Write-Host "Nextest archive: $($identity.bytes) bytes; SHA256 $($identity.archive)"
} else {
    $record = Get-Content -Raw -LiteralPath $receipt | ConvertFrom-Json
    foreach ($key in $identity.Keys) {
        # Some fixtures contain compile-time absolute paths. Refuse a different
        # checkout location rather than claiming support for relocation.
        if ($record.$key -cne $identity[$key]) { throw "Archive identity mismatch: $key" }
    }
    if ($record.bytes -ne (Get-Item -LiteralPath $archive).Length -or
        $record.archive -cne (Read-Sha256 $archive)) { throw 'Test archive digest mismatch' }
    if (Test-Path -LiteralPath $target) { throw 'Archive restore requires a clean target directory' }
    cargo nextest list --archive-file $archive --extract-to (Join-Path $root 'native') --list-type binaries-only --message-format json | Out-Null
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    foreach ($file in 'nextest/cargo-metadata.json','nextest/binaries-metadata.json','debug/otter-native.exe') {
        if (!(Test-Path -LiteralPath (Join-Path $target $file) -PathType Leaf)) {
            throw "Test archive did not restore $file"
        }
    }
}
Write-Host ('Otter CI phase nextest-archive-{0}: {1:F3}s' -f $Mode.ToLowerInvariant(), $timer.Elapsed.TotalSeconds)
