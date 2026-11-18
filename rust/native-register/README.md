# Register the Rust TIP in a disposable Windows VM

The default build of `weasel-native-register` only prints a plan. The optional `disposable-vm` feature adds machine registration for a native x64 Windows 10 (1709 or newer) or Windows 11 guest. A second account on the host does not isolate machine registration. Keep the write commands in a disposable VM with a checkpoint and a single test sign-in.

## Check a staged package

Stage the trusted x64 and x86 builds of `weasel_rust_tip.dll` from `rust/native-tip` at these relative paths:

```text
WeaselRustLab/
  .weasel-rust-registration
  x64/weasel_rust_tip.dll
  x86/weasel_rust_tip.dll
```

Write exactly `weasel-rust-registration-v1` to `.weasel-rust-registration`, with no newline or byte-order mark. The marker identifies the layout. It does not authenticate the build. Keep the two DLLs from the same build revision.

From the repository root, run:

```powershell
cargo run --offline --locked --manifest-path rust/native-register/Cargo.toml -- plan 'C:\staging\WeaselRustLab'
```

The plan checks the marker and the architecture fields in each DLL's PE header. It never loads the DLLs. It lists the staged paths, the exact COM keys, and the TSF profile and categories. Run it again at the final location in the guest to review the actual registration paths. The plan does not inspect existing profiles or test TSF activation.

## Register and test in the guest

1. Take a VM checkpoint. Record the test account's selected and default keyboards. Keep the guest's host folders and production Rime data out of the test.
2. In the guest, use an administrator to stage the trusted package at `Program Files\WeaselRustLab` in the native x64 Program Files folder. Keep the Program Files permissions on the new directory. Do not use links or junctions in the package path.
3. Build the registration tool with `cargo build --offline --locked --manifest-path rust/native-register/Cargo.toml --features disposable-vm` in an x64 developer environment. Use the executable built with the feature for the remaining guest commands.
4. Run `weasel-native-register.exe plan '<guest Program Files>\WeaselRustLab'` to review the final paths. From an elevated console in the same test account, run `weasel-native-register.exe register-vm`. It refuses any existing registration for the Rust CLSID in the machine catalog or the current account.
5. In a normal console for the test account, start `weasel-native-server.exe --rime-dll '<trusted absolute librime DLL>' --data-root '<absolute isolated data root>'`. The data root is separate from the Program Files package. It has `shared` and `user` directories and the `.weasel-rust-owner` marker with `weasel-rust-v1`. Supply `--deploy` on the first start if the data was not deployed. Use synthetic or copied test data. Registration does not start the server or read the data root.
6. If needed, add **小狼毫 Rust** under **Chinese (Traditional, Taiwan)** in the guest's language options. Select it as the current keyboard for the test; leave the default alone. Try composition and candidate selection in both x64 and x86 desktop text apps. Verify bare Shift changes Rime's input mode without changing the selected keyboard, and verify normal Shift shortcuts.

For an existing registration, replace both TIP DLLs before running `weasel-native-register.exe update-tray-vm` elevated. The command adds the System Tray category for the existing Rust profile without changing keyboard selection. To restore the original category state for a rollback, use `update-tray-vm --remove`.

## Remove registration in the guest

Select your previous keyboard and remove **小狼毫 Rust** from the guest test account's keyboard list. Close the test apps and stop the Rust server from its console. Run `weasel-native-register.exe unregister-vm` elevated in the same account. It checks both COM entries against the package before removing those COM entries, the TSF profile, and its categories. It leaves files and Rime data in place. Verify the previous keyboard is still available and remains the default.

If an OS call fails after some changes, use the guest checkpoint to recover. The two registry views and the TSF API are separate writes. The tool deliberately refuses partially registered or foreign state rather than guessing what to remove.

The tool uses Microsoft's [TSF registration APIs](https://learn.microsoft.com/en-us/windows/win32/tsf/text-service-registration), [disabled-by-default profile registration](https://learn.microsoft.com/en-us/windows/win32/api/msctf/nf-msctf-itfinputprocessorprofilemgr-registerprofile), and [separate COM registry views](https://learn.microsoft.com/en-us/windows/win32/winprog64/shared-registry-keys). It does not call Windows profile activation or default selection APIs. The x64 and x86 desktop paths can be tested with this package. It provides no ARM64 package, startup integration, or system installer.
