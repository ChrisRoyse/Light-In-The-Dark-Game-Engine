[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateNotNullOrEmpty()]
    [string]$Package,

    [string]$TestFilter,

    [string[]]$Features,

    [string]$FsvRoot,

    [string]$TargetDir,

    [switch]$NoCapture,

    [switch]$Locked,

    [int]$LockTimeoutSeconds = 600,

    [int]$TestTimeoutSeconds = 900
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$manifest = Join-Path $repoRoot "Cargo.toml"
$runner = Join-Path $PSScriptRoot "test-rust-package.ps1"

function Get-SourceTargetKey {
    $head = (& git -C $repoRoot rev-parse HEAD).Trim()
    $status = (& git -C $repoRoot status --porcelain=v1 -- Cargo.toml Cargo.lock crates Calyx/Cargo.toml Calyx/Cargo.lock Calyx/crates) -join "`n"
    $diff = & git -C $repoRoot diff --no-ext-diff --binary -- Cargo.toml Cargo.lock crates Calyx/Cargo.toml Calyx/Cargo.lock Calyx/crates
    $payload = "$head`n$status`n$($diff -join "`n")"
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $bytes = [System.Text.Encoding]::UTF8.GetBytes($payload)
        return ([BitConverter]::ToString($sha.ComputeHash($bytes))).Replace("-", "").ToLowerInvariant().Substring(0, 12)
    } finally {
        $sha.Dispose()
    }
}

$effectiveTargetDir = if ($TargetDir) {
    $TargetDir
} else {
    Join-Path $repoRoot ("target\test-gameeditor\source-" + (Get-SourceTargetKey))
}

$runnerArgs = @{
    ManifestPath = $manifest
    Package = $Package
    LockTimeoutSeconds = $LockTimeoutSeconds
    TestTimeoutSeconds = $TestTimeoutSeconds
}
if ($TestFilter) {
    $runnerArgs.TestFilter = $TestFilter
}
if ($Features -and $Features.Count -gt 0) {
    $runnerArgs.Features = $Features
}
if ($FsvRoot) {
    $runnerArgs.FsvRoot = $FsvRoot
}
$runnerArgs.TargetDir = $effectiveTargetDir
if ($NoCapture) {
    $runnerArgs.NoCapture = $true
}
if ($Locked) {
    $runnerArgs.Locked = $true
}

& $runner @runnerArgs
