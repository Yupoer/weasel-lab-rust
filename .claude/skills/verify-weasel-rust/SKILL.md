---
name: verify-weasel-rust
description: Drive the Weasel Rust IME (Rust TSF text service + weasel-native-server + librime) for real and capture proof, without registering it or touching the user's live 小狼毫 Rust. Use after changing rust/native-tip, rust/native-server, rust/native-protocol, rust/rime-engine or Rime schema/settings handling, or whenever you need evidence that composition, commit, Shift/Caps mode switching or server sessions still work.
---

# Verify Weasel Rust

The product is a Windows input method. Its real user path is: a key reaches the TSF text service DLL (`weasel_rust_tip.dll`) → the DLL sends it over a named pipe to `weasel-native-server.exe` → the server runs librime (`rime.dll`) → preedit/candidates/commit come back and are written into the TSF document.

**The user types with an installed copy of this IME right now** (`C:\Program Files\WeaselRustLab`, server process `weasel-native-server.exe` started from there, data in `%LOCALAPPDATA%\WeaselRustLab`). Never stop, restart, redeploy, re-register or send control commands (`--settings`, `--redeploy`, `--restart`, `--exit`, …) to that instance. Every drive below runs its own server on a private pipe (`WEASEL_RUST_PIPE_SUFFIX`) with a fresh synthetic Rime data root, so it runs side by side with the live IME.

Not drivable here: TSF profile registration/selection (needs a disposable VM, see `rust/native-register/README.md`), the on-screen candidate window, the tray icon, the settings window (its commands target the live server), physical keyboard routing, and game behavior. Do not claim those were verified.

Run everything from the repo root in PowerShell.

## Launch

Build once per change (offline, locked; ~10 s incremental):

```powershell
cargo build --locked --offline --release --manifest-path rust/native-server/Cargo.toml
cargo build --locked --offline --release --manifest-path rust/native-tip/Cargo.toml
```

There is no long-lived server to keep up. Each drive script starts its own server with `--deploy` on a new data root, waits for the exact stdout line `Weasel Rust server ready (librime 1.17.0)` (15 s timeout), runs, and kills that server in a `finally`. Ready = that line, which is printed only after deploy finished.

librime: use `C:\Program Files\WeaselRustLab\rime.dll` (trusted x64 1.17.0 with Lua, installed by the release). The READMEs mention `C:/Program Files/WeaselLab/...`; that path does not exist on this machine.

## Doctor

Read-only. Run first, and again whenever a drive fails strangely:

```powershell
$rime = 'C:\Program Files\WeaselRustLab\rime.dll'
[pscustomobject]@{
  rime_dll   = Test-Path $rime
  vs_cpp     = [bool](& "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath)
  tip_built  = (Get-Item rust/native-tip/target/release/weasel_rust_tip.dll -EA 0).LastWriteTime
  srv_built  = (Get-Item rust/native-server/target/release/weasel-native-server.exe -EA 0).LastWriteTime
}
Get-CimInstance Win32_Process -Filter "Name='weasel-native-server.exe'" | Select-Object ProcessId, CommandLine
```

Healthy: `rime_dll` and `vs_cpp` True, both build times newer than your last source edit. In the process list, the one from `C:\Program Files\WeaselRustLab` is the user's live IME (leave it). Any server whose command line contains `.runs\` or `smoke-` is a leftover of a previous drive: remove it with Cleanup before driving again.

## Drive

### A. Full TSF path, no registration (primary)

```powershell
./test/RustNativeIme/Verify.ps1 `
  -TipDll rust/native-tip/target/release/weasel_rust_tip.dll `
  -NativeServer rust/native-server/target/release/weasel-native-server.exe `
  -RimeDll 'C:\Program Files\WeaselRustLab\rime.dll'
```

It compiles `test/RustNativeIme/host.cpp` with MSVC, deploys a synthetic schema (`rust_native_probe`, 大千 Zhuyin, fixture dictionary + Lua translator), loads the exact DLL, calls its key sink against a real TSF document, and reads the document and TSF candidate list. Options: `-Preedit Inline|AppExternal`, `-Contend` (host, server and a busy thread share one CPU), `-Architecture x86` (needs an x86 TIP from `rust/native-tip/target/i686-pc-windows-msvc/release`).

Pass = exit without exception and every printed key ends in `=verified`. A throw or any other value is a failure; read `host.stderr`/`server.stderr` in the evidence dir.

### B. Server over the real pipe (no TSF)

```powershell
$env:WEASEL_RUST_PIPE_SUFFIX = 'smoke-' + [guid]::NewGuid().ToString('N')
$stage = Join-Path $PWD ("rust/native-server/target/smoke-" + [guid]::NewGuid())
cargo run --locked --offline --manifest-path rust/native-server/Cargo.toml --example pipe_smoke -- `
  ./rust/native-server/target/release/weasel-native-server.exe 'C:\Program Files\WeaselRustLab\rime.dll' $stage
Remove-Item Env:WEASEL_RUST_PIPE_SUFFIX
```

The suffix is mandatory on this machine: without it the smoke server tries to bind the same pipe as the live IME.

### C. Engine only

```powershell
$run = "rust/rime-engine/target/probe-$([guid]::NewGuid())"
cargo run --manifest-path rust/rime-engine/Cargo.toml --offline --release --example probe -- 'C:\Program Files\WeaselRustLab\rime.dll' $run
```

Which drive covers which feature: see `features/README.md`. A feature is proven only by the drive(s) its file lists.

## Evidence

- Drive A prints `Evidence: <dir>` first. The dir (`test/RustNativeIme/.runs/<arch>-<guid>/`, gitignored) keeps `artifacts.sha256` (hashes of the exact TIP, server, rime.dll, host), the deployed Rime fixture under `rime/`, `server.stdout`/`server.stderr`, `host.stdout`/`host.stderr`. Quote the `=verified` lines and the evidence path in your report.
- Drive B: copy the console output into your report; the stage dir under `rust/native-server/target/smoke-*` holds the deployed data.
- Drive C: console output; data under `rust/rime-engine/target/probe-*`.

Proof standards: the TIP must be driven through its key sink and the result read back from the TSF document (drive A) — calling server or engine functions alone does not prove the IME. State which drive you used and what it does not cover (see the not-drivable list above). Hash the binaries you tested (A does it) so the proof names the build. "Commit once" claims need the document text, not just a reply message.

## Cleanup

Drive scripts kill only the processes they started. If a run was interrupted, kill leftovers by PID, matching only test command lines:

```powershell
Get-CimInstance Win32_Process -Filter "Name='weasel-native-server.exe' OR Name='weasel_rust_native_ime_host.exe'" |
  Where-Object { $_.CommandLine -match '\\\.runs\\|smoke-|probe-' } |
  ForEach-Object { Stop-Process -Id $_.ProcessId }
```

Never `Stop-Process -Name weasel-native-server` — that kills the user's IME. Keep `test/RustNativeIme/.runs/*` as the proof; delete old runs only when the user asks. `rust/*/target/smoke-*` and `probe-*` stages are scratch and may be removed after you copied the output.
