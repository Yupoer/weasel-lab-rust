# Compare Windows input switches

Run this probe in the Windows account where you type. It opens a native Win32 text field and writes trial results to the console. It does not install an IME, change a profile, or listen to other windows.

From the repository root in PowerShell:

```powershell
cargo build --release --locked --manifest-path rust/profile-probe/Cargo.toml
.\rust\profile-probe\target\release\weasel-profile-probe.exe
```

1. Click the probe's text field. Select the starting profile and press **F5**. The title changes to **Armed**.
2. Tap the switch you are testing, then immediately press one test key. For the 大千 Zhuyin layout, use the number row **1** key (ㄅ). The other setting should produce ASCII in the same field. Keep the field in focus and use disposable input only.
3. Press **F6** and read the trial in the console. If a composition remains open, press **Esc** before setting up the next trial.
4. For each switch direction, alternate at least five times per method under the same load. Compare the existing left Shift script, physical Win+Space with the script off, or the candidate switcher. Run idle and under representative sustained CPU load. Record the starting and ending profile, key outcome, and load for each set. Use the same keyboard, profiles, field, and test key each time.

Look for whether the locale had changed by the first key message, whether the IME produced composition, and whether the field received a printable ASCII `WM_CHAR`. The probe does not print key codes, text, candidate words, or text from other applications. `edit_text_changed` reports a change in the field; it can also be triggered by inline composition. Inspect the field when the message sequence is unclear.

The clock starts after **F5** arms the trial. The timestamps show the order in which this window saw events. They do not measure time from the physical switches to Windows, and Win+Space can be consumed by the shell before the window sees it. Use the request or observed left Shift release as a reference where present. `input_locale_request` is an incoming request. The profile can still be unchanged at that point. `input_locale_changed` and the HKL at each event report the input locale. The before and after snapshots query the actual TSF profile when Windows provides it. A TSF profile can change without a distinct HKL; compare those snapshots and the typed outcome. Some IMEs consume a key or draw candidates without a corresponding key or composition notification in the field. Mark an ambiguous result inconclusive.

This probe does not measure League of Legends frame stalls. Test the first switch after launching a practice match and a later switch separately. Start with physical Win+Space and compare to the same sequence with the custom hotkey. Keep game mode and load fixed. A passing desktop trial does not establish game behavior.

Run the hidden window check without a physical keyboard event:

```powershell
.\rust\profile-probe\target\release\weasel-profile-probe.exe --self-test
```

The check posts one `WM_INPUTLANGCHANGEREQUEST` to its own hidden text field. It confirms that the receiver sees nothing until it reads its queue, and that a receiver can reject the request without changing its locale. It does not exercise installed IME switching, composition, or a real Shift tap.

Windows API references: [input language change request](https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-inputlangchangerequest), [input language changed notification](https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-inputlangchange), [TSF profile query](https://learn.microsoft.com/en-us/windows/win32/api/msctf/nf-msctf-itfinputprocessorprofilemgr-getactiveprofile).
