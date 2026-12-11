"""Rewrite a superset-built variant as a trie of only its nonzero keys.
usage: compact.py <variant.gram> <out.gram>"""
import sys, time
import numpy as np
from gram import save

t = time.time()
units = np.memmap(sys.argv[1], dtype="<u4", mode="r", offset=44)
vals = units[np.load("super_pos.npy")] & 0x7FFFFFFF
keep = np.flatnonzero(vals)
keys = np.load("super_keys.npy", mmap_mode="r")[keep]
print(len(keep), "keys", round(time.time() - t), "s", flush=True)
save(sys.argv[2], keys.tolist(), vals[keep].tolist())
print("saved", round(time.time() - t), "s")
