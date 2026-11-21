Build and compare the Release TSF DLLs from Windows PowerShell 5.1 or PowerShell 7 on Windows with Visual Studio C++ tools and a Windows SDK. Use the same architecture for both DLLs and the host.

```powershell
pwsh -File test/RustTsfHost/Verify.ps1 -Baseline C:\build\legacy\weasellabx64.dll -Rust C:\build\rust\weasellabx64.dll
```

The comparison runs from any account. It binds the same pipe name the DLL derives for that account, fails if the endpoint already exists (for example while a legacy Weasel Lab server runs), and serves only the host process's connection. It loads the DLL directly and calls its COM factory without registration. It uses a real Windows TSF document context with no foreground window. The real key manager refuses to subscribe a service that was not activated by Windows, so the host substitutes that subscription and invokes the DLL callbacks directly. The test does not activate a registered profile or send keyboard events.

For each variant, a synthetic peer waits for the real `StartSession` or `FocusIn` message. It withholds the reply until the TSF callback finishes or the 750 ms hold expires. The comparison passes when both peers receive the message and the Rust callback alone returns before the reply. There is no candidate text or dictionary access in these probes. This verifies that the callbacks do not wait on the tested pipe replies. It does not measure keyboard latency or reproduce a League of Legends session.

For a load and COM factory check without creating a pipe or TSF thread manager:

```powershell
pwsh -File test/RustTsfHost/Verify.ps1 -Dll C:\build\rust\weasellabx64.dll
```

To verify a synthetic commit after the test session is ready:

```powershell
pwsh -File test/RustTsfHost/Verify.ps1 -KeyDll C:\build\rust\weasellabx64.dll
```

This calls the DLL's key sink directly with Enter, checks the peer receives that key, and replies with `中文`. The host asserts that the sink consumes the key and that the exact text can be read from the Windows TSF context. The peer supplies the text, so this exercises transport and editing rather than conversion, learning, or profile switching.
