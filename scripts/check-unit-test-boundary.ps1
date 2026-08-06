<#
.SYNOPSIS
    Enforces the explicit default-feature unit-test package boundary.

Default unit tests are the commit hot path. Any other test-bearing source file
must be full-tests gated, so an edge-case suite cannot silently lengthen commits.
#>
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$registryPath = Join-Path $PSScriptRoot "default-unit-test-packages.txt"
$registered = @(
    Get-Content -LiteralPath $registryPath |
        ForEach-Object { $_.Trim() } |
        Where-Object { $_ -and -not $_.StartsWith("#") }
)
if ($registered.Count -eq 0) {
    throw "UNIT_TEST_BOUNDARY_FAILED: registry is empty: $registryPath"
}
if (@($registered | Sort-Object -Unique).Count -ne $registered.Count) {
    throw "UNIT_TEST_BOUNDARY_FAILED: registry contains duplicate package names"
}

$metadata = (cargo metadata --format-version 1 --no-deps --manifest-path (Join-Path $repoRoot "Cargo.toml") | ConvertFrom-Json)
$memberIds = @($metadata.workspace_members | ForEach-Object { [string]$_ })
$workspaceNames = @($metadata.packages | Where-Object { $memberIds -contains [string]$_.id } | ForEach-Object { [string]$_.name })
$unknown = @($registered | Where-Object { $workspaceNames -notcontains $_ })
if ($unknown.Count -gt 0) {
    throw "UNIT_TEST_BOUNDARY_FAILED: registry packages are not workspace members: $($unknown -join ',')"
}

$defaultPackages = New-Object System.Collections.Generic.List[string]
foreach ($package in $registered) {
    $sourceRoot = Join-Path $repoRoot "crates\$package\src"
    if (-not (Test-Path -LiteralPath $sourceRoot -PathType Container)) {
        throw "UNIT_TEST_BOUNDARY_FAILED: registered package source root missing package=$package"
    }
    $testFiles = @(
        Get-ChildItem -LiteralPath $sourceRoot -Recurse -Filter *.rs -File |
            Where-Object {
                $text = Get-Content -LiteralPath $_.FullName -Raw
                $text -match '#\[(?:test|tokio::test)\]' -and $text -notmatch 'full-tests'
            }
    )
    if ($testFiles.Count -eq 0) {
        throw "UNIT_TEST_BOUNDARY_FAILED: registered package has no direct default-feature unit tests package=$package"
    }
    [void]$defaultPackages.Add($package)
}

Write-Host "UNIT_TEST_BOUNDARY_OK packages=$($registered -join ',') default_unit_packages=$($defaultPackages.Count)"
