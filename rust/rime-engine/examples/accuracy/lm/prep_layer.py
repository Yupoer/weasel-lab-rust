"""usage: prep_layer.py <ngrams.tsv> <name>  ->  layer_<name>_{keys,counts,n}.npy + layer_<name>.pkl (median ln count per n)"""
import math, pickle, statistics, sys
import numpy as np
from gram import encode

keys, counts, ns = [], [], []
for line in open(sys.argv[1], encoding="utf-8"):
    t, c = line.rstrip("\n").split("\t")
    keys.append(encode(t)); counts.append(int(c)); ns.append(len(t))
k = np.array(keys, dtype="S24")
order = np.argsort(k, kind="stable")
name = sys.argv[2]
np.save(f"layer_{name}_keys.npy", k[order])
np.save(f"layer_{name}_counts.npy", np.array(counts, dtype=np.int64)[order])
np.save(f"layer_{name}_n.npy", np.array(ns, dtype=np.int8)[order])
by_n = {}
for c, n in zip(counts, ns):
    by_n.setdefault(n, []).append(math.log(c))
pickle.dump({n: statistics.median(v) for n, v in by_n.items()}, open(f"layer_{name}.pkl", "wb"))
print(name, len(keys))
