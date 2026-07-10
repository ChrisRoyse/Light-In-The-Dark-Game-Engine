[CmdletBinding()]
param(
    # Fail on clippy warnings (`-D warnings`). This is the intended pre-commit
    # gate behavior. Omit for a non-gating "show me the lint issues" report that
    # still fails on genuine clippy *errors* and on cargo-deny violations.
    [switch]$Deny
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

# Local lint gate (#1492): runs clippy + cargo-deny over both the GameEditor and
# the vendored Calyx workspaces. There is no CI at the GameEditor root — local FSV
# is the gate (#800) — so this is the pre-commit quality gate that check-format.ps1
# does not cover. Fail loud on any missing tool or any gate violation; never skip a
# tool silently.

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$workspaces = @(
    @{ Name = "GameEditor"; Root = $repoRoot },
    @{ Name = "Calyx";      Root = (Join-Path $repoRoot "Calyx") }
)

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "LINT_GATE_FAILED: cargo was not found on PATH"
}
# clippy ships as a rustup component (see rust-toolchain.toml).
& cargo clippy --version *> $null
if ($LASTEXITCODE -ne 0) {
    throw "LINT_GATE_FAILED: cargo-clippy not available. Install with: rustup component add clippy"
}
if (-not (Get-Command cargo-deny -ErrorAction SilentlyContinue)) {
    throw "LINT_GATE_FAILED: cargo-deny not found on PATH. Install with: cargo install --locked cargo-deny"
}

$clippyArgs = @("clippy", "--workspace", "--all-targets", "--locked")
if ($Deny) {
    $clippyArgs += @("--", "-D", "warnings")
}

foreach ($ws in $workspaces) {
    if (-not (Test-Path -LiteralPath (Join-Path $ws.Root "Cargo.toml") -PathType Leaf)) {
        throw "LINT_GATE_FAILED: workspace=$($ws.Name) manifest not found under $($ws.Root)"
    }
    Push-Location -LiteralPath $ws.Root
    try {
        Write-Host "== clippy: $($ws.Name) =="
        & cargo @clippyArgs
        if ($LASTEXITCODE -ne 0) {
            throw "LINT_GATE_FAILED: workspace=$($ws.Name) step=clippy exit_code=$LASTEXITCODE"
        }

        # cargo-deny license policy (#1073) + advisories/bans (deny.toml).
        if (Test-Path -LiteralPath (Join-Path $ws.Root "deny.toml") -PathType Leaf) {
            Write-Host "== cargo-deny: $($ws.Name) =="
            & cargo-deny check
            if ($LASTEXITCODE -ne 0) {
                throw "LINT_GATE_FAILED: workspace=$($ws.Name) step=cargo-deny exit_code=$LASTEXITCODE"
            }
        } else {
            Write-Host "== cargo-deny: $($ws.Name) skipped (no deny.toml) =="
        }
    } finally {
        Pop-Location
    }
}

Write-Host "LINT_GATE_PASSED"
