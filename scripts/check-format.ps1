[CmdletBinding()]
param(
    [switch]$Write
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$gameEditorManifest = Join-Path $repoRoot "Cargo.toml"
$calyxManifest = Join-Path $repoRoot "Calyx\Cargo.toml"
$calyxRoot = Split-Path -Parent $calyxManifest

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "FORMAT_GATE_FAILED: cargo was not found on PATH"
}

foreach ($manifest in @($gameEditorManifest, $calyxManifest)) {
    if (-not (Test-Path -LiteralPath $manifest -PathType Leaf)) {
        throw "FORMAT_GATE_FAILED: manifest not found: $manifest"
    }
}

$rustfmtArgs = @()
if (-not $Write) {
    $rustfmtArgs = @("--", "--check")
}

$calyxMetadata = $null
Push-Location -LiteralPath $calyxRoot
try {
    $calyxMetadataJson = & cargo metadata --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) {
        throw "FORMAT_GATE_FAILED: cargo metadata failed for Calyx workspace"
    }
    $calyxMetadata = $calyxMetadataJson | ConvertFrom-Json
} finally {
    Pop-Location
}

$workspacePackageIds = @($calyxMetadata.workspace_members)
$calyxPackages = @(
    $calyxMetadata.packages |
        Where-Object { $workspacePackageIds -contains $_.id } |
        Sort-Object name |
        ForEach-Object { $_.name }
)
if ($calyxPackages.Count -eq 0) {
    throw "FORMAT_GATE_FAILED: no Calyx workspace packages found"
}

$steps = @(
    [PSCustomObject]@{
        Name = "gameeditor-workspace"
        WorkingDirectory = $repoRoot
        Args = @("fmt") + $rustfmtArgs
    }
)

foreach ($package in $calyxPackages) {
    $steps += [PSCustomObject]@{
        Name = "calyx-package:$package"
        WorkingDirectory = $calyxRoot
        Args = @("fmt", "-p", $package) + $rustfmtArgs
    }
}

Write-Host "FORMAT_GATE_SOURCE_OF_TRUTH manifests=$gameEditorManifest,$calyxManifest mode=$(if ($Write) { 'write' } else { 'check' })"

foreach ($step in $steps) {
    $commandLine = "cargo " + ($step.Args -join " ")
    Write-Host "FORMAT_GATE_START step=$($step.Name) cwd=$($step.WorkingDirectory) command=$commandLine"
    Push-Location -LiteralPath $step.WorkingDirectory
    try {
        & cargo @($step.Args)
        $exitCode = $LASTEXITCODE
        if ($exitCode -ne 0) {
            throw "FORMAT_GATE_FAILED: step=$($step.Name) exit_code=$exitCode cwd=$($step.WorkingDirectory) command=$commandLine"
        }
    } finally {
        Pop-Location
    }
    Write-Host "FORMAT_GATE_OK step=$($step.Name)"
}

Write-Host "FORMAT_GATE_OK all_steps=$($steps.Count)"
