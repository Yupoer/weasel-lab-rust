# Compose and commit

A user types Zhuyin keys, sees the preedit and a candidate list (dictionary and Lua candidates), and commits exactly one candidate with Space or the raw composition with Enter; Escape abandons it without changing the text.

## Sub-features

- `compose-preedit` `18` shows `ㄅㄚ`; the first key has no candidates yet.
- `compose-candidates` dictionary (`八`) and Lua (`巴`) candidates both appear.
- `compose-space` Space inserts `巴` once into the document.
- `compose-enter` Enter after 48 Zhuyin keys inserts `長句測試` once.
- `compose-escape` Escape closes the candidate list, document unchanged.
- `compose-recover` a missed refocus is recovered without losing input.

## How to get to it (user POV)

- Select 小狼毫 Rust in any desktop text field and type.

## Driving it with Verify.ps1

Preconditions:

- Baseline preconditions in `README.md`.

- **Run drive A.** `./test/RustNativeIme/Verify.ps1 -TipDll … -NativeServer … -RimeDll …` (full command in `../SKILL.md`). Output line 2 contains `long_zhuyin=verified dictionary_and_lua_candidates=verified enter_commit_once=verified space_commit_once=verified escape_cancel=verified`, and a later line `missed_refocus_recovered=verified`.
- **Engine-only cross-check (optional).** Run drive C. It prints the `ㄅㄚ` preedit and commits `巴` once from the Lua candidate.
- **Proof.** Quote those lines and the `Evidence:` directory; `artifacts.sha256` there names the tested build.

## Gotchas

- `18` is 大千 layout (`1`=ㄅ, `8`=ㄚ), not pinyin.
- The fixture has `enable_completion: false`; do not expect completion candidates.
- Drive A does not render the candidate window; "candidates appear" means the TSF candidate list object, not pixels.
