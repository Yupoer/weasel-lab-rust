# Server sessions over the pipe

Each app connection gets its own Rime session in `weasel-native-server`; per-app ASCII settings, paging and selection work over the real named pipe, and only the same Windows logon can connect.

## Sub-features

- `server-ready` server deploys and prints `Weasel Rust server ready (librime 1.17.0)`.
- `server-sessions` two connections keep independent compositions.
- `server-paging` paging and selection return the right candidate.
- `server-ascii-app` per-app ASCII setting applies at session start.
- `server-caps-disarm` the TIP's disarm message preserves mode and composition.
- `server-settings-redeploy` settings persist across deployment; manual redeploy picks up edited schema and dictionary.

## How to get to it (user POV)

- Indirect: switching between two apps while composing in each.

## Driving it with pipe_smoke

Preconditions:

- Baseline preconditions in `README.md`. `WEASEL_RUST_PIPE_SUFFIX` set to a fresh value (see drive B).

- **Run drive B.** Exit code 0, and stdout contains these lines in order (librime `W…` warnings about nonexistent config files and undefined hotkeys are normal noise):
  - `Weasel Rust server ready (librime 1.17.0)`
  - `Left Shift committed 八 on an unhandled release; ASCII passed through; disarm preserved composition despite the Caps binding`
  - `Right Shift toggled independently; 18 produced ㄅㄚ, dictionary 八 and Lua 巴; paging and selection committed 巴 once; reconnect started clean`
  - `Settings and live palette persisted across deployment; inline can be turned on and off, including for an app override; an existing connection kept its first key and Shift bindings`
  - `Manual redeploy picked up the edited schema and dictionary`
  - `fixture data: <stage dir>`
- **Proof.** Copy the console output; the stage dir under `rust/native-server/target/smoke-*` holds the deployed data.

## Gotchas

- Without `WEASEL_RUST_PIPE_SUFFIX` the smoke server collides with the user's live IME pipe.
- This bypasses the TIP; report it as server-only.
