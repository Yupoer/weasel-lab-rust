# Chinese / ASCII mode switching

A bare Shift tap toggles between Zhuyin and ASCII without changing the selected Windows keyboard; with a composition open it commits the selected candidate first. Caps Lock never switches mode and never clears the composition.

## Sub-features

- `mode-left-shift` left Shift → ASCII (`英`), keys pass through.
- `mode-right-shift` right Shift → back to Zhuyin.
- `mode-commit-text` Shift with composition active commits the candidate once, then switches.
- `mode-caps` Caps Lock passes through in both modes; Shift+Caps leaves mode and composition intact.
- `mode-langbar` the TSF language bar item reports the new mode.

## How to get to it (user POV)

- Tap left or right Shift alone while typing; press Caps Lock.

## Driving it with Verify.ps1

Preconditions:

- Baseline preconditions in `README.md`. The runner patches the fixture so both Shifts are `commit_text` and Caps Lock is bound to `clear` (to prove the TIP disarms it).

- **Run drive A.** Output line 3 reads `left_shift_ascii=verified right_shift_mandarin=verified caps_passthrough_both_modes=verified shift_caps_did_not_toggle=verified shift_commit_text_once=verified language_bar_mode_text=verified`.
- **Server cross-check (optional).** Drive B checks both solo Shift keys and the Caps disarm message at the pipe level.
- **Proof.** Quote the line and the evidence directory.

## Gotchas

- The production setting lives in `installer/release/default.custom.yaml`; the fixture sets it itself, so a broken release yaml is not caught here.
- Not covered: whether Windows itself keeps 小狼毫 Rust selected after a physical Shift tap (needs `test/RegisteredRustIme` in a VM), or game behavior.
