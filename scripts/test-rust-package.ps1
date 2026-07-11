[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateNotNullOrEmpty()]
    [string]$ManifestPath,

    [Parameter(Mandatory = $true)]
    [ValidateNotNullOrEmpty()]
    [string]$Package,

    [string]$TestFilter,

    [string[]]$Examples,

    [string[]]$Features,

    [string]$FsvRoot,

    [string]$TargetDir,

    [switch]$NoCapture,

    [switch]$Locked,

    [int]$LockTimeoutSeconds = 600,

    [int]$TestTimeoutSeconds = 900
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "TestRustPackageJob.ps1")
. (Join-Path $PSScriptRoot "LitdOwnedTarget.ps1")
. (Join-Path $PSScriptRoot "TestRustPackageOutput.ps1")

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$manifest = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($ManifestPath)
$targetDir = if ($TargetDir) {
    Resolve-LitdOwnedTargetPath -RepoRoot $repoRoot -TargetDir $TargetDir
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
if ($targetDir) {
    Assert-LitdTargetDoesNotContainPath `
        -TargetDir $targetDir `
        -ProtectedPath $reportRoot `
        -Label "test report root"
}

$reportPackage = $Package -replace "[^A-Za-z0-9_.-]", "_"
$timestamp = Get-Date -Format "yyyyMMdd-HHmmss-fff"
$reportPath = Join-Path $reportRoot ("test-rust-package-{0}-{1}.json" -f $reportPackage, $timestamp)
$stdoutPath = Join-Path $reportRoot ("test-rust-package-{0}-{1}.stdout.log" -f $reportPackage, $timestamp)
$stderrPath = Join-Path $reportRoot ("test-rust-package-{0}-{1}.stderr.log" -f $reportPackage, $timestamp)
$processMatchNeedle = if ($targetDir) { $targetDir } else { $repoRoot }
$oldFsvRoot = $env:CALYX_FSV_ROOT
$env:CALYX_FSV_ROOT = $reportRoot

# The gate mutex exists to stop two cargo builds from corrupting a SHARED target tree.
# Scope it to the target dir, not the whole machine: each gate builds into its own STABLE,
# reused warm cache (test-calyx/test-gameeditor pass target\fsv\test-*\cargo-target), so two
# gates that build into DIFFERENT trees cannot conflict and are free to run concurrently —
# only gates sharing a tree serialize on that tree's mutex. A single machine-wide lock turned
# every agent's gate into one serial queue even when their trees were independent (#1499).
# Runs with no explicit target dir fall back to the repo root, preserving the old whole-repo
# serialization for that case.
$gateScope = if ($targetDir) { $targetDir } else { $repoRoot }
$scopeSha = [System.Security.Cryptography.SHA256]::Create()
try {
    $scopeHash = ([BitConverter]::ToString($scopeSha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($gateScope.ToLowerInvariant())))).Replace("-", "").Substring(0, 16)
} finally {
    $scopeSha.Dispose()
}
$mutexName = "Local\LitdGameEditorCargoTestGate-$scopeHash"
$mutex = New-Object System.Threading.Mutex($false, $mutexName)
$lockStopwatch = [System.Diagnostics.Stopwatch]::new()
$acquired = $false
$testStopwatch = [System.Diagnostics.Stopwatch]::new()
$exitCode = $null
$reportWritten = $false
$errorCode = $null
$timedOut = $false
$processId = $null
$processTreeBeforeStop = @()
$processTreeAfterStop = @()
$processStopErrors = @()
$knownProcessIds = New-Object "System.Collections.Generic.HashSet[int]"
$jobHandle = [IntPtr]::Zero
$startedAtUtc = [DateTimeOffset]::UtcNow
$targetCache = $null
$targetCacheError = $null
$testExecutionCount = $null
$commandArgs = @("test")
if ($Locked) {
    $commandArgs += "--locked"
}
if ($Examples -and $Examples.Count -gt 0) {
    foreach ($example in $Examples) { $commandArgs += @("--example", $example) }
} else {
    # Normal gates exclude examples; the explicit example gate supplies harnessless mains.
    $commandArgs += "--tests"
}
$commandArgs += @("--manifest-path", $manifest, "-p", $Package)
if ($Features -and $Features.Count -gt 0) {
    $commandArgs += @("--features", ($Features -join ","))
}
if ($targetDir) {
    $commandArgs += @("--target-dir", $targetDir)
}
if ($TestFilter) {
    $commandArgs += $TestFilter
}
if ($NoCapture) {
    $commandArgs += @("--", "--nocapture")
}

function ConvertTo-CommandLineArgument {
    param(
        [AllowNull()]
        [string]$Value
    )

    if ($null -eq $Value) {
        return '""'
    }
    if ($Value -notmatch '[\s"]') {
        return $Value
    }
    return '"' + $Value.Replace('\', '\\').Replace('"', '\"') + '"'
}

function Get-LogTail {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path,

        [int]$LineCount = 80
    )

    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        return $null
    }
    $content = Get-Content -LiteralPath $Path -Tail $LineCount -ErrorAction Stop
    if ($null -eq $content) {
        return ""
    }
    return (($content | Out-String).TrimEnd())
}

function Get-ProcessSnapshot {
    $items = @(Get-CimInstance Win32_Process | ForEach-Object {
            [pscustomobject]@{
                process_id = [int]$_.ProcessId
                parent_process_id = [int]$_.ParentProcessId
                name = [string]$_.Name
                command_line = if ($null -eq $_.CommandLine) { $null } else { [string]$_.CommandLine }
            }
        })
    return $items
}

function Test-ProcessMatchesTestGate {
    param(
        [Parameter(Mandatory = $true)]
        [object]$Process
    )

    if ($null -eq $Process.command_line) {
        return $false
    }
    return $Process.command_line.Contains($processMatchNeedle)
}

function Get-TrackedProcessTree {
    param(
        [int[]]$RootIds,

        [Parameter(Mandatory = $true)]
        [System.Collections.Generic.HashSet[int]]$KnownIds
    )

    $all = @(Get-ProcessSnapshot)
    $byId = @{}
    $byParent = @{}
    foreach ($item in $all) {
        $byId[$item.process_id] = $item
        if (-not $byParent.ContainsKey($item.parent_process_id)) {
            $byParent[$item.parent_process_id] = New-Object System.Collections.ArrayList
        }
        [void]$byParent[$item.parent_process_id].Add($item)
    }

    $rootIdSet = New-Object "System.Collections.Generic.HashSet[int]"
    $seedIds = New-Object "System.Collections.Generic.HashSet[int]"
    foreach ($rootId in @($RootIds)) {
        if ($null -ne $rootId) {
            [void]$rootIdSet.Add([int]$rootId)
            [void]$seedIds.Add([int]$rootId)
        }
    }
    foreach ($knownId in $KnownIds) {
        [void]$seedIds.Add([int]$knownId)
    }

    $queue = New-Object "System.Collections.Generic.Queue[object]"
    $queuedParents = New-Object "System.Collections.Generic.HashSet[int]"
    foreach ($seedId in $seedIds) {
        if ($byId.ContainsKey($seedId)) {
            $seed = $byId[$seedId]
            if ($rootIdSet.Contains([int]$seedId) -or (Test-ProcessMatchesTestGate -Process $seed)) {
                $queue.Enqueue([pscustomobject]@{ item = $seed; depth = 0 })
            }
        } elseif ($byParent.ContainsKey($seedId)) {
            foreach ($child in @($byParent[$seedId])) {
                if (Test-ProcessMatchesTestGate -Process $child) {
                    $queue.Enqueue([pscustomobject]@{ item = $child; depth = 1 })
                }
            }
            [void]$queuedParents.Add([int]$seedId)
        }
    }

    $seen = New-Object "System.Collections.Generic.HashSet[int]"
    $result = New-Object System.Collections.ArrayList
    while ($queue.Count -gt 0) {
        $entry = $queue.Dequeue()
        $item = $entry.item
        if (-not $seen.Add([int]$item.process_id)) {
            continue
        }
        [void]$result.Add([pscustomobject]@{
                process_id = [int]$item.process_id
                parent_process_id = [int]$item.parent_process_id
                depth = [int]$entry.depth
                name = $item.name
                command_line = $item.command_line
            })

        if ($byParent.ContainsKey($item.process_id)) {
            foreach ($child in @($byParent[$item.process_id])) {
                if ((Test-ProcessMatchesTestGate -Process $child) -or $queuedParents.Contains([int]$item.process_id)) {
                    $queue.Enqueue([pscustomobject]@{ item = $child; depth = ([int]$entry.depth + 1) })
                }
            }
        }
    }

    return @($result | Sort-Object depth, process_id)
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
        examples = @($Examples)
        test_execution_count = $testExecutionCount
        features = @($Features)
        command = "cargo " + ($commandArgs -join " ")
        cargo_args = $commandArgs
        status = $Status
        exit_code = $ExitCode
        error_code = $ErrorCode
        error_message = $ErrorMessage
        timed_out = $timedOut
        locked = [bool]$Locked
        process_id = $processId
        test_timeout_seconds = $TestTimeoutSeconds
        lock_name = $mutexName
        lock_wait_ms = $lockStopwatch.ElapsedMilliseconds
        elapsed_ms = $testStopwatch.ElapsedMilliseconds
        fsv_root = $reportRoot
        manifest = $manifest
        target_dir = $targetDir
        stdout_path = $stdoutPath
        stderr_path = $stderrPath
        stdout_tail = Get-LogTail -Path $stdoutPath
        stderr_tail = Get-LogTail -Path $stderrPath
        process_tree_before_stop = @($processTreeBeforeStop)
        process_tree_after_stop = @($processTreeAfterStop)
        process_stop_errors = @($processStopErrors)
        runtime_environment = [ordered]@{
            calyx_home = $env:CALYX_HOME
            ort_dylib_path = $env:ORT_DYLIB_PATH
            ort_dylib_sha256 = if ($env:ORT_DYLIB_PATH -and (Test-Path -LiteralPath $env:ORT_DYLIB_PATH -PathType Leaf)) {
                (Get-FileHash -LiteralPath $env:ORT_DYLIB_PATH -Algorithm SHA256).Hash.ToLowerInvariant()
            } else {
                $null
            }
        }
        target_cache = $targetCache
        target_cache_error = $targetCacheError
        started_at_utc = $startedAtUtc.ToString("O")
        ended_at_utc = ([DateTimeOffset]::UtcNow).ToString("O")
    }
    $report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $reportPath -Encoding UTF8
    $readback = Get-Content -Raw -LiteralPath $reportPath | ConvertFrom-Json
    Write-Host "TEST_GATE_REPORT_READBACK path=$reportPath status=$($readback.status) exit_code=$($readback.exit_code) error_code=$($readback.error_code) timed_out=$($readback.timed_out) elapsed_ms=$($readback.elapsed_ms)"
    $script:reportWritten = $true
}

function Update-TestGateCacheReport {
    $report = Get-Content -Raw -LiteralPath $reportPath | ConvertFrom-Json
    $report.target_cache = $targetCache
    $report.target_cache_error = $targetCacheError
    $report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $reportPath -Encoding UTF8
    $readback = Get-Content -Raw -LiteralPath $reportPath | ConvertFrom-Json
    Write-Host "TEST_GATE_TARGET_CACHE_READBACK path=$($readback.target_cache.path) existed=$($readback.target_cache.existed) retained=$($readback.target_cache.retained) removed=$($readback.target_cache.removed) exists_after=$($readback.target_cache.exists_after)"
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
    if ($Examples -and $Examples.Count -gt 0 -and $TestFilter) {
        $errorCode = "TEST_GATE_INVALID_TARGET_SELECTION"
        throw "$($errorCode): Examples and TestFilter cannot be combined"
    }
    if ($LockTimeoutSeconds -lt 1) {
        $errorCode = "TEST_GATE_INVALID_LOCK_TIMEOUT"
        throw "$($errorCode): LockTimeoutSeconds must be >= 1"
    }
    if ($TestTimeoutSeconds -lt 1) {
        $errorCode = "TEST_GATE_INVALID_TEST_TIMEOUT"
        throw "$($errorCode): TestTimeoutSeconds must be >= 1"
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

    $argumentLine = (($commandArgs | ForEach-Object { ConvertTo-CommandLineArgument -Value $_ }) -join " ")
    Write-Host "TEST_GATE_LOCK_ACQUIRED name=$mutexName wait_ms=$($lockStopwatch.ElapsedMilliseconds)"
    Write-Host "TEST_GATE_START cwd=$repoRoot command=cargo $($commandArgs -join ' ') timeout_seconds=$TestTimeoutSeconds"
    Write-Host "TEST_GATE_LOGS stdout=$stdoutPath stderr=$stderrPath"

    try {
        $jobHandle = New-KillOnCloseJob
        $testStopwatch.Start()
        $process = Start-Process `
            -FilePath "cargo" `
            -ArgumentList $argumentLine `
            -WorkingDirectory $repoRoot `
            -RedirectStandardOutput $stdoutPath `
            -RedirectStandardError $stderrPath `
            -WindowStyle Hidden `
            -PassThru
        $processId = [int]$process.Id
        [void]$knownProcessIds.Add($processId)
        # Assign cargo to the job immediately. cargo parses args and reads Cargo.toml before it
        # ever spawns rustc, so the assignment lands before any child exists; every child
        # thereafter is born inside the job and cannot escape it.
        if (-not [LitdGate.JobNative]::AssignProcessToJobObject($jobHandle, $process.Handle)) {
            $errorCode = "TEST_GATE_JOB_ASSIGN_FAILED"
            throw "$($errorCode): AssignProcessToJobObject win32=$([Runtime.InteropServices.Marshal]::GetLastWin32Error())"
        }
        Write-Host "TEST_GATE_PROCESS_STARTED pid=$processId job=assigned"
    } catch {
        if ($testStopwatch.IsRunning) {
            $testStopwatch.Stop()
        }
        if (-not $errorCode) { $errorCode = "TEST_GATE_CARGO_LAUNCH_FAILED" }
        throw "$($errorCode): $($_.Exception.Message)"
    }

    # Single blocking wait — no polling. WaitForExit returns false on timeout.
    $completed = $process.WaitForExit([int]([Math]::Min([long]$TestTimeoutSeconds * 1000, [int]::MaxValue)))
    if (-not $completed) {
        $timedOut = $true
        $errorCode = "TEST_GATE_CARGO_TIMEOUT"
        # One-shot snapshot of the surviving tree for the report, THEN kill the whole job atomically.
        $processTreeBeforeStop = @(Get-TrackedProcessTree -RootIds @($processId) -KnownIds $knownProcessIds)
        if (-not [LitdGate.JobNative]::TerminateJobObject($jobHandle, 1)) {
            $processStopErrors = @([pscustomobject]@{ error = "TerminateJobObject win32=$([Runtime.InteropServices.Marshal]::GetLastWin32Error())" })
        }
        $process.WaitForExit(5000) | Out-Null
        Start-Sleep -Milliseconds 500
        $processTreeAfterStop = @(Get-TrackedProcessTree -RootIds @($processId) -KnownIds $knownProcessIds)
        if ($testStopwatch.IsRunning) {
            $testStopwatch.Stop()
        }
        if ($processTreeAfterStop.Count -gt 0) {
            $errorCode = "TEST_GATE_CARGO_TIMEOUT_CLEANUP_FAILED"
            throw "$($errorCode): timeout after ${TestTimeoutSeconds}s; remaining_processes=$($processTreeAfterStop.Count) report=$reportPath"
        }
        throw "$($errorCode): timeout after ${TestTimeoutSeconds}s; stopped_processes=$($processTreeBeforeStop.Count) report=$reportPath"
    }

    $process.Refresh()
    $exitCode = $process.ExitCode
    if ($testStopwatch.IsRunning) {
        $testStopwatch.Stop()
    }

    if ($exitCode -ne 0) {
        $errorCode = "TEST_GATE_CARGO_FAILED"
        Write-TestGateReport -Status "failed" -ExitCode $exitCode -ErrorCode $errorCode -ErrorMessage "cargo exited with $exitCode"
        throw "TEST_GATE_FAILED: exit_code=$exitCode report=$reportPath"
    }
    if ($Examples -and $Examples.Count -gt 0) {
        # FSV examples are declared `harness = false`, so `cargo test --example` runs each
        # example's `main()` directly and never emits a libtest "running N tests" line. If one
        # appears, `harness = false` was dropped (the #1497 regression, #1527): the example ran
        # under the libtest harness, executed zero assertions, and exited 0 hollow. A green exit
        # code alone cannot catch this, so fail loud on the harness signature instead of
        # green-lighting a no-op FSV run.
        $harnessInvocations = Get-RustHarnessInvocationCount -Path $stdoutPath
        if ($harnessInvocations -gt 0) {
            $errorCode = "TEST_GATE_HOLLOW_EXAMPLE"
            Write-TestGateReport -Status "failed" -ExitCode $exitCode -ErrorCode $errorCode -ErrorMessage "example(s) ran under the libtest harness ($harnessInvocations 'running N tests' line(s)); harness=false is missing so main() did not execute"
            throw "$($errorCode): examples=$($Examples -join ',') harness_invocations=$harnessInvocations report=$reportPath"
        }
    } else {
        $testExecutionCount = Get-RustTestExecutionCount -Path $stdoutPath
    }
    if ($TestFilter -and $testExecutionCount -eq 0) {
        $errorCode = "TEST_GATE_ZERO_TESTS"
        Write-TestGateReport -Status "failed" -ExitCode $exitCode -ErrorCode $errorCode -ErrorMessage "test filter matched zero tests"
        throw "$($errorCode): filter=$TestFilter report=$reportPath"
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
    $cleanupFailure = $null
    if ($lockStopwatch.IsRunning) {
        $lockStopwatch.Stop()
    }
    if ($testStopwatch.IsRunning) {
        $testStopwatch.Stop()
    }
    if ($jobHandle -ne [IntPtr]::Zero) {
        [LitdGate.JobNative]::CloseHandle($jobHandle) | Out-Null
        $jobHandle = [IntPtr]::Zero
    }
    # RETAIN the target tree — it is a stable, shared, warm incremental build cache, NOT
    # per-run scratch. Wiping it on exit (as the gate did through #1498) forced a full cold
    # rebuild of wgpu + naga + rapier + 40+ Calyx crates at O3 on EVERY run; keeping it lets
    # cargo fingerprint-skip the unchanged 95% of the graph so the next run is incremental.
    # Disk is bounded out-of-band by scripts/prune-build-artifacts.ps1 (cargo-sweep --maxsize),
    # which is the correct layer for build-cache hygiene — not the hot path. Recording the
    # retained cache status is a cheap Test-Path; it never fails a gate whose tests passed.
    if ($acquired -and $targetDir) {
        try {
            $targetCache = Get-LitdOwnedTargetCacheStatus -RepoRoot $repoRoot -TargetDir $targetDir
        } catch {
            $targetCacheError = $_.Exception.Message
        }
    }
    if ($reportWritten) {
        try {
            Update-TestGateCacheReport
        } catch {
            if (-not $cleanupFailure) {
                $cleanupFailure = $_.Exception
            }
        }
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
    if ($cleanupFailure) {
        throw "TEST_GATE_CACHE_REPORT_ERROR: $($cleanupFailure.Message) report=$reportPath"
    }
}
