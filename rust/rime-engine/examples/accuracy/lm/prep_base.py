"""One-time: sorted numpy arrays for the base (wanxiang + spelling twins) and the Taiwan n-gram layer."""
import math, pickle, statistics
import numpy as np
from gram import encode, SCALE

keys, texts, values = pickle.load(open("wx.pkl", "rb"))
wx = {}
for k, v in zip(keys, values):
    wx[k] = v
for line in open("twins.tsv", encoding="utf-8"):
    t, s = line.rstrip("\n").split("\t")
    k, v = encode(t), round(float(s) * SCALE)
    if v > wx.get(k, -1):
        wx[k] = v
sample = list(zip(texts[::50], values[::50]))
del keys, values, texts
bk = np.array(sorted(wx), dtype="S24")
bv = np.array([wx[k] for k in bk.tolist()], dtype=np.int64)
assert max(map(len, wx)) <= 24
np.save("base_keys.npy", bk); np.save("base_vals.npy", bv)
by_len = {}
for t, v in sample:
    if t and "$" not in t:
        by_len.setdefault(len(t), []).append(v / SCALE)
counts = pickle.load(open("tw_counts.pkl", "rb"))
tk, tc, tn = [], [], []
for n in range(2, 7):
    for t, c in counts[n].items():
        tk.append(encode(t)); tc.append(c); tn.append(n)
order = np.argsort(np.array(tk, dtype="S24"), kind="stable")
np.save("tw_keys.npy", np.array(tk, dtype="S24")[order])
np.save("tw_counts.npy", np.array(tc, dtype=np.int64)[order])
np.save("tw_n.npy", np.array(tn, dtype=np.int8)[order])
meta = {"median_score": {n: statistics.median(s) for n, s in by_len.items()},
        "median_ln": {n: statistics.median(math.log(c) for c in counts[n].values()) for n in counts}}
pickle.dump(meta, open("meta.pkl", "wb"))
print(len(bk), "base keys,", len(tk), "taiwan n-grams")
