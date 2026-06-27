param(
    [string]$Configuration = "release",
    [string]$OutputRoot = "dist/windows",
    [switch]$SkipBuild,
    [switch]$NoInstaller,
    [switch]$BuildInstaller,
    [string]$WixPath = "wix",
    [string]$SignToolPath = "",
    [string]$CertificateThumbprint = "",
    [string]$TimestampUrl = "http://timestamp.digicert.com",
    [string]$SourceDateEpoch = "1704067200"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

function Get-RepoRoot {
    return (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
}

function Invoke-Checked {
    param(
        [string]$FilePath,
        [string[]]$Arguments,
        [string]$WorkingDirectory
    )
    Push-Location -LiteralPath $WorkingDirectory
    try {
        & $FilePath @Arguments
        if ($LASTEXITCODE -ne 0) {
            throw "$FilePath failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

function New-CleanDirectory {
    param([string]$Path)
    if (Test-Path -LiteralPath $Path) {
        Remove-Item -LiteralPath $Path -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path $Path | Out-Null
}

function Get-TargetDir {
    param(
        [string]$RepoRoot,
        [string]$Configuration
    )
    if ($Configuration -eq "release") {
        return Join-Path $RepoRoot "target/release"
    }
    return Join-Path $RepoRoot "target/$Configuration"
}

function Copy-Payload {
    param(
        [string]$RepoRoot,
        [string]$TargetDir,
        [string]$StageRoot
    )
    $appDir = Join-Path $StageRoot "app"
    New-Item -ItemType Directory -Force -Path $appDir | Out-Null
    foreach ($binary in @("litd-editor.exe", "litd-game.exe")) {
        $source = Join-Path $TargetDir $binary
        if (-not (Test-Path -LiteralPath $source)) {
            throw "missing packaged binary: $source"
        }
        Copy-Item -LiteralPath $source -Destination (Join-Path $appDir $binary)
    }
    Copy-Item -LiteralPath (Join-Path $RepoRoot "README.md") -Destination (Join-Path $StageRoot "README.md")
    Copy-Item -LiteralPath (Join-Path $RepoRoot "Cargo.lock") -Destination (Join-Path $StageRoot "Cargo.lock")
}

function Get-HashRows {
    param([string]$StageRoot)
    Get-ChildItem -LiteralPath $StageRoot -File -Recurse |
        Sort-Object { $_.FullName.Substring($StageRoot.Length).Replace('\', '/') } |
        ForEach-Object {
            $relative = $_.FullName.Substring($StageRoot.Length).TrimStart('\', '/').Replace('\', '/')
            [ordered]@{
                path = $relative
                bytes = $_.Length
                sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash.ToLowerInvariant()
            }
        }
}

function Write-PackageManifest {
    param(
        [string]$RepoRoot,
        [string]$StageRoot,
        [string]$ManifestPath,
        [string]$Configuration,
        [string]$SourceDateEpoch
    )
    $gitCommit = (git -C $RepoRoot rev-parse HEAD).Trim()
    $manifest = [ordered]@{
        schema_version = 1
        package_name = "Light in the Dark"
        target_os = "windows"
        target_arch = "x64"
        configuration = $Configuration
        source_date_epoch = [Int64]$SourceDateEpoch
        git_commit = $gitCommit
        binaries = @("app/litd-editor.exe", "app/litd-game.exe")
        macos_linux_status = "parked"
        installer = [ordered]@{
            wix_template = "packaging/windows/litd.wxs"
            code_sign_ready = $true
        }
        files = @(Get-HashRows -StageRoot $StageRoot)
    }
    $json = $manifest | ConvertTo-Json -Depth 8
    Set-Content -LiteralPath $ManifestPath -Value $json -Encoding UTF8
}

function New-ReproducibleZip {
    param(
        [string]$StageRoot,
        [string]$ZipPath,
        [string]$SourceDateEpoch
    )
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    if (Test-Path -LiteralPath $ZipPath) {
        Remove-Item -LiteralPath $ZipPath -Force
    }
    $timestamp = [DateTimeOffset]::FromUnixTimeSeconds([Int64]$SourceDateEpoch)
    $zip = [System.IO.Compression.ZipFile]::Open($ZipPath, [System.IO.Compression.ZipArchiveMode]::Create)
    try {
        Get-ChildItem -LiteralPath $StageRoot -File -Recurse |
            Sort-Object { $_.FullName.Substring($StageRoot.Length).Replace('\', '/') } |
            ForEach-Object {
                $relative = $_.FullName.Substring($StageRoot.Length).TrimStart('\', '/').Replace('\', '/')
                $entry = $zip.CreateEntry($relative, [System.IO.Compression.CompressionLevel]::Optimal)
                $entry.LastWriteTime = $timestamp
                $source = $_.OpenRead()
                try {
                    $dest = $entry.Open()
                    try {
                        $source.CopyTo($dest)
                    } finally {
                        $dest.Dispose()
                    }
                } finally {
                    $source.Dispose()
                }
            }
    } finally {
        $zip.Dispose()
    }
}

function Invoke-Sign {
    param(
        [string]$Artifact,
        [string]$SignToolPath,
        [string]$CertificateThumbprint,
        [string]$TimestampUrl
    )
    if ([string]::IsNullOrWhiteSpace($SignToolPath) -or [string]::IsNullOrWhiteSpace($CertificateThumbprint)) {
        return $false
    }
    Invoke-Checked -FilePath $SignToolPath -WorkingDirectory (Split-Path $Artifact) -Arguments @(
        "sign", "/fd", "SHA256", "/sha1", $CertificateThumbprint,
        "/tr", $TimestampUrl, "/td", "SHA256", $Artifact
    )
    return $true
}

function Invoke-Wix {
    param(
        [string]$RepoRoot,
        [string]$StageRoot,
        [string]$MsiPath,
        [string]$WixPath
    )
    $template = Join-Path $RepoRoot "packaging/windows/litd.wxs"
    Invoke-Checked -FilePath $WixPath -WorkingDirectory $RepoRoot -Arguments @(
        "build", $template,
        "-arch", "x64",
        "-d", "SourceDir=$StageRoot",
        "-out", $MsiPath
    )
}

$repoRoot = Get-RepoRoot
$outputRootPath = if ([System.IO.Path]::IsPathRooted($OutputRoot)) { $OutputRoot } else { Join-Path $repoRoot $OutputRoot }
$stageRoot = Join-Path $outputRootPath "stage"
$manifestPath = Join-Path $stageRoot "package-manifest.json"
$zipPath = Join-Path $outputRootPath "litd-windows-x64.zip"
$msiPath = Join-Path $outputRootPath "litd-windows-x64.msi"
$targetDir = Get-TargetDir -RepoRoot $repoRoot -Configuration $Configuration

if (-not $SkipBuild) {
    Invoke-Checked -FilePath "cargo" -WorkingDirectory $repoRoot -Arguments @(
        "build", "--locked", "--profile", $Configuration, "-p", "litd-editor", "-p", "litd-game"
    )
}

New-CleanDirectory -Path $stageRoot
Copy-Payload -RepoRoot $repoRoot -TargetDir $targetDir -StageRoot $stageRoot
Write-PackageManifest -RepoRoot $repoRoot -StageRoot $stageRoot -ManifestPath $manifestPath -Configuration $Configuration -SourceDateEpoch $SourceDateEpoch
New-ReproducibleZip -StageRoot $stageRoot -ZipPath $zipPath -SourceDateEpoch $SourceDateEpoch
$zipSigned = Invoke-Sign -Artifact $zipPath -SignToolPath $SignToolPath -CertificateThumbprint $CertificateThumbprint -TimestampUrl $TimestampUrl

$installerBuilt = $false
$installerSigned = $false
if ($BuildInstaller -and -not $NoInstaller) {
    Invoke-Wix -RepoRoot $repoRoot -StageRoot $stageRoot -MsiPath $msiPath -WixPath $WixPath
    $installerBuilt = $true
    $installerSigned = Invoke-Sign -Artifact $msiPath -SignToolPath $SignToolPath -CertificateThumbprint $CertificateThumbprint -TimestampUrl $TimestampUrl
}

$readback = [ordered]@{
    package_name = "Light in the Dark"
    target_os = "windows"
    target_arch = "x64"
    configuration = $Configuration
    stage_root = $stageRoot
    manifest_path = $manifestPath
    zip_path = $zipPath
    zip_sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $zipPath).Hash.ToLowerInvariant()
    file_count = (Get-HashRows -StageRoot $stageRoot).Count
    editor_present = Test-Path -LiteralPath (Join-Path $stageRoot "app/litd-editor.exe")
    game_present = Test-Path -LiteralPath (Join-Path $stageRoot "app/litd-game.exe")
    installer_template = "packaging/windows/litd.wxs"
    installer_built = $installerBuilt
    zip_signed = $zipSigned
    installer_signed = $installerSigned
    code_sign_ready = $true
    macos_linux_status = "parked"
}
$readbackPath = Join-Path $outputRootPath "package-readback.json"
$readback | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $readbackPath -Encoding UTF8
$readback | ConvertTo-Json -Depth 6
