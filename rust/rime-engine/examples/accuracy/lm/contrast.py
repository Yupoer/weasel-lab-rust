"""For every 2..4 character key, the log of how much more often the Taiwan corpus
uses its strongest same-reading rival. librime only confuses strings that share
a reading, so only those rivals count.
usage: contrast.py <rime-user-dir>  ->  contrast_idx.npy, contrast_logratio.npy (superset indices)
"""
import itertools, math, os, pickle, re, sys, time
import numpy as np
from gram import encode

t = time.time()
readings = {}
for name in ("terra_pinyin_onion.dict.yaml", "terra_pinyin_onion_add.dict.yaml"):
    body = False
    for line in open(os.path.join(sys.argv[1], name), encoding="utf-8"):
        if line.startswith("..."):
            body = True
            continue
        f = line.rstrip("\n").split("\t")
        if not body or len(f) < 2 or len(f[0]) != 1 or not re.fullmatch(r"[a-z]+[1-5]", f[1]):
            continue
        if len(f) > 2 and f[2].endswith("%") and float(f[2][:-1]) < 1:
            continue
        readings.setdefault(f[0], set()).add(f[1])


def reading_keys(text):
    sets = [readings.get(c) for c in text]
    if not all(sets) or math.prod(len(s) for s in sets) > 16:
        return []
    return [" ".join(r) for r in itertools.product(*sets)]


counts = pickle.load(open("tw_counts.pkl", "rb"))
best = {}
for n in (2, 3, 4):
    for text, c in counts[n].items():
        for r in reading_keys(text):
            if c > best.get(r, ("", 0))[1]:
                best[r] = (text, c)
print(len(best), "reading groups", round(time.time() - t), "s", flush=True)

keys, texts, values = pickle.load(open("wx.pkl", "rb"))
del keys, values
pool = {t for t in texts if t and 2 <= len(t) <= 4}
del texts
for n in (2, 3, 4):
    pool.update(counts[n])
print(len(pool), "keys to compare", round(time.time() - t), "s", flush=True)
out_t, out_r = [], []
for text in pool:
    own = counts[len(text)].get(text, 0)
    rival = max((best[r][1] for r in reading_keys(text) if r in best and best[r][0] != text), default=0)
    if rival > own:
        out_t.append(text)
        out_r.append(math.log((rival + 1) / (own + 1)))
print(len(out_t), "keys lose to a same-reading rival", round(time.time() - t), "s", flush=True)
enc = np.array([encode(x) for x in out_t], dtype="S24")
if not os.path.exists("super_keys.npy"):
    parts = [np.load("base_keys.npy")] + [np.load(f"layer_{n}_keys.npy") for n in ("subs", "cc", "bos_subs", "bos_cc")]
    np.save("super_keys.npy", np.unique(np.concatenate(parts)))
superset = np.load("super_keys.npy", mmap_mode="r")
pos = np.searchsorted(superset, enc)
ok = superset[np.minimum(pos, len(superset) - 1)] == enc
np.save("contrast_idx.npy", pos[ok])
np.save("contrast_logratio.npy", np.array(out_r, dtype=np.float32)[ok])
for w in ("教我", "人和", "在說", "隻手機", "圓形", "計包裹", "設計的", "在離開", "在買"):
    i = out_t.index(w) if w in out_t else None
    print(w, None if i is None else round(out_r[i], 2))
print("done", round(time.time() - t), "s")
