# Weasel Rust verification map

Maintained source for verifying what a person typing with Weasel Rust sees. Read this index, then use the matching feature file as the recipe. Commands and drives (A/B/C) are defined in `../SKILL.md`.

## Baseline preconditions

- Doctor in `../SKILL.md` is healthy: `rime.dll` present, MSVC found, release TIP and server built after the last source edit, no leftover test servers.
- Every drive deploys its own synthetic data root and private pipe. Never drive the live server from `C:\Program Files\WeaselRustLab`.
- The fixture is the 大千 Zhuyin probe schema from `rust/rime-engine/examples/fixtures`: `18` → `ㄅㄚ`, dictionary candidate `八`, Lua candidate `巴`.

## Driving conventions

- Keys go through the TIP key sink (drive A) or the pipe protocol (drive B); no desktop key injection, no profile selection.
- Treat each `=verified` token as the assertion; the scripts throw on any mismatch.
- Run x64 by default; x86 only when the change touches the 32-bit TIP.

## Proof and skip reporting

- Report the drive, its evidence directory, and the `=verified` lines it printed.
- A feature verified only by drive B or C is reported as "server/engine only", not as IME behavior.
- Name what was not covered: candidate window rendering, tray, settings window, registered profile, physical keys, games.

## Features

| File | Feature | Drive |
| --- | --- | --- |
| `compose-and-commit.md` | Type Zhuyin, see candidates, commit once, cancel | A (+B, C) |
| `mode-switching.md` | Shift / Caps Lock Chinese–ASCII switching | A (+B) |
| `preedit-modes.md` | External vs inline preedit, uncooperative apps | A with `-Preedit` |
| `server-sessions.md` | Independent sessions, per-app ASCII, paging over the pipe | B |
