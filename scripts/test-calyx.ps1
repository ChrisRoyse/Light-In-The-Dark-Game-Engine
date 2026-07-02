[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateNotNullOrEmpty()]
    [string]$Package,

    [string]$TestFilter,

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
$manifest = Join-Path $repoRoot "Calyx\Cargo.toml"
$runner = Join-Path $PSScriptRoot "test-rust-package.ps1"

function Get-SourceTargetKey {
    $head = (& git -C $repoRoot rev-parse HEAD).Trim()
    $status = (& git -C $repoRoot status --porcelain=v1 -- Calyx/Cargo.toml Calyx/Cargo.lock Calyx/crates) -join "`n"
    $diff = & git -C $repoRoot diff --no-ext-diff --binary -- Calyx/Cargo.toml Calyx/Cargo.lock Calyx/crates
    $payload = "$head`n$status`n$($diff -join "`n")"
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $bytes = [System.Text.Encoding]::UTF8.GetBytes($payload)
        return ([BitConverter]::ToString($sha.ComputeHash($bytes))).Replace("-", "").ToLowerInvariant().Substring(0, 12)
    } finally {
        $sha.Dispose()
    }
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
if ($FsvRoot) {
    $runnerArgs.FsvRoot = $FsvRoot
}
if ($TargetDir) {
    $runnerArgs.TargetDir = $TargetDir
} else {
    $runnerArgs.TargetDir = Join-Path $repoRoot ("target\test-calyx\source-" + (Get-SourceTargetKey))
}
if ($NoCapture) {
    $runnerArgs.NoCapture = $true
}
if ($Locked) {
    $runnerArgs.Locked = $true
}

& $runner @runnerArgs
