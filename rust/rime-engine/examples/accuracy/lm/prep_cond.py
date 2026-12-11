"""Layer "subc": the subs keys scored by conditional probability of their last
character, ln c(key) - ln c(key[:-1]), instead of joint frequency. Counts are
stored as round(P * 1e6) so fast_build's ln(count) is ln P + const.
usage: prep_cond.py  (needs tw_counts.pkl and layer_subs_keys.npy)"""
import math, pickle, shutil, statistics
import numpy as np
from gram import encode

counts = pickle.load(open("tw_counts.pkl", "rb"))
keys, vals, ns = [], [], []
for n in range(2, 7):
    for t, c in counts[n].items():
        keys.append(encode(t)); ns.append(n)
        vals.append(max(1, round(c / counts[n - 1][t[:-1]] * 1e6)))
k = np.array(keys, dtype="S24")
order = np.argsort(k, kind="stable")
assert np.array_equal(k[order], np.load("layer_subs_keys.npy")), "subc keys differ from subs keys"
np.save("layer_subc_keys.npy", k[order])
np.save("layer_subc_counts.npy", np.array(vals, dtype=np.int64)[order])
np.save("layer_subc_n.npy", np.array(ns, dtype=np.int8)[order])
shutil.copy("super_subs_index.npy", "super_subc_index.npy")
by_n = {}
for v, n in zip(vals, ns):
    by_n.setdefault(n, []).append(math.log(v))
pickle.dump({n: statistics.median(v) for n, v in by_n.items()}, open("layer_subc.pkl", "wb"))
print({n: round(statistics.median(v), 2) for n, v in by_n.items()})
