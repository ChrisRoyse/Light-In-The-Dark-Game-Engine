<#
.SYNOPSIS
    Enforces the routine golden-only test boundary for GameEditor packages.

.DESCRIPTION
    Exhaustive unit-test modules remain available through the explicit full-tests
    feature, but no bare cfg(test) module may re-enter the routine production path.
    The two routine golden targets are the only default test entry points checked
    by the fast verification contract.
#>
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$packages = @(
    "litd-editor",
    "litd-editor-mcp",
    "litd-engine",
    "litd-game",
    "litd-game-cli",
    "litd-hash"
)
$defaultUnitPackages = @(
    Get-Content -LiteralPath (Join-Path $PSScriptRoot "default-unit-test-packages.txt") |
        ForEach-Object { $_.Trim() } |
        Where-Object { $_ -and -not $_.StartsWith("#") }
)

$bareCfgTest = @(
    foreach ($package in $packages) {
        $sourceRoot = Join-Path $repoRoot "crates\$package\src"
        if (Test-Path -LiteralPath $sourceRoot -PathType Container) {
            Get-ChildItem -LiteralPath $sourceRoot -Filter *.rs -File -Recurse |
                Select-String -Pattern '^\s*#\s*\[cfg\(test\)\]' |
                Where-Object { $defaultUnitPackages -notcontains $package } |
                ForEach-Object { "{0}:{1}:{2}" -f $package, $_.Path, $_.LineNumber }
        }
    }
)
if ($bareCfgTest.Count -gt 0) {
    throw "GOLDEN_TEST_BOUNDARY_FAILED bare_cfg_test_modules=$($bareCfgTest -join ',')"
}

# A test-only module may not be enabled by a feature other than full-tests. The
# wasm-script test module previously escaped the bare-cfg check because its
# default feature was also a production feature. Keep explicit FSV feature
# modules available for the example harness; they are not test-only modules.
$ungatedTestCfg = @(
    foreach ($package in $packages) {
        $sourceRoot = Join-Path $repoRoot "crates\$package\src"
        if (Test-Path -LiteralPath $sourceRoot -PathType Container) {
            Get-ChildItem -LiteralPath $sourceRoot -Filter *.rs -File -Recurse |
                Select-String -Pattern '^\s*#\s*\[cfg\((?!.*full-tests)(?!.*not\(test\))(?!.*feature\s*=\s*"fsv").*\btest\b' |
                Where-Object { $defaultUnitPackages -notcontains $package } |
                ForEach-Object { "{0}:{1}:{2}" -f $package, $_.Path, $_.LineNumber }
        }
    }
)
if ($ungatedTestCfg.Count -gt 0) {
    throw "GOLDEN_TEST_BOUNDARY_FAILED ungated_test_cfg=$($ungatedTestCfg -join ',')"
}

$ungatedIntegrationTests = @(
    foreach ($package in $packages) {
        if ($package -eq "litd-editor-routine-golden") {
            continue
        }
        $testRoot = Join-Path $repoRoot "crates\$package\tests"
        if (Test-Path -LiteralPath $testRoot -PathType Container) {
            Get-ChildItem -LiteralPath $testRoot -Filter *.rs -File -Recurse |
                ForEach-Object {
                    $text = Get-Content -LiteralPath $_.FullName -Raw
                    if ($text -notmatch '(?m)^\s*#!\s*\[cfg\(') {
                        "{0}:{1}" -f $package, $_.FullName
                    }
                }
        }
    }
)
if ($ungatedIntegrationTests.Count -gt 0) {
    throw "GOLDEN_TEST_BOUNDARY_FAILED ungated_integration_tests=$($ungatedIntegrationTests -join ',')"
}

$missingFeatures = @(
    foreach ($package in $packages) {
        $manifest = Join-Path $repoRoot "crates\$package\Cargo.toml"
        $text = Get-Content -LiteralPath $manifest -Raw
        if ($text -notmatch '(?m)^\s*full-tests\s*=') {
            $package
        }
    }
)
if ($missingFeatures.Count -gt 0) {
    throw "GOLDEN_TEST_BOUNDARY_FAILED missing_full_tests_features=$($missingFeatures -join ',')"
}

$gateText = Get-Content -LiteralPath (Join-Path $PSScriptRoot "pre-push-gate.ps1") -Raw
$gameCliBranch = [regex]::Match(
    $gateText,
    '(?s)if \(\$ChangedOnly -and -not \$FullTests -and \$changeSet\.Mode -eq "game-cli"\) \{(?<body>.*?)\n\s*\}'
)
if (-not $gameCliBranch.Success) {
    throw "GOLDEN_TEST_BOUNDARY_FAILED game_cli_branch_missing"
}
$gameCliBody = $gameCliBranch.Groups["body"].Value
$gameCliBoundaryIndex = $gameCliBody.IndexOf("Invoke-GoldenBoundaryStep", [System.StringComparison]::Ordinal)
$gameCliFastPathIndex = $gameCliBody.IndexOf("Invoke-GameCliFastPath", [System.StringComparison]::Ordinal)
if ($gameCliBoundaryIndex -lt 0 -or $gameCliFastPathIndex -lt 0 -or $gameCliBoundaryIndex -gt $gameCliFastPathIndex) {
    throw "GOLDEN_TEST_BOUNDARY_FAILED game_cli_boundary_must_run_before_fast_path"
}
$missingGatePackages = @(
    foreach ($package in $packages) {
        if ($gateText -notmatch [regex]::Escape('"' + $package + '"')) {
            $package
        }
    }
)
if ($missingGatePackages.Count -gt 0) {
    throw "GOLDEN_TEST_BOUNDARY_FAILED gate_missing_packages=$($missingGatePackages -join ',')"
}

if ($gateText -notmatch '(?s)\$editorContractSources\s*=\s*@\("litd-editor",\s*"litd-editor-mcp",\s*"litd-editor-routine-golden"\)') {
    throw "GOLDEN_TEST_BOUNDARY_FAILED editor_contract_sources_missing"
}
if ($gateText -notmatch '(?s)\$_ -in @\("litd-editor",\s*"litd-editor-mcp",\s*"litd-editor-routine-golden"\)') {
    throw "GOLDEN_TEST_BOUNDARY_FAILED editor_golden_selection_missing_litd_editor"
}
if ($gateText -notmatch '(?s)Assert-GoldenSelectionCoverage\s+-ChangedPackageScope\s+\$changedPackageScope\s+-RunEditorGolden\s+\$runEditorGolden') {
    throw "GOLDEN_TEST_BOUNDARY_FAILED editor_selection_contract_missing"
}
$boundaryCallCount = ([regex]::Matches($gateText, '(?m)^\s*Invoke-GoldenBoundaryStep\s*$')).Count
if ($boundaryCallCount -lt 2) {
    throw "GOLDEN_TEST_BOUNDARY_FAILED relevant_push_paths_missing_boundary_calls count=$boundaryCallCount"
}

$editorGolden = Join-Path $repoRoot "crates\litd-editor-routine-golden\tests\routine_golden_path.rs"
if (-not (Select-String -LiteralPath $editorGolden -Pattern '^\s*#\s*\[test\]' -Quiet)) {
    throw "GOLDEN_TEST_BOUNDARY_FAILED editor_golden_test_missing=$editorGolden"
}

Write-Host "GOLDEN_TEST_BOUNDARY_OK packages=$($packages.Count) bare_cfg_test_modules=0 ungated_test_cfg=0 ungated_integration_tests=0 editor_golden_tests=1 engine_golden=production-executable"
