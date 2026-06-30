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

$steps = @(
    [PSCustomObject]@{
        Name = "gameeditor-workspace"
        WorkingDirectory = $repoRoot
        Args = @("fmt") + $rustfmtArgs
    },
    [PSCustomObject]@{
        Name = "calyx-workspace"
        WorkingDirectory = $calyxRoot
        Args = @("fmt", "--all") + $rustfmtArgs
    }
)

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
