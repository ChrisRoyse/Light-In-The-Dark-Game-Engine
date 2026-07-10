#requires -Version 5.1
<#
.SYNOPSIS
    Thin wrapper the scheduled task invokes: runs prune-build-artifacts.ps1 and appends
    its output to a timestamped log. Kept separate so the task action needs no inline
    quoting. Safe to run by hand too.
.PARAMETER LogFile
    Where to append output. Default <repo>\tmp\build-artifact-gc.log.
#>
[CmdletBinding()]
param([string]$LogFile)

$ErrorActionPreference = "Continue"
$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$pruner = Join-Path $PSScriptRoot "prune-build-artifacts.ps1"

if (-not $LogFile) {
    $logDir = Join-Path $repoRoot "tmp"
    New-Item -ItemType Directory -Force -Path $logDir | Out-Null
    $LogFile = Join-Path $logDir "build-artifact-gc.log"
}

$ts = Get-Date -Format o
Add-Content -LiteralPath $LogFile -Value "`n===== $ts ====="
& $pruner *>> $LogFile
