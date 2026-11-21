# Verify the Rust IME without registering it

Run `Verify.ps1` from any account, in Windows PowerShell 5.1 or PowerShell 7. Use the Visual Studio C++ tools and a Windows SDK. The runner gives its server and host a private pipe through `WEASEL_RUST_PIPE_SUFFIX`, so the signed-in user's IME keeps working during the test. Get a reviewed Rust TIP DLL, its server executable, and a trusted librime 1.17.0 DLL with the Lua plugin.

```powershell
./test/RustNativeIme/Verify.ps1 -TipDll $tipDll -NativeServer $serverExe -RimeDll $rimeDll
```

Pass `-Architecture x86` to test an x86 TIP. The server and librime DLL must match each other. Preserve the printed `.runs` directory for the artifact hashes, Rime fixture, and process logs.

Pass `-Contend` to repeat the same checks while the test host, test server, and one busy test thread share a logical CPU.

The default run leaves `inline_preedit` unset. Pass `-Preedit Inline` to deploy `style/inline_preedit: true` and check inline composition. Pass `-Preedit AppExternal` to deploy the same global setting with a user patch that turns inline preedit off for the test host.

The runner deploys a fresh synthetic schema and confirms that the pipe belongs to the server it started. The test host loads the exact DLL, calls its key sink, and observes a real Windows TSF document and candidate list. The first key has no candidates yet. After 48 pending Zhuyin symbols, the document holds only a one-space placeholder composition in external mode. Enter inserts `長句測試` once. For `18`, the dictionary and Lua both supply candidates, and Space inserts `巴` once. Escape closes the candidate list without changing committed text.

In external mode the test then plays an IMM32 application that does not cooperate with the placeholder. When the application ends the composition, the placeholder leaves the document, the candidate list stays open, and Space still commits. When the application moves the caret to the start of the document, the placeholder leaves, the candidate list stays open, and Space commits at the new caret.

Left Shift switches to ASCII. Right Shift restores Zhuyin. After each switch the test reads the new mode from the TSF language bar item. With composition active, `commit_text` commits the selected candidate before switching to ASCII. Caps Lock passes through in both modes without triggering the fixture's Rime binding that would clear the composition. Pressing Caps Lock while holding Shift leaves the mode and composition intact.

The test also checks that the DLL cannot unload while a client holds its COM factory. After deactivation and worker exit, the test can unload it.

This test does not register the TIP, select a Windows input profile, inject keyboard input, or load an installed Rime data directory. It does not verify the on-screen candidate window, the taskbar icon, physical keyboard routing, or game behavior.
