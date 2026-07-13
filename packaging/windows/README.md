# Windows Packaging

Windows is the only supported product and packaging target. macOS, Linux, and WSL product paths are explicitly parked and are not fallback build or runtime paths.

Build a deterministic release payload and ZIP:

```powershell
.\scripts\package-windows.ps1 -NoInstaller
```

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

The script stages `litd-editor.exe`, `litd-game.exe`, `README.md`, `Cargo.lock`, and `package-manifest.json`, then writes `package-readback.json` with package hashes and signing/installer status.
