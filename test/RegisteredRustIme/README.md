# Check the registered Rust keyboard

Run the probe in the Windows account where you registered and enabled **小狼毫 Rust**. Use an isolated Rust server in the same sign-in session. Prepare a fresh Rime data root with the `test/RustNativeIme` fixture. Use the 大千 Zhuyin sequence `18`, start in Mandarin mode, and configure left Shift as `commit_text`. Keep the original IME and its data in place.

From the repository root, build with the x64 Visual Studio developer tools and a Windows SDK:

```powershell
New-Item -ItemType Directory -Force .audit/registered-rust-ime | Out-Null
Push-Location .audit/registered-rust-ime
cl.exe /nologo /std:c++20 /EHsc /O2 /MT /W4 /WX /DUNICODE /D_UNICODE /DNOMINMAX ../../test/RegisteredRustIme/host.cpp /Fe:weasel-registered-rust-ime.exe /link ole32.lib oleaut32.lib uuid.lib advapi32.lib user32.lib
Pop-Location
```

Check the registration without activating a profile:

```powershell
.\.audit\registered-rust-ime\weasel-registered-rust-ime.exe --inspect
```

With Traditional Chinese (Taiwan) already current for the probe process, run:

```powershell
.\.audit\registered-rust-ime\weasel-registered-rust-ime.exe $isolatedServerPid
```

The probe checks the server PID before activation. It uses [process scoped TSF activation](https://learn.microsoft.com/en-us/windows/win32/api/msctf/nf-msctf-itfinputprocessorprofilemgr-activateprofile) and dispatches events through the [Windows keystroke manager](https://learn.microsoft.com/en-us/windows/win32/api/msctf/nn-msctf-itfkeystrokemgr). It checks that `18` produces the `ㄅㄚ` preedit, left Shift changes the Rust mode label to `英` and allows `1` through, and a second left Shift restores Zhuyin. Both Shift taps must leave the Rust keyboard profile active. The probe does not enable keyboards, change input language or defaults, inject desktop keys, or check the on-screen candidate window.

If the probe cannot select the profile in its own process or get the Rust key sink, record the failure as inconclusive. If temporary interactive selection is allowed, use a new unsaved Notepad document and the same isolated server. Pause any other shortcut that intercepts bare Shift for the trial.

1. Note which keyboard is selected. Select **小狼毫 Rust** for the trial, and leave the Windows default alone.
2. Type `18` and check for `ㄅㄚ` and candidates. Press Space and check that it inserts one Chinese candidate.
3. Tap left Shift and type `18`. Check for literal `18` with no candidates. Confirm the selected keyboard is still **小狼毫 Rust**.
4. Tap left Shift again. Confirm the same keyboard is selected, then type `18` and check that `ㄅㄚ` and its candidates return.
5. Restore the previous keyboard and any shortcut you paused. Close the scratch document without saving.

Record whether the keys were physical or injected. An injected test verifies the desktop app path and does not show how the physical keyboard or a game behaves.
