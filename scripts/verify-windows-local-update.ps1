param(
    [Parameter(Mandatory = $true)][string]$ReleaseManifestPath,
    [Parameter(Mandatory = $true)][string]$CurrentVersion
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "WindowsPlatformContract.ps1")
. (Join-Path $PSScriptRoot "WindowsPackageContract.ps1")
Assert-LitdWindowsPlatform

$manifestPath = if ([IO.Path]::IsPathRooted($ReleaseManifestPath)) {
    $ReleaseManifestPath
} else {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($ReleaseManifestPath)
}
$manifest = Read-LitdWindowsReleaseManifest -Path $manifestPath
$current = (ConvertTo-LitdWindowsPackageVersion -Value $CurrentVersion).text
$artifactPath = Join-Path (Split-Path -Parent $manifestPath) $manifest.artifact_file
if (-not (Test-Path -LiteralPath $artifactPath -PathType Leaf)) {
    throw "LITD_WINDOWS_UPDATE_ARTIFACT_MISSING: release artifact not found at $artifactPath"
}
$artifact = Get-Item -LiteralPath $artifactPath
$actualSha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $artifactPath).Hash.ToLowerInvariant()
if ($artifact.Length -ne $manifest.artifact_bytes -or $actualSha256 -ne $manifest.artifact_sha256) {
    throw "LITD_WINDOWS_UPDATE_ARTIFACT_HASH_MISMATCH: expected bytes=$($manifest.artifact_bytes) sha256=$($manifest.artifact_sha256); actual bytes=$($artifact.Length) sha256=$actualSha256"
}

$comparison = Compare-LitdWindowsPackageVersion -Left $manifest.version -Right $current
if ($comparison -lt 0) {
    throw "LITD_WINDOWS_UPDATE_DOWNGRADE_REFUSED: installed version $current is newer than candidate $($manifest.version)"
}
$status = if ($comparison -eq 0) { "current" } else { "update_available" }
$result = [ordered]@{
    schema = "litd.windows.update.verification.v1"
    status = $status
    current_version = $current
    candidate_version = $manifest.version
    git_commit = $manifest.git_commit
    artifact_file = $manifest.artifact_file
    artifact_bytes = $artifact.Length
    artifact_sha256 = $actualSha256
    manifest_sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $manifestPath).Hash.ToLowerInvariant()
}
$result | ConvertTo-Json -Compress
