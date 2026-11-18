# Weasel Rust server

`weasel-native-server` serves the Rust TIP over a local message pipe. The server runs librime 1.17.0. Each connection owns one Rime session, which the server destroys when the client disconnects. Only processes in the same Windows logon can access the pipe.

Run the real pipe smoke test in PowerShell from the repository root. The test starts and stops its own server, so stop any other Weasel Rust test server first. Use a trusted x64 `rime.dll` with the Lua plugin. The command reads that DLL and creates a new synthetic data directory.

```powershell
$dll = 'C:/Program Files/WeaselLab/weasel-lab-0.17.4-lab1/rime.dll'
$stage = Join-Path $PWD ("rust/native-server/target/smoke-" + [guid]::NewGuid())
cargo build --locked --offline --release --manifest-path rust/native-server/Cargo.toml
cargo run --locked --offline --manifest-path rust/native-server/Cargo.toml --example pipe_smoke -- ./rust/native-server/target/release/weasel-native-server.exe $dll $stage
```

The smoke test checks both solo Shift keys, ASCII pass-through, the per-app ASCII setting, Bopomofo preedit, dictionary and Lua candidates, paging, selection, and independent sessions. Its schema binds Caps Lock deliberately. The test sends the TIP's disarm message and checks that the server preserves the current mode and composition. For Windows key routing and visible candidates, use the separate register-free TIP test.

To start the server with existing staged data, pass an absolute `--data-root` containing `shared`, `user`, and a `.weasel-rust-owner` file with the text `weasel-rust-v1`. Pass the absolute DLL path as `--rime-dll`. Add `--deploy` only to compile or update the staged data before serving. Otherwise the server uses the existing build. The ready message is `Weasel Rust server ready (librime 1.17.0)`.

Use a synthetic data set or an audited copy of the shared and user data. Audit Lua and config paths for external references before starting a copied data set. The server rejects the live Rime and Weasel Lab data roots, Program Files data roots, and reparse points in the stage. The marker identifies the intended stage; it does not audit the data inside it.
