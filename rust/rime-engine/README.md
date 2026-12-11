# Rust Rime engine adapter

`Engine` opens the Windows `rime.dll` through the [librime 1.17.0 C API](https://github.com/rime/librime/blob/1.17.0/src/rime_api.h). It runs one librime instance per process. Each `Session` owns its Rime session, returns whether it handled a key, and copies preedit, candidates and commits into Rust values. This package replaces the application-side engine adapter. It still uses librime to interpret Rime schemas, dictionaries and Lua.

Run the probe from the repository root in PowerShell. Use the absolute path to a trusted x64 librime 1.17.0 build with the Lua plugin. The second path must be new. The probe creates all shared and user data under that directory and never opens the installed dictionaries or profile.

```powershell
$dll = 'C:/Program Files/WeaselLab/weasel-lab-0.17.4-lab1/rime.dll'
$run = "rust/rime-engine/target/probe-$([guid]::NewGuid())"
cargo run --manifest-path rust/rime-engine/Cargo.toml --offline --release --example probe -- $dll $run
```

The two fixture schemas differ only in how they handle left Shift. `commit_text` turns on Rime's internal ASCII mode and passes the next Latin key through. `noop` leaves the session in Chinese mode. In that session, typing `18` shows `ㄅㄚ`. Rime returns `八` from the fixture dictionary and `巴` from its Lua translator. Selecting the Lua candidate commits `巴` once.

This probe verifies the engine boundary. It does not select a Windows profile, register an IME, exercise the full `bo_mixin` schemas, or test a game.

## Redeploy timing

`deploy_timing` compares `Engine::deploy_changes` with librime's full deploy on a copy of real data. Copy `shared` and `user` (without the `*.userdb` folders, which the running server locks) to a new folder under `target`. The example edits files in that copy, so never point it at live data. After each scenario it runs librime's own full deploy and reports which prisms that deploy rebuilt; an empty list means librime accepted the result. The scenarios edit bo_mixin (洋蔥注音) files.

```powershell
cargo run --release --manifest-path rust/rime-engine/Cargo.toml --example deploy_timing -- 'C:\Program Files\WeaselRustLab\rime.dll' rust/rime-engine/target/deploy-stage
```
