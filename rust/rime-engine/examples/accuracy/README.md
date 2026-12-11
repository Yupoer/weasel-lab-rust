# Typing accuracy harness and Taiwan grammar model

`accuracy` types each clause of a corpus into librime as Daqian Bopomofo keys,
scores the first candidate against the target, then corrects the clause the
way a user would (picking candidates segment by segment), so later clauses
see what the user dictionary learned.

```
cargo build --offline --release --example accuracy
accuracy <rime.dll> <shared> <user> <corpus.tsv> <schema> <passes> <deploy|deployed> <keys-after-each-clause|->
```

`make_keys.py <rime-user-dir> corpus.txt > corpus.tsv` turns sentences into
keys from the Onion dictionaries (terra_pinyin, then phrases.chtp for phrases
it lacks; see the docstring for the neutral-tone and 不/一 rules).

Corpora: `dev.tsv` = `corpus.tsv` + `holdout.tsv` (1686 characters) and
`test.tsv` (2412) were used for tuning. `final.tsv` (1051) was written after
tuning ended and scored once; four clauses shared with dev/test were dropped
from it, so regenerating it from `final.txt` brings them back.

## Results on `final.tsv` (schema `bo_mixin2`, "，" typed after each clause)

| model | character accuracy |
| --- | --- |
| no grammar model (before) | 95.72% |
| Wanxiang + Taiwan spelling twins | 98.76% |
| `weasel-tw` (deployed) | 98.76% (99.00% on dev + test) |

Of the 13 remaining errors, 3 are 她/他 and 1 is 念/唸, which the keys cannot
decide.

## Building the model (`lm/`)

The base is the Wanxiang Traditional Chinese octagram model
(`wanxiang-lts-zh-hant.gram`). librime-octagram scores a hit by the stored
value and a miss by a fixed penalty, and Wanxiang's values mostly track key
length, so a long collocation beats a correct dictionary word. The variant
deployed as `weasel-tw`:

1. `twins.py`: every key containing a mainland spelling (OpenCC ST/TW tables)
   gets its Taiwan twin at the same score.
2. `prep_cond.py`: n-grams from Taiwan subtitles (OPUS OpenSubtitles zh_TW +
   TED2020) scored by the conditional probability of their last character.
3. `contrast.py`: a key loses `gamma * min(cap, ln(rival/own))` when a key with
   the same reading is more frequent in the Taiwan corpus (人和 vs 任何).
4. `wx_long`: Wanxiang keys of 3+ characters scaled by 0.9.

Spec: `{"sources": {"subc": {"min_count": 3, "beta": 1, "delta": 0}},
"contrast": {"gamma": 4, "cap": 2}, "wx_long": 0.9}`.

One-time preparation, in order: `dump_model.py` (wx.pkl), `twins.py`,
`prep_corpus.py`, `count_ngrams.py` (tw_counts.pkl) and `ngram/` (n-gram tsv),
`prep_bos.py`, `prep_layer.py`, `prep_base.py`, `prep_superset.py`,
`prep_cond.py`, `contrast.py`. Then `make_ws.py` clones a deployed workspace
`ws1` (Rime shared/user with `lab.custom.yaml` as `bo_mixin2.custom.yaml`) and
`pipeline.py <variants.json> [builders] [corpus.tsv]` builds variants in place
in one superset trie (about 10 s each) and scores them in parallel workspaces
(about 40 s each on dev). `compact.py` rewrites the chosen variant as a trie of
its nonzero keys for deployment.

Deploy: copy the gram to `%LOCALAPPDATA%\WeaselRustLab\runtime\user\weasel-tw.gram`,
add `bo_mixin2.custom.yaml` with `grammar/language: weasel-tw` and the other
`lab.custom.yaml` settings, and redeploy.
