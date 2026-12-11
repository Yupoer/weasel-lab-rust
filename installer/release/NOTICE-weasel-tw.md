# weasel-tw.gram

A derived octagram language model, built with the tools in `rust/rime-engine/examples/accuracy/lm`.

- Base: the Wanxiang Traditional Chinese model (`wanxiang-lts-zh-hant.gram`) from
  https://github.com/amzxyz/RIME-LMDG, licensed CC BY 4.0. Its scores were rescaled and extended.
- Spelling variants come from the OpenCC conversion tables (Apache-2.0).
- Taiwan word statistics were counted from OPUS OpenSubtitles v2024 zh_TW and TED2020 zh_tw. Only n-gram
  scores derived from them are in the model, not the text.
