# Rust port

## Install on any Windows computer

Nothing in the installer is tied to one machine: program files go to `%ProgramW6432%\WeaselRustLab`, per-user data and logs to `%LOCALAPPDATA%\WeaselRustLab`. The 2026-11-15 handoff below describes the original workstation, which used `D:\WeaselRustLabData`; the current scripts and server no longer read that path.

Requirements: Windows 10 1709+ / 11 x64, Visual Studio 2022 Build Tools (C++ and Windows SDK), Rust with the `x86_64-pc-windows-msvc` and `i686-pc-windows-msvc` targets, and a trusted librime 1.17.0 x64 `rime.dll` with the Lua plugin (the one in an installed Weasel Lab is found automatically).

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File coexistence\Build-NativeRust.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File coexistence\New-RustPackage.ps1              # add -RimeDll <path> without Weasel Lab
# In a normal (non-administrator) PowerShell; one UAC prompt:
powershell -NoProfile -ExecutionPolicy Bypass -File installer\Install-WeaselRust.ps1 -PackageRoot .audit\native-package
```

### Automatic updates

`installer\enable-auto-update.ps1`, run once in an administrator PowerShell of the signed-in user, keeps the installation on the branch it was run from (or `-Repository`/`-Branch`). It clones into `%LOCALAPPDATA%\WeaselRustLab\auto-update\src`, which only administrators can change because an elevated task runs scripts from it, and registers two tasks. `WeaselRustAutoUpdate` runs one minute after sign-in with highest privileges: it fetches, and when the branch moved it builds, packages and installs with `update-rust-machine.ps1` against the installed files. `WeaselRustRestart` then restarts the server with normal privileges. Results, failures included, arrive as Windows notifications; the log is `auto-update\logs\auto-update.log`. The tray's update entry starts the same task. Anyone who can push to the tracked branch can run code as administrator on this computer. `-Remove` unregisters both tasks.

Server notifications (redeploy, restart, update, tray errors) are Windows notification banners on the tray icon, never message boxes. Scripts can raise the same banner with `weasel-native-server.exe --notify <text>` or `--notify-error <text>`.

Data is seeded from an installed Weasel Lab (its shared data and learned dictionaries). On a computer without Weasel Lab, pass `-SharedSource <dir with default.yaml and schemas>` and optionally `-UserSource <dir>`. The default keyboard and the existing input methods are not changed; remove the Rust keyboard with `installer\enable-rust-user.ps1 -Action Undo`. The smoke test in `rust/native-server/README.md` passes with CRLF or LF checkouts.

The starting point in this workspace is Weasel Lab `db7724d97f026d267629581ddff9cd3c3b267f08`. The original checkout is separate.

## Workstation handoff — 2026-11-15

**小狼毫 Rust** is registered and enabled beside the old Weasel Lab. The existing Windows keyboard order and default were verified unchanged when enabling it. The Rust backend is running and has its own hidden per-user sign-in entry. The current backend-only update is recorded in `.audit/native-settings-reload/install-manifest.json`; the installed TIPs are unchanged from the resident-menu package.

`D:\WeaselRustLabData\backup-maintenance` contains a hash-verified copy of the original shared and user data, made with the original server in maintenance mode. The original server is back in service. Rust uses `D:\WeaselRustLabData\runtime`, a separate copy with the user's installed 洋蔥注音 profile and its learned dictionaries.

The user confirmed that right-clicking the red Rust notification icon opens **輸入法設定**. The Windows 中／英 button now queues its menu to the running tray, with the existing helper available if the tray is absent. Both native DLLs passed the no-focus menu callback test; Explorer mapped the installed DLL after a shell refresh, and the installed backend owned the tray receiver. Computer Use could not target the Windows taskbar button for a post-switch click. The existing settings dialogs can grow. The reference screenshot specifies composition in the candidate panel above the list. The installed Rust settings have **行內組字（在輸入欄顯示）** turned off and retain the YouTube palette. Notepad++ with the installed x86 DLL showed external composition while the editor stayed at zero characters. The currently running ChatGPT process still mapped the first Rust DLL from `rollback-20261115-163640`; reopen it to load the current DLL.

The original eight user dictionaries were captured in maintenance mode, then combined with the Rust dictionaries using librime restore. The merge verified that both sets of records survived and that stored counts were not reduced. Two records came from the original dictionary alone, and four matched records had higher counts in the original. The pre-merge Rust databases are in `D:\WeaselRustLabData\dict-transfer-20261115-102114\rust-original`. Rust appearance settings were unchanged during the merge.

Saving after both settings dialogs no longer sends full workspace deployment to the input loop. Removing an enabled scheme recompiles only the scheme list and appearance. Adding a scheme prepares a private build in a separate process while the live engine keeps serving keys. Publication waits for open compositions to be committed or cancelled; it preserves each peer's Shift mode and does not replace learned data. Real settings-dialog tests used a 240,000-entry synthetic dictionary to prove typing and commit remained available while compilation ran. The old package failed the in-progress composition check. See `.audit/native-settings-reload/{settings-smoke.log,input-smoke.log,live-receipt.json}`. The dialog's native preview draws both composition positions and updates when the checkbox or palette changes; the installed inline preference remains off.

Full Rust redeploy still runs librime's workspace compiler. Centering whole-second timestamps of shipped shared YAML within the same second prevents false prism rebuilds. Five alternating trials on the 483 MB sanitized clone measured medians of 23.603 s and 1.150 s. The first live run took 30.642 s and centered 21 files without changing any source contents. The next live run took 1.260 s; the deployed YouTube palette and external composition remained in effect. See `.audit/native-accelerated/live-receipt.json` and `.audit/redeploy-perf/README.md`. Appearance-only settings use their own fast compile path; changes to schemas and dictionaries still deploy normally.

The tray restart starts a single successor instead of a helper that starts a second process. In nine alternating runs per version, start to first real candidate on the replacement PID fell from 224.3 to 96.8 ms (see `.audit/restart-perf/tray-ab/restart.csv`). CLI `--restart` still acknowledges readiness and returns. The early-warm TIP experiment did not improve the switch and is not installed. The 20 private activation trials accepted the first key, but the full Windows profile-picker delay was not measured. The combined package passed external preedit and first-key tests on each architecture.

The two input pipe threads now request Above Normal scheduling without extending the key deadline. The tray/first-key package completed six isolated single-core contention runs (three x64, three x86), including the first Zhuyin key and both Shift transitions. The later settings build also passed the composition preference roundtrip. Full desktop saturation and League have not been tested.

Choose the old Weasel Lab in the keyboard list for immediate fallback. `installer/enable-rust-user.ps1 -Action Undo` in the signed-in user’s Windows PowerShell removes the Rust keyboard entry and its startup command while keeping both sets of files and dictionaries. The Rust source and installer additions are still local to this workspace.

## Current target

The native Rust path uses the `native-tip` DLL, `native-server`, and the existing [librime C interface](https://github.com/rime/librime/blob/1.17.0/src/rime_api.h). A thread in the Windows text service submits only input requests; the server alone opens the engine and its data. Switching on Shift takes place in the Rime session. Windows input profiles stay out of that key path.

The Lab configuration maps both `Shift_L` and `Shift_R` to `commit_text` and `Caps_Lock` to `noop`. Keep those values when you stage your data. An AutoHotkey or Windows shortcut is unnecessary. The old profile probe remains as a diagnostic from the earlier experiment.

The native build emits separate x64 and x86 text services plus an x64 engine server and a registration plan tool under `.audit/native-release`. It does not register the profile. Use new synthetic data or a verified quiescent backup in the owned test root. The native runtime requires the pinned x64 librime DLL for compatibility with the custom schema, Lua, and learned data.

```powershell
pwsh -File coexistence/Build-NativeRust.ps1
.\.audit\native-release\weasel-native-register.exe plan .\.audit\native-release
```

The build needs both Windows MSVC Rust targets. If x86 standard libraries are already staged separately, pass their root with `-X86Sysroot`. The [register-free input test](../test/RustNativeIme/README.md) drives the compiled DLL, local Rust server, and real Rime engine with synthetic data. The [candidate window test](../rust/native-ui/src/tests.rs) covers rendering a row with an empty comment and selecting it without taking focus.

Before switching the default or removing the old Lab, compare typing at idle and under CPU load, check Caps behavior with the actual profile, and check the first focus change in a League practice session. Treat an unavailable engine or dropped key as a failure even if the app stays responsive.

## Previous transport experiment

## Input path

The optional build keeps the existing Windows text service, candidate UI, and Rime server protocol. The Rust worker owns the pipe, its session, and its I/O buffers. Activation and focus callbacks can queue work without waiting for the server. Ordinary keys in an open session use one transaction. The Windows text service still waits for the key verdict before deciding whether to pass the key to the app. A late reply never causes a key that might have reached Rime to be sent again.

The paired server supports preparation without making the new session active. It rejects keys for retired sessions and preserves the current session when an older one ends. Use it for testing the port. The old server accepts the same wire frame but does not provide these lifecycle guarantees.

`rust/rime-engine` is a separate Rust interface to the installed librime C ABI. Its probe exercises Zhuyin, a table candidate, a Lua candidate, and commit in synthetic data. It is not the runtime server yet. The Windows service, UI, server, installer, and librime engine are not a complete Rust rewrite. Full engine replacement requires parity with the user's custom Lua and learned dictionaries.

## Build and check the experiment

Use Visual Studio 2022, a Windows SDK, Boost with matching Release libraries, and the Rust MSVC targets. Set up `weasel.props` as for the original build. For the paired server, stage matching librime headers in `include` and the x64 import library in `lib64`. The build does not run any IME binary or write Windows registration.

```powershell
cargo test --offline --locked --release -p weasel-tsf-transport
pwsh -File coexistence/Build-RustTsf.ps1 -BoostRoot <boost-directory> -WithServer
pwsh -File coexistence/Build-RustTsf.ps1 -Platform Win32 -BoostRoot <boost-directory>
pwsh -File test/RustTsfHost/Verify.ps1 -Baseline <legacy-x64-dll> -Rust .audit/build-rust/weasellabx64.dll
pwsh -File test/RustTsfHost/Verify.ps1 -KeyDll .audit/build-rust/weasellabx64.dll
```

The native comparison runs in the isolated sandbox with a controlled named pipe. It checks that both DLLs send requests and only the Rust build returns from activation and focus before the peer replies. The key check calls the real DLL key sink and reads a synthetic Chinese commit from the TSF document. Both checks ran on x64 and x86. See the [test host notes](../test/RustTsfHost/README.md) for the COM subscription substitute. The tests do not change the active Windows profile.

