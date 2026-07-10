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

# Each distinct source state gets its own multi-GB `target\test-gameeditor\source-<hash>`
# build tree for isolation/reproducibility. Cargo never reclaims superseded trees, and on
# a high-churn multi-agent host these accumulate until the disk fills. Bound them here at
# the point of creation: keep the newest N (default 3, override LITD_KEEP_SOURCE_TARGETS)
# plus the tree we are about to build into. Worst case a pruned revision recompiles from
# scratch on its next run — never a correctness issue. Best-effort: a GC hiccup must never
# fail the test gate.
function Invoke-SourceTargetRetention {
    param(
        [Parameter(Mandatory = $true)][string]$Parent,
        [Parameter(Mandatory = $true)][string]$KeepCurrent
    )
    $keep = 3
    $override = $env:LITD_KEEP_SOURCE_TARGETS
    if ($override) {
        $parsed = 0
        if ([int]::TryParse($override, [ref]$parsed) -and $parsed -ge 1) { $keep = $parsed }
    }
    if (-not (Test-Path -LiteralPath $Parent -PathType Container)) { return }
    try {
        $currentFull = try { (Resolve-Path -LiteralPath $KeepCurrent -ErrorAction Stop).Path } catch { $KeepCurrent }
        $others = @(Get-ChildItem -LiteralPath $Parent -Directory -Filter "source-*" -ErrorAction Stop |
            Where-Object { $_.FullName -ine $currentFull } |
            Sort-Object LastWriteTimeUtc -Descending)
        foreach ($d in ($others | Select-Object -Skip ([Math]::Max(0, $keep - 1)))) {
            Remove-Item -LiteralPath $d.FullName -Recurse -Force -ErrorAction Stop
            Write-Host "TEST_GATE_TARGET_GC removed=$($d.FullName)"
        }
    } catch {
        Write-Warning "source-target retention skipped for ${Parent}: $($_.Exception.Message)"
    }
}

function Get-SourceTargetKey {
    # Key ONLY on inputs that change the DEPENDENCY graph — every Cargo.toml, both lock
    # files, and the toolchain. First-party .rs edits deliberately do NOT change the key,
    # so all source revisions that share a dependency set reuse ONE warm target tree and
    # Cargo's own fingerprinting rebuilds just the changed first-party crates — instead of
    # the previous behavior, where any .rs edit rotated to a fresh empty tree and cold-built
    # wgpu + the 40+ Calyx path crates (all at opt-level=3) from scratch. Correctness is
    # Cargo's fingerprinting; there is never a concurrent writer because the gate takes a
    # machine-wide mutex before building into this tree (#1498).
    $manifestFiles = New-Object System.Collections.Generic.List[string]
    foreach ($rel in @("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "Calyx\Cargo.toml", "Calyx\Cargo.lock")) {
        $p = Join-Path $repoRoot $rel
        if (Test-Path -LiteralPath $p -PathType Leaf) { $manifestFiles.Add($p) }
    }
    foreach ($cratesDir in @((Join-Path $repoRoot "crates"), (Join-Path $repoRoot "Calyx\crates"))) {
        if (Test-Path -LiteralPath $cratesDir -PathType Container) {
            foreach ($crate in (Get-ChildItem -LiteralPath $cratesDir -Directory -ErrorAction SilentlyContinue)) {
                $cm = Join-Path $crate.FullName "Cargo.toml"
                if (Test-Path -LiteralPath $cm -PathType Leaf) { $manifestFiles.Add($cm) }
            }
        }
    }
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $entries = foreach ($f in ($manifestFiles | Sort-Object)) {
            $fileHash = [BitConverter]::ToString($sha.ComputeHash([System.IO.File]::ReadAllBytes($f))).Replace("-", "")
            $rel = $f.Substring($repoRoot.Length).TrimStart('\')
            "$rel=$fileHash"
        }
        $payload = [System.Text.Encoding]::UTF8.GetBytes(($entries -join "`n"))
        return ([BitConverter]::ToString($sha.ComputeHash($payload))).Replace("-", "").ToLowerInvariant().Substring(0, 12)
    } finally {
        $sha.Dispose()
    }
}

$effectiveTargetDir = if ($TargetDir) {
    $TargetDir
} else {
    $sourceTargetParent = Join-Path $repoRoot "target\test-gameeditor"
    $chosen = Join-Path $sourceTargetParent ("source-" + (Get-SourceTargetKey))
    Invoke-SourceTargetRetention -Parent $sourceTargetParent -KeepCurrent $chosen
    $chosen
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
