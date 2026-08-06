<#
.SYNOPSIS
    Runs only the small default-feature unit-test surface for staged commits.

.DESCRIPTION
    Commit-time tests must not compile the editor/engine full-tests graph or any
    integration target. The exhaustive edge-case suites remain available through
    the explicit pre-push -FullTests path.

    The package list is intentionally explicit: it is the source-of-truth list of
    packages that currently carry default-feature unit tests. A package whose tests
    are gated behind full-tests is not allowed onto this hot path by accident.
#>
[CmdletBinding()]
param(
    [string]$TargetDir = "target\fsv\test-gameeditor\cargo-target",
    [int]$TestTimeoutSeconds = 300
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
Set-Location -LiteralPath $repoRoot

# Heavy Cargo work must pass disk admission first. This never disables incremental
# compilation and does not reclaim the persistent target cache.
. (Join-Path $PSScriptRoot "agent-build-env.ps1")

$defaultUnitPackages = @(
    Get-Content -LiteralPath (Join-Path $PSScriptRoot "default-unit-test-packages.txt") |
        ForEach-Object { $_.Trim() } |
        Where-Object { $_ -and -not $_.StartsWith("#") }
)

$staged = @(
    git diff --cached --name-only --diff-filter=ACMR --
)
if ($LASTEXITCODE -ne 0) {
    throw "UNIT_COMMIT_GATE_FAILED: could not read the staged change set"
}

if ($staged.Count -eq 0) {
    Write-Host "UNIT_COMMIT_GATE_OK mode=skipped reason=no-staged-files"
    exit 0
}

$rustRelevant = @($staged | Where-Object {
    $_ -match '^(crates/[^/]+/.*\.rs|Cargo\.toml|Cargo\.lock|Calyx/.*\.rs)$'
})
if ($rustRelevant.Count -eq 0) {
    Write-Host "UNIT_COMMIT_GATE_OK mode=skipped reason=no-rust-inputs"
    exit 0
}

$runAll = @($staged | Where-Object { $_ -match '^(Cargo\.toml|Cargo\.lock|Calyx/)' }).Count -gt 0
$packages = if ($runAll) {
    $defaultUnitPackages
} else {
    @($defaultUnitPackages | Where-Object {
        $name = [regex]::Escape($_)
        @($rustRelevant | Where-Object { $_ -match "^crates/$name/" }).Count -gt 0
    })
}
$packages = @($packages)

if ($packages.Count -eq 0) {
    Write-Host "UNIT_COMMIT_GATE_OK mode=skipped reason=no-default-unit-test-package"
    exit 0
}

$resolvedTarget = [System.IO.Path]::GetFullPath((Join-Path $repoRoot $TargetDir))
$repoTargetRoot = [System.IO.Path]::GetFullPath((Join-Path $repoRoot "target"))
if (-not $resolvedTarget.StartsWith($repoTargetRoot + [System.IO.Path]::DirectorySeparatorChar, [System.StringComparison]::OrdinalIgnoreCase)) {
    throw "UNIT_COMMIT_GATE_FAILED: target directory is outside repo target root: $resolvedTarget"
}
New-Item -ItemType Directory -Force -Path $resolvedTarget | Out-Null

$cargo = (Get-Command cargo -ErrorAction Stop).Source
foreach ($package in $packages) {
    $arguments = @(
        "test", "--locked", "--lib", "--package", $package,
        "--manifest-path", (Join-Path $repoRoot "Cargo.toml"),
        "--target-dir", $resolvedTarget,
        "--", "--test-threads=8"
    )
    Write-Host "UNIT_COMMIT_GATE_START package=$package command=cargo $($arguments -join ' ') timeout_seconds=$TestTimeoutSeconds"
    $process = Start-Process -FilePath $cargo -ArgumentList $arguments -WorkingDirectory $repoRoot -NoNewWindow -PassThru
    if (-not $process.WaitForExit([int]([Math]::Min([long]$TestTimeoutSeconds * 1000, [int]::MaxValue)))) {
        & taskkill.exe /PID $process.Id /T /F 2>$null | Out-Null
        throw "UNIT_COMMIT_GATE_FAILED: package=$package timeout_seconds=$TestTimeoutSeconds"
    }
    if ($process.ExitCode -ne 0) {
        throw "UNIT_COMMIT_GATE_FAILED: package=$package exit_code=$($process.ExitCode)"
    }
    Write-Host "UNIT_COMMIT_GATE_OK package=$package"
}

Write-Host "UNIT_COMMIT_GATE_OK packages=$($packages -join ',') mode=default-unit-tests"
