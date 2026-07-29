Set-StrictMode -Version Latest

function ConvertTo-LitdWindowsPackageVersion {
    param([Parameter(Mandatory = $true)][string]$Value)

    if ($Value -notmatch '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$') {
        throw "LITD_WINDOWS_PACKAGE_VERSION_INVALID: expected canonical major.minor.patch, got '$Value'"
    }
    $major = 0u
    $minor = 0u
    $patch = 0u
    if (
        -not [uint32]::TryParse($Matches[1], [ref]$major) -or
        -not [uint32]::TryParse($Matches[2], [ref]$minor) -or
        -not [uint32]::TryParse($Matches[3], [ref]$patch)
    ) {
        throw "LITD_WINDOWS_PACKAGE_VERSION_INVALID: version component overflow in '$Value'"
    }
    if ($major -gt 255 -or $minor -gt 255 -or $patch -gt 65535) {
        throw "LITD_WINDOWS_PACKAGE_VERSION_INVALID: Windows Installer limits are major<=255 minor<=255 patch<=65535; got '$Value'"
    }
    [pscustomobject]@{
        text = "$major.$minor.$patch"
        major = $major
        minor = $minor
        patch = $patch
    }
}

function Compare-LitdWindowsPackageVersion {
    param(
        [Parameter(Mandatory = $true)][string]$Left,
        [Parameter(Mandatory = $true)][string]$Right
    )

    $leftParts = ConvertTo-LitdWindowsPackageVersion -Value $Left
    $rightParts = ConvertTo-LitdWindowsPackageVersion -Value $Right
    foreach ($field in @("major", "minor", "patch")) {
        if ($leftParts.$field -lt $rightParts.$field) {
            return -1
        }
        if ($leftParts.$field -gt $rightParts.$field) {
            return 1
        }
    }
    return 0
}

function Get-LitdRequiredJsonProperty {
    param(
        [Parameter(Mandatory = $true)]$Object,
        [Parameter(Mandatory = $true)][string]$Name,
        [Parameter(Mandatory = $true)][string]$Context
    )

    $property = $Object.PSObject.Properties[$Name]
    if ($null -eq $property -or $null -eq $property.Value) {
        throw "LITD_WINDOWS_UPDATE_MANIFEST_INVALID: $Context is missing '$Name'"
    }
    return $property.Value
}

function Read-LitdWindowsReleaseManifest {
    param([Parameter(Mandatory = $true)][string]$Path)

    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "LITD_WINDOWS_UPDATE_MANIFEST_MISSING: release manifest not found at $Path"
    }
    try {
        $manifest = Get-Content -Raw -LiteralPath $Path | ConvertFrom-Json
    } catch {
        throw "LITD_WINDOWS_UPDATE_MANIFEST_INVALID: release manifest JSON failed to parse: $($_.Exception.Message)"
    }
    $schema = [string](Get-LitdRequiredJsonProperty -Object $manifest -Name "schema" -Context "release manifest")
    if ($schema -ne "litd.windows.release.v1") {
        throw "LITD_WINDOWS_UPDATE_MANIFEST_INVALID: expected schema litd.windows.release.v1, got '$schema'"
    }
    $version = [string](Get-LitdRequiredJsonProperty -Object $manifest -Name "version" -Context "release manifest")
    try {
        $versionParts = ConvertTo-LitdWindowsPackageVersion -Value $version
    } catch {
        throw "LITD_WINDOWS_UPDATE_MANIFEST_INVALID: invalid candidate version '$version': $($_.Exception.Message)"
    }
    $gitCommit = [string](Get-LitdRequiredJsonProperty -Object $manifest -Name "git_commit" -Context "release manifest")
    if ($gitCommit -notmatch '^[0-9a-f]{40}$') {
        throw "LITD_WINDOWS_UPDATE_MANIFEST_INVALID: git_commit must be 40 lowercase hexadecimal characters"
    }
    $artifact = Get-LitdRequiredJsonProperty -Object $manifest -Name "artifact" -Context "release manifest"
    $file = [string](Get-LitdRequiredJsonProperty -Object $artifact -Name "file" -Context "release manifest artifact")
    if ([string]::IsNullOrWhiteSpace($file) -or $file -ne [IO.Path]::GetFileName($file)) {
        throw "LITD_WINDOWS_UPDATE_MANIFEST_INVALID: artifact file must be one leaf filename, got '$file'"
    }
    $bytes = Get-LitdRequiredJsonProperty -Object $artifact -Name "bytes" -Context "release manifest artifact"
    $parsedBytes = 0L
    if (-not [Int64]::TryParse([string]$bytes, [ref]$parsedBytes) -or $parsedBytes -le 0) {
        throw "LITD_WINDOWS_UPDATE_MANIFEST_INVALID: artifact bytes must be a positive integer"
    }
    $sha256 = [string](Get-LitdRequiredJsonProperty -Object $artifact -Name "sha256" -Context "release manifest artifact")
    if ($sha256 -notmatch '^[0-9a-f]{64}$') {
        throw "LITD_WINDOWS_UPDATE_MANIFEST_INVALID: artifact sha256 must be 64 lowercase hexadecimal characters"
    }
    [pscustomobject]@{
        schema = $schema
        version = $versionParts.text
        git_commit = $gitCommit
        artifact_file = $file
        artifact_bytes = $parsedBytes
        artifact_sha256 = $sha256
    }
}

function Get-LitdWindowsReleaseManifestRow {
    param([Parameter(Mandatory = $true)][string]$Path)

    $manifest = Read-LitdWindowsReleaseManifest -Path $Path
    [ordered]@{
        schema = $manifest.schema
        version = $manifest.version
        artifact_file = $manifest.artifact_file
        artifact_bytes = $manifest.artifact_bytes
        artifact_sha256 = $manifest.artifact_sha256
        manifest_sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
    }
}

function Write-LitdWindowsReleaseManifest {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][string]$PackageVersion,
        [Parameter(Mandatory = $true)][string]$GitCommit,
        [Parameter(Mandatory = $true)][string]$ArtifactPath
    )

    $version = (ConvertTo-LitdWindowsPackageVersion -Value $PackageVersion).text
    if ($GitCommit -notmatch '^[0-9a-f]{40}$') {
        throw "LITD_WINDOWS_PACKAGE_GIT_COMMIT_INVALID: expected 40 lowercase hexadecimal characters"
    }
    if (-not (Test-Path -LiteralPath $ArtifactPath -PathType Leaf)) {
        throw "LITD_WINDOWS_PACKAGE_ARTIFACT_MISSING: release artifact not found at $ArtifactPath"
    }
    $artifact = Get-Item -LiteralPath $ArtifactPath
    $manifest = [ordered]@{
        schema = "litd.windows.release.v1"
        package_name = "Light in the Dark"
        version = $version
        git_commit = $GitCommit
        artifact = [ordered]@{
            file = $artifact.Name
            bytes = $artifact.Length
            sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $artifact.FullName).Hash.ToLowerInvariant()
        }
    }
    $manifest | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Path -Encoding UTF8
    Get-LitdWindowsReleaseManifestRow -Path $Path
}
