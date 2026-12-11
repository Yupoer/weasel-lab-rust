# Preedit modes

The composition is shown either in the IME's own window (external, default: the document holds a one-space placeholder) or inline in the app (`style/inline_preedit: true`), and per-app overrides apply. Apps that end the composition or move the caret on their own must not break commit.

## Sub-features

- `preedit-external` default; document holds only the placeholder composition.
- `preedit-inline` `-Preedit Inline` deploys `inline_preedit: true`.
- `preedit-app-override` `-Preedit AppExternal` keeps inline globally but turns it off for the host app via `weasel.custom.yaml`.
- `preedit-app-ended` app ends composition → placeholder leaves, candidates stay, Space commits.
- `preedit-caret-moved` app moves caret to start → Space commits at the new caret.

## How to get to it (user POV)

- Settings window 外觀 → inline preedit, or edit `weasel.custom.yaml`; then type in any app.

## Driving it with Verify.ps1

Preconditions:

- Baseline preconditions in `README.md`.

- **External (default).** Run drive A. Line 1 is `app_ended_placeholder=verified caret_left_placeholder=verified`; line 2 starts `preedit=external`.
- **Inline.** Run drive A with `-Preedit Inline`. Line 2 starts `preedit=inline` and all tokens are `verified`.
- **Per-app override.** Run drive A with `-Preedit AppExternal`. Line 2 starts `preedit=external` although the global setting is inline.
- **Proof.** One evidence directory per mode; `rime/shared/weasel.yaml` and `rime/user/weasel.custom.yaml` there show which setting was deployed.

## Gotchas

- The uncooperative-app checks (line 1) only run in external mode.
- The settings window itself is not driven (it talks to the live server); this proves the deployed setting is honored, not that the UI writes it.
