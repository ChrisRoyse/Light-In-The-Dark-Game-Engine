#requires -Version 5.1
<#
.SYNOPSIS
    Register (or remove) a Windows Scheduled Task that runs prune-build-artifacts.ps1
    on a schedule, so this repo's Cargo target dirs can never silently fill the disk again.

.DESCRIPTION
    The Linux build host bounds its target dir from cron (Calyx/scripts/target-gc.sh).
    Windows dev/agent hosts had no equivalent, which is how C:\code grew past 1 TB. This
    installs the missing scheduled job. It runs in the current user's context (no admin
    required) whenever the machine is on, catching up if a run was missed.

    Output is appended to <repo>\tmp\build-artifact-gc.log.

.PARAMETER Time
    Daily run time, HH:mm (24h). Default 03:30.

.PARAMETER TaskName
    Scheduled task name. Default "LITD-GameEditor-BuildArtifactGC".

.PARAMETER Uninstall
    Remove the scheduled task instead of creating it.

.EXAMPLE
    pwsh -File scripts\install-build-artifact-gc-task.ps1
.EXAMPLE
    pwsh -File scripts\install-build-artifact-gc-task.ps1 -Time 02:00
.EXAMPLE
    pwsh -File scripts\install-build-artifact-gc-task.ps1 -Uninstall
#>
[CmdletBinding()]
param(
    [string]$Time = "03:30",
    [string]$TaskName = "LITD-GameEditor-BuildArtifactGC",
    [switch]$Uninstall
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

# Legacy ghost tasks this one supersedes. CalyxTargetGC (issue #1555) pointed at an untracked
# script (~\.calyx-maint\target-gc.ps1) that did not exist on this machine, so it failed every
# day with 0xFFFD0000 while its job -- bounding Calyx\target -- was already done by
# prune-build-artifacts.ps1 (which treats Calyx\target as a first-class workspace root). We
# unregister it here so re-installing on any host eliminates the ghost and leaves ONE working GC.
$legacyGhostTasks = @("CalyxTargetGC")
function Remove-LegacyGhostTasks {
    foreach ($ghost in $legacyGhostTasks) {
        if (Get-ScheduledTask -TaskName $ghost -ErrorAction SilentlyContinue) {
            Unregister-ScheduledTask -TaskName $ghost -Confirm:$false
            Write-Host "Removed redundant legacy ghost task '$ghost' (#1555; its job is done by prune-build-artifacts.ps1)."
        }
    }
}

if ($Uninstall) {
    if (Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue) {
        Unregister-ScheduledTask -TaskName $TaskName -Confirm:$false
        Write-Host "Removed scheduled task '$TaskName'."
    } else {
        Write-Host "No scheduled task named '$TaskName'."
    }
    return
}

Remove-LegacyGhostTasks

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$wrapper = Join-Path $PSScriptRoot "run-build-artifact-gc.ps1"
if (-not (Test-Path -LiteralPath $wrapper)) { throw "wrapper not found: $wrapper" }

$logDir = Join-Path $repoRoot "tmp"
New-Item -ItemType Directory -Force -Path $logDir | Out-Null
$logFile = Join-Path $logDir "build-artifact-gc.log"

# Prefer PowerShell 7 (pwsh); fall back to Windows PowerShell.
$engine = (Get-Command pwsh -ErrorAction SilentlyContinue)
$engineExe = if ($engine) { $engine.Source } else { (Get-Command powershell).Source }

if ($Time -notmatch '^\d{2}:\d{2}$') { throw "Time must be HH:mm, got '$Time'" }

$action = New-ScheduledTaskAction -Execute $engineExe `
    -Argument "-NoProfile -ExecutionPolicy Bypass -File `"$wrapper`""

$trigger = New-ScheduledTaskTrigger -Daily -At $Time

$principal = New-ScheduledTaskPrincipal -UserId "$env:USERDOMAIN\$env:USERNAME" -LogonType Interactive -RunLevel Limited

$settings = New-ScheduledTaskSettingsSet `
    -StartWhenAvailable `
    -DontStopOnIdleEnd `
    -AllowStartIfOnBatteries `
    -DontStopIfGoingOnBatteries `
    -ExecutionTimeLimit (New-TimeSpan -Hours 2) `
    -MultipleInstances IgnoreNew

Register-ScheduledTask -TaskName $TaskName `
    -Action $action -Trigger $trigger -Principal $principal -Settings $settings `
    -Description "Bounds this repo's Cargo build artifacts (prune-build-artifacts.ps1). Prevents target\ dirs from filling the disk on this high-churn build host." `
    -Force | Out-Null

Write-Host "Registered scheduled task '$TaskName':"
Write-Host "  runs daily at $Time as $env:USERDOMAIN\$env:USERNAME (catches up if missed)"
Write-Host "  engine : $engineExe"
Write-Host "  wrapper: $wrapper"
Write-Host "  log    : $logFile"
Write-Host ""
Write-Host "Run now with:  Start-ScheduledTask -TaskName '$TaskName'"
Write-Host "Remove with :  pwsh -File scripts\install-build-artifact-gc-task.ps1 -Uninstall"
