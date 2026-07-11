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

# Env-contract drift gate (#1492 item 4): every production env var read in crates/*/src must be
# in docs/env-vars.md. Runs first — it needs no toolchain, so the contract is checked even on a
# host without clippy/cargo-deny installed.
Write-Host "== env-vars doc coverage =="
& (Join-Path $PSScriptRoot "check-env-vars.ps1")
if ($LASTEXITCODE -ne 0) {
    throw "LINT_GATE_FAILED: step=check-env-vars exit_code=$LASTEXITCODE"
}

# Each workspace is gated by cargo-deny. A workspace either ships its own in-tree
# deny.toml (GameEditor root) OR is covered by an external policy file kept in tracked
# scripts/ (Calyx — a vendored snapshot where an in-tree deny.toml would be clobbered on
# re-vendor, #1517). There is NO third case: a workspace with neither fails loud below,
# never a silent skip.
$workspaces = @(
    @{ Name = "GameEditor"; Root = $repoRoot;                     DenyConfig = $null },
    @{ Name = "Calyx";      Root = (Join-Path $repoRoot "Calyx"); DenyConfig = (Join-Path $PSScriptRoot "calyx-deny.toml") }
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

        # cargo-deny license policy (#1073) + advisories/bans. Every workspace is gated:
        # an in-tree deny.toml if present, else an external policy from scripts/, else
        # fail loud. Never skip cargo-deny silently for a whole workspace (#1517).
        $inTreeDeny = Join-Path $ws.Root "deny.toml"
        if (Test-Path -LiteralPath $inTreeDeny -PathType Leaf) {
            Write-Host "== cargo-deny: $($ws.Name) (in-tree deny.toml) =="
            & cargo-deny check
            if ($LASTEXITCODE -ne 0) {
                throw "LINT_GATE_FAILED: workspace=$($ws.Name) step=cargo-deny exit_code=$LASTEXITCODE"
            }
        } elseif ($ws.DenyConfig) {
            if (-not (Test-Path -LiteralPath $ws.DenyConfig -PathType Leaf)) {
                throw "LINT_GATE_FAILED: workspace=$($ws.Name) mapped cargo-deny policy not found at $($ws.DenyConfig)"
            }
            $wsManifest = Join-Path $ws.Root "Cargo.toml"
            Write-Host "== cargo-deny: $($ws.Name) (external policy $($ws.DenyConfig)) =="
            & cargo-deny --manifest-path $wsManifest --config $ws.DenyConfig check
            if ($LASTEXITCODE -ne 0) {
                throw "LINT_GATE_FAILED: workspace=$($ws.Name) step=cargo-deny exit_code=$LASTEXITCODE"
            }
        } else {
            throw "LINT_GATE_FAILED: workspace=$($ws.Name) has no in-tree deny.toml and no mapped policy file. Add scripts/$($ws.Name.ToLower())-deny.toml and wire it into `$workspaces. Refusing to skip cargo-deny silently (#1517)."
        }
    } finally {
        Pop-Location
    }
}

Write-Host "LINT_GATE_PASSED"
