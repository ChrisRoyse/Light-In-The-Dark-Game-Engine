# Windows `calyxd` Loopback

This directory documents the local Windows `calyxd` shape used by issue #771:
loopback-only metrics plus loopback plaintext MCP. Plaintext MCP is only valid
with `mcp_loopback_plaintext = true` on `127.0.0.1` or `[::1]`; it is not an
anonymous transport because `calyxd` attaches a daemon-local identity before MCP
tool dispatch.

## Start

```powershell
cd C:\code\GameEditor\Calyx
. ..\scripts\Set-CalyxWindowsEnv.ps1
cargo build -p calyxd --features cuda

Copy-Item infra\windows\calyxd-loopback.example.toml C:\calyx\resident\calyxd.local.toml
# Edit vault_path to a vault that passes `calyx verify-restore --json`.

target\debug\calyxd.exe --config C:\calyx\resident\calyxd.local.toml
```

Stop a foreground daemon with `Ctrl+C`. For a hidden/manual run, record the PID
at start and verify the process path plus command line before stopping that PID;
never stop unrelated `calyxd.exe` processes by name.

```powershell
$p = Start-Process -FilePath .\target\debug\calyxd.exe `
    -ArgumentList @("--config", "C:\calyx\resident\calyxd.local.toml") `
    -WorkingDirectory (Get-Location) -WindowStyle Hidden -PassThru
$p.Id | Set-Content C:\calyx\resident\calyxd.local.pid

$pid = [int](Get-Content C:\calyx\resident\calyxd.local.pid)
$proc = Get-CimInstance Win32_Process -Filter "ProcessId = $pid"
if ($proc.ExecutablePath -eq (Resolve-Path .\target\debug\calyxd.exe).Path -and
    $proc.CommandLine -like "*C:\calyx\resident\calyxd.local.toml*") {
    Stop-Process -Id $pid
}
```

## FSV

The repeatable issue #771 proof is:

```powershell
cd C:\code\GameEditor\Calyx
..\scripts\Invoke-Issue771CalyxdLoopbackFsv.ps1
```

The harness starts one owned daemon, calls real MCP frames over loopback, reads
back `C:\calyx\vaults\index.json`, `C:\calyx\lenses\registry.json`, health JSON,
and `/metrics`, then stops only the owned PID.
