"""One-time: a trie holding every key any variant may use. Each key's leaf stores
its own index, so a variant is written by overwriting leaf values in place.
usage: prep_superset.py <layer>...
"""
import sys, time
import numpy as np
import dartsclone

t = time.time()
base = np.load("base_keys.npy")
parts = [base] + [np.load(f"layer_{name}_keys.npy") for name in sys.argv[1:]]
keys = np.unique(np.concatenate(parts))
print(len(keys), "keys", round(time.time() - t), "s", flush=True)
np.save("super_keys_index.npy", np.searchsorted(keys, base))
for name, part in zip(sys.argv[1:], parts[1:]):
    np.save(f"super_{name}_index.npy", np.searchsorted(keys, part))
trie = dartsclone.DoubleArray()
trie.build(keys.tolist(), values=list(range(len(keys))))
print("built", round(time.time() - t), "s", flush=True)
units = np.frombuffer(trie.array()[: trie.total_size()], dtype="<u4").copy()
leaves = np.flatnonzero(units >> 31)
assert len(leaves) == len(keys), (len(leaves), len(keys))
pos = np.empty(len(keys), dtype=np.int64)
pos[units[leaves] & 0x7FFFFFFF] = leaves
np.save("super_units.npy", units)
np.save("super_pos.npy", pos)
print("leaves map one-to-one onto keys;", len(units), "units", round(time.time() - t), "s")
