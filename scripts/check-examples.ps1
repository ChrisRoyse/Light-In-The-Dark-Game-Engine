#requires -Version 5.1
<#
.SYNOPSIS
    Compile-check every example target in the GameEditor workspace.

.DESCRIPTION
    The test gate (test-rust-package.ps1) runs `cargo test --tests`, which deliberately does
    NOT build the ~230 FSV example binaries — that is the single biggest per-gate compile-time
    saving (#1497). Examples therefore need an out-of-band compile check so they cannot silently
    rot. This runs `cargo check --examples` for the crates that own examples. It is a CHECK
    (no codegen/link), so it is fast and never runs the examples.

    Fail-loud: any example that stops compiling makes this exit non-zero with cargo's error.
    Run it before a release, after touching engine/editor public API, or on a schedule.

.PARAMETER Package
    Restrict to one package (e.g. litd-engine). Default: all example-owning packages.

.PARAMETER TargetDir
    Optional shared target dir (reuse a warm tree to make the check fast).

.EXAMPLE
    pwsh -File scripts\check-examples.ps1
.EXAMPLE
    pwsh -File scripts\check-examples.ps1 -Package litd-engine
#>
[CmdletBinding()]
param(
    [string]$Package,
    [string]$TargetDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$manifest = Join-Path $repoRoot "Cargo.toml"

# Packages that actually own example targets (crates/<pkg>/examples/*.rs).
$examplePackages = @("litd-engine", "litd-editor", "litd-game")
if ($Package) { $examplePackages = @($Package) }

$failed = @()
foreach ($pkg in $examplePackages) {
    $exDir = Join-Path $repoRoot "crates\$pkg\examples"
    if (-not (Test-Path -LiteralPath $exDir -PathType Container)) {
        Write-Host "skip $pkg (no examples/ dir)"
        continue
    }
    $count = @(Get-ChildItem -LiteralPath $exDir -Filter *.rs -File -ErrorAction SilentlyContinue).Count
    Write-Host "== cargo check --examples -p $pkg  ($count example files) =="
    $cargoArgs = @("check", "--examples", "--manifest-path", $manifest, "-p", $pkg)
    if ($TargetDir) { $cargoArgs += @("--target-dir", $TargetDir) }
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { $failed += $pkg }
}

if ($failed.Count -gt 0) {
    throw "CHECK_EXAMPLES_FAILED: examples failed to compile in: $($failed -join ', ')"
}
Write-Host "check-examples: all example targets compile."
