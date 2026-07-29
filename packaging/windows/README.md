# Windows Packaging

Windows is the only supported product and packaging target. macOS, Linux, and WSL product paths are explicitly parked and are not fallback build or runtime paths.

Build a deterministic release payload and ZIP:

```powershell
.\scripts\Set-GameEditorCalyxRuntimeEnv.ps1
.\scripts\package-windows.ps1 -NoInstaller
```

Pass `-PackageVersion` as a canonical three-part numeric version when producing
a release. The default is `0.0.1`; major/minor components must be at most 255
and patch at most 65535 so the same value is valid Windows Installer metadata.

Build an MSI when WiX v4 is installed:

```powershell
.\scripts\package-windows.ps1 -BuildInstaller -WixPath wix
```

Code signing is optional but wired in:

```powershell
.\scripts\package-windows.ps1 -BuildInstaller `
  -SignToolPath "C:\Program Files (x86)\Windows Kits\10\bin\x64\signtool.exe" `
  -CertificateThumbprint "<sha1-thumbprint>"
```

The script stages `litd-editor.exe`, `litd-game.exe`, `README.md`, `Cargo.lock`,
`licenses/Ubuntu-Font-License-1.0.txt`, and `package-manifest.json`, then writes
`package-readback.json` with package hashes, the exact runtime-font notice
identity, and signing/installer status. The notice must remain 4,673 bytes with
SHA-256
`2f0015108d68627bd788d313f529c21ff4da2c2c42a5e1f3883acc83480f9002`;
packaging fails before producing an artifact when it is absent or changed.

Packaging also requires the canonical Calyx `onnxruntime.dll`. Bootstrap
`ORT_DYLIB_PATH` with `Set-GameEditorCalyxRuntimeEnv.ps1`, or pass the same
canonical absolute path through `-OrtDylibPath`. The script fails loud when the
DLL is absent, outside `C:\code\GameEditor\Calyx`, or named incorrectly. The
payload records its SHA-256 and version, and the MSI owns
`ORT_DYLIB_PATH`/`CALYX_ORT_CAPI` environment values that point at the installed
application directory.

The package command writes `release-manifest.json` beside the ZIP after any
optional signing step, so its byte count and SHA-256 bind the final distributed
artifact. Check a local or self-hosted candidate before presenting it as an
update:

```powershell
.\scripts\verify-windows-local-update.ps1 `
  -ReleaseManifestPath .\dist\windows\release-manifest.json `
  -CurrentVersion 0.0.0
```

The verifier returns `update_available` only after independently hashing the
ZIP. Equal versions return `current`; an older candidate, missing artifact,
invalid manifest, or changed ZIP fails loud with a stable
`LITD_WINDOWS_UPDATE_*` code. It never installs or launches the artifact.
