[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateNotNullOrEmpty()]
    [string]$ManifestPath,

    [Parameter(Mandatory = $true)]
    [ValidateNotNullOrEmpty()]
    [string]$Package,

    [string]$TestFilter,

    [string]$FsvRoot,

    [string]$TargetDir,

    [switch]$NoCapture,

    [int]$LockTimeoutSeconds = 600
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$manifest = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($ManifestPath)
$targetDir = if ($TargetDir) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($TargetDir)
} else {
    $null
}

$reportRoot = if ($FsvRoot) {
    $resolved = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($FsvRoot)
    New-Item -ItemType Directory -Force -Path $resolved | Out-Null
    $resolved
} else {
    $defaultRoot = Join-Path $repoRoot "target\fsv\test-rust-package"
    New-Item -ItemType Directory -Force -Path $defaultRoot | Out-Null
    $defaultRoot
}

$reportPackage = $Package -replace "[^A-Za-z0-9_.-]", "_"
$reportPath = Join-Path $reportRoot ("test-rust-package-{0}-{1}.json" -f $reportPackage, (Get-Date -Format "yyyyMMdd-HHmmss-fff"))
$oldFsvRoot = $env:CALYX_FSV_ROOT
$env:CALYX_FSV_ROOT = $reportRoot

$mutexName = "Local\LightInTheDarkGameEditorCargoTestGate"
$mutex = New-Object System.Threading.Mutex($false, $mutexName)
$lockStopwatch = [System.Diagnostics.Stopwatch]::new()
$acquired = $false
$testStopwatch = [System.Diagnostics.Stopwatch]::new()
$exitCode = $null
$reportWritten = $false
$errorCode = $null
$startedAtUtc = [DateTimeOffset]::UtcNow
$commandArgs = @("test", "--manifest-path", $manifest, "-p", $Package)
if ($targetDir) {
    $commandArgs += @("--target-dir", $targetDir)
}
if ($TestFilter) {
    $commandArgs += $TestFilter
}
if ($NoCapture) {
    $commandArgs += @("--", "--nocapture")
}

function Write-TestGateReport {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Status,

        [AllowNull()]
        [object]$ExitCode,

        [AllowNull()]
        [string]$ErrorCode,

        [AllowNull()]
        [string]$ErrorMessage
    )

    $report = [ordered]@{
        package = $Package
        test_filter = if ($TestFilter) { $TestFilter } else { $null }
        command = "cargo " + ($commandArgs -join " ")
        cargo_args = $commandArgs
        status = $Status
        exit_code = $ExitCode
        error_code = $ErrorCode
        error_message = $ErrorMessage
        lock_name = $mutexName
        lock_wait_ms = $lockStopwatch.ElapsedMilliseconds
        elapsed_ms = $testStopwatch.ElapsedMilliseconds
        fsv_root = $reportRoot
        manifest = $manifest
        target_dir = $targetDir
        started_at_utc = $startedAtUtc.ToString("O")
        ended_at_utc = ([DateTimeOffset]::UtcNow).ToString("O")
    }
    $report | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $reportPath -Encoding UTF8
    $readback = Get-Content -Raw -LiteralPath $reportPath | ConvertFrom-Json
    Write-Host "TEST_GATE_REPORT_READBACK path=$reportPath status=$($readback.status) exit_code=$($readback.exit_code) error_code=$($readback.error_code) elapsed_ms=$($readback.elapsed_ms)"
    $script:reportWritten = $true
}

try {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        $errorCode = "TEST_GATE_CARGO_NOT_FOUND"
        throw "$($errorCode): cargo was not found on PATH"
    }
    if (-not (Test-Path -LiteralPath $manifest -PathType Leaf)) {
        $errorCode = "TEST_GATE_MANIFEST_NOT_FOUND"
        throw "$($errorCode): manifest not found: $manifest"
    }
    if ($LockTimeoutSeconds -lt 1) {
        $errorCode = "TEST_GATE_INVALID_LOCK_TIMEOUT"
        throw "$($errorCode): LockTimeoutSeconds must be >= 1"
    }

    $lockStopwatch.Start()
    try {
        $acquired = $mutex.WaitOne([TimeSpan]::FromSeconds($LockTimeoutSeconds))
    } catch [System.Threading.AbandonedMutexException] {
        $acquired = $true
        $errorCode = "TEST_GATE_ABANDONED_MUTEX"
        throw "$($errorCode): previous process abandoned $mutexName; refusing to run against potentially inconsistent Cargo artifacts"
    }
    $lockStopwatch.Stop()
    if (-not $acquired) {
        $errorCode = "TEST_GATE_LOCK_TIMEOUT"
        throw "$($errorCode): waited ${LockTimeoutSeconds}s for $mutexName"
    }

    Write-Host "TEST_GATE_LOCK_ACQUIRED name=$mutexName wait_ms=$($lockStopwatch.ElapsedMilliseconds)"
    Write-Host "TEST_GATE_START cwd=$repoRoot command=cargo $($commandArgs -join ' ')"
    Push-Location -LiteralPath $repoRoot
    try {
        $testStopwatch.Start()
        & cargo @commandArgs
        $exitCode = $LASTEXITCODE
        $testStopwatch.Stop()
    } catch {
        if ($testStopwatch.IsRunning) {
            $testStopwatch.Stop()
        }
        $errorCode = "TEST_GATE_CARGO_LAUNCH_FAILED"
        throw "$($errorCode): $($_.Exception.Message)"
    } finally {
        Pop-Location
    }

    if ($exitCode -ne 0) {
        $errorCode = "TEST_GATE_CARGO_FAILED"
        Write-TestGateReport -Status "failed" -ExitCode $exitCode -ErrorCode $errorCode -ErrorMessage "cargo exited with $exitCode"
        throw "TEST_GATE_FAILED: exit_code=$exitCode report=$reportPath"
    }
    Write-TestGateReport -Status "passed" -ExitCode $exitCode -ErrorCode $null -ErrorMessage $null
    Write-Host "TEST_GATE_OK report=$reportPath"
} catch {
    if (-not $reportWritten) {
        if (-not $errorCode) {
            $errorCode = "TEST_GATE_UNHANDLED_ERROR"
        }
        Write-TestGateReport -Status "failed" -ExitCode $exitCode -ErrorCode $errorCode -ErrorMessage $_.Exception.Message
    }
    throw
} finally {
    if ($lockStopwatch.IsRunning) {
        $lockStopwatch.Stop()
    }
    if ($acquired) {
        $mutex.ReleaseMutex()
        Write-Host "TEST_GATE_LOCK_RELEASED name=$mutexName"
    }
    $mutex.Dispose()
    if ($null -eq $oldFsvRoot) {
        Remove-Item Env:\CALYX_FSV_ROOT -ErrorAction SilentlyContinue
    } else {
        $env:CALYX_FSV_ROOT = $oldFsvRoot
    }
}
