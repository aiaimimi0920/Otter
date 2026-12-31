# Run local command, queue and measurement contracts without compiling Otter.
# Each PowerShell test runs in its own scope so its mocks cannot leak.
[CmdletBinding()]
param([Parameter(Mandatory = $true)][string]$FixtureRoot)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

& (Join-Path $PSScriptRoot 'Test-LocalFast.ps1') -FixtureRoot $FixtureRoot
& (Join-Path $PSScriptRoot 'Test-NativeFocused.ps1')
& (Join-Path $PSScriptRoot 'Test-NativeTestGraph.ps1')
& (Join-Path $PSScriptRoot 'Test-BuildLane.ps1')
& (Join-Path $PSScriptRoot 'Test-WorkspaceInventory.ps1')
& python -B -I (Join-Path $PSScriptRoot 'test_native_iteration.py')
if ($LASTEXITCODE -ne 0) { throw "Iteration meter tests failed: $LASTEXITCODE" }
