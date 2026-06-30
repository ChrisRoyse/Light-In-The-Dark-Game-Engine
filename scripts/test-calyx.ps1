[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateNotNullOrEmpty()]
    [string]$Package,

    [string]$TestFilter,

    [string]$FsvRoot,

    [string]$TargetDir,

    [switch]$NoCapture,

    [int]$LockTimeoutSeconds = 600
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$manifest = Join-Path $repoRoot "Calyx\Cargo.toml"
$runner = Join-Path $PSScriptRoot "test-rust-package.ps1"

$runnerArgs = @{
    ManifestPath = $manifest
    Package = $Package
    LockTimeoutSeconds = $LockTimeoutSeconds
}
if ($TestFilter) {
    $runnerArgs.TestFilter = $TestFilter
}
if ($FsvRoot) {
    $runnerArgs.FsvRoot = $FsvRoot
}
if ($TargetDir) {
    $runnerArgs.TargetDir = $TargetDir
}
if ($NoCapture) {
    $runnerArgs.NoCapture = $true
}

& $runner @runnerArgs
