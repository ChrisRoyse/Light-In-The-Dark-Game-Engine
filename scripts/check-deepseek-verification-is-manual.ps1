[CmdletBinding()]
param(
    [string[]]$Paths,

    [string]$FsvRoot
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$reportRoot = if ($FsvRoot) {
    if ([System.IO.Path]::IsPathRooted($FsvRoot)) { $FsvRoot } else { Join-Path $repoRoot $FsvRoot }
} else {
    Join-Path $repoRoot "target\fsv\deepseek-manual-verification-gate"
}
New-Item -ItemType Directory -Force -Path $reportRoot | Out-Null

$timestamp = Get-Date -Format "yyyyMMdd-HHmmss-fff"
$reportPath = Join-Path $reportRoot ("deepseek-manual-verification-gate-{0}.json" -f $timestamp)
$startedAtUtc = [DateTimeOffset]::UtcNow

function Get-Sha256FileHex {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path
    )

    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $stream = [System.IO.File]::OpenRead($Path)
        try {
            return ([BitConverter]::ToString($sha.ComputeHash($stream))).Replace("-", "").ToLowerInvariant()
        } finally {
            $stream.Dispose()
        }
    } finally {
        $sha.Dispose()
    }
}

function Get-RelativePath {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path
    )

    $full = [System.IO.Path]::GetFullPath($Path)
    $root = if ($repoRoot.EndsWith([System.IO.Path]::DirectorySeparatorChar)) {
        $repoRoot
    } else {
        $repoRoot + [System.IO.Path]::DirectorySeparatorChar
    }
    if ($full.StartsWith($root, [StringComparison]::OrdinalIgnoreCase)) {
        return $full.Substring($root.Length)
    }
    return $full
}

function Resolve-AuditPaths {
    if ($Paths -and $Paths.Count -gt 0) {
        return @($Paths | ForEach-Object {
                $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($_)
            })
    }

    $default = @(
        "scripts\check-format.ps1",
        "scripts\test-calyx.ps1",
        "scripts\test-gameeditor.ps1",
        "scripts\test-rust-package.ps1"
    ) | ForEach-Object { Join-Path $repoRoot $_ }

    $workflowRoot = Join-Path $repoRoot ".github\workflows"
    if (Test-Path -LiteralPath $workflowRoot -PathType Container) {
        $default += @(Get-ChildItem -LiteralPath $workflowRoot -File |
                Where-Object { $_.Extension -in @(".yml", ".yaml") } |
                ForEach-Object { $_.FullName })
    }

    return @($default)
}

$forbiddenPatterns = @(
    [pscustomobject]@{
        pattern = "verify-deepseek-api\.ps1"
        reason = "DeepSeek provider verification is manual-only and must not run from normal test gates."
    },
    [pscustomobject]@{
        pattern = "verify-infisical-secret\.ps1"
        reason = "Infisical source-of-truth verification is manual-only and must not run from normal test gates."
    },
    [pscustomobject]@{
        pattern = "set-infisical-secret-from-env\.ps1"
        reason = "Secret rotation is an explicit operator action and must not run from normal test gates."
    },
    [pscustomobject]@{
        pattern = "\binfisical\s+(login|run|secrets)\b"
        reason = "Normal test gates must not authenticate to or read from Infisical."
    },
    [pscustomobject]@{
        pattern = "api\.deepseek\.com"
        reason = "Normal test gates must not call the DeepSeek provider."
    },
    [pscustomobject]@{
        pattern = "\bGAMEEDITOR_DEEPSEEK_(API_KEY|ROTATION_KEY)\b"
        reason = "Normal test gates must not require DeepSeek secret material."
    }
)

$status = "passed"
$errorCode = $null
$errorMessage = $null
$findings = New-Object System.Collections.ArrayList
$auditedPaths = New-Object System.Collections.ArrayList

try {
    $pathsToAudit = @(Resolve-AuditPaths)
    if ($pathsToAudit.Count -eq 0) {
        throw "DEEPSEEK_MANUAL_GATE_NO_PATHS: no routine test/format paths were available for audit"
    }

    foreach ($path in $pathsToAudit) {
        $resolved = [System.IO.Path]::GetFullPath($path)
        [void]$auditedPaths.Add((Get-RelativePath -Path $resolved))
        if (-not (Test-Path -LiteralPath $resolved -PathType Leaf)) {
            [void]$findings.Add([pscustomobject]@{
                    path = Get-RelativePath -Path $resolved
                    line = 0
                    pattern = "path_missing"
                    reason = "Expected routine test/format entrypoint was missing."
                    text = ""
                })
            continue
        }

        $lines = @(Get-Content -LiteralPath $resolved)
        for ($i = 0; $i -lt $lines.Count; $i++) {
            foreach ($rule in $forbiddenPatterns) {
                if ([regex]::IsMatch([string]$lines[$i], [string]$rule.pattern, [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)) {
                    [void]$findings.Add([pscustomobject]@{
                            path = Get-RelativePath -Path $resolved
                            line = ($i + 1)
                            pattern = $rule.pattern
                            reason = $rule.reason
                            text = ([string]$lines[$i]).Trim()
                        })
                }
            }
        }
    }

    if ($findings.Count -ne 0) {
        $status = "failed"
        $errorCode = "DEEPSEEK_MANUAL_GATE_FORBIDDEN_ROUTINE_WIRING"
        $errorMessage = "DeepSeek/Infisical verification is wired into routine test or format gates."
    }
} catch {
    $status = "failed"
    if (-not $errorCode) {
        if ($_.Exception.Message -match "^(DEEPSEEK_MANUAL_GATE_[A-Z0-9_]+):") {
            $errorCode = $Matches[1]
        } else {
            $errorCode = "DEEPSEEK_MANUAL_GATE_UNHANDLED"
        }
    }
    $errorMessage = [string]$_.Exception.Message
} finally {
    $report = [ordered]@{
        schema_version = 1
        status = $status
        error_code = $errorCode
        error_message = $errorMessage
        audited_paths = @($auditedPaths)
        forbidden_patterns = @($forbiddenPatterns)
        finding_count = $findings.Count
        findings = @($findings)
        report_path = $reportPath
        started_at_utc = $startedAtUtc.ToString("O")
        ended_at_utc = ([DateTimeOffset]::UtcNow).ToString("O")
    }
    $report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $reportPath -Encoding UTF8
    $readback = Get-Content -Raw -LiteralPath $reportPath | ConvertFrom-Json
    $reportSha256 = Get-Sha256FileHex -Path $reportPath
    Write-Host "DEEPSEEK_MANUAL_GATE_REPORT_READBACK path=$reportPath status=$($readback.status) findings=$($readback.finding_count) sha256=$reportSha256"
}

if ($status -ne "passed") {
    throw "$($errorCode): $errorMessage report=$reportPath"
}
