"""Write one variant by setting leaf values in the superset trie. Absent keys get 0,
which librime-octagram scores no better than a miss (0 + collocation_penalty
<= non_collocation_penalty with the default -12/-12).

spec: alpha, wx_long (factor for base keys of 3+ characters), wx_penalty (subtracted from base keys no enabled layer supports),
sources: {layer: {min_count, beta, delta, max_n, support (default true), add (default true)}},
contrast: {gamma, cap} lowers each key by gamma * min(cap, ln(rival/own)) when a
same-reading rival is more frequent in the Taiwan corpus (contrast.py)."""
import pickle
import numpy as np

LAB = __import__("os").path.dirname(__import__("os").path.abspath(__file__))
_cache = {}


def _load(name):
    # memory-mapped so parallel builders share one copy in the page cache
    if name not in _cache:
        _cache[name] = np.load(f"{LAB}/{name}.npy", mmap_mode="r")
    return _cache[name]


def build(spec, path):
    units = np.array(_load("super_units"))
    pos = _load("super_pos")
    vals = np.zeros(len(pos), dtype=np.int64)
    supported = np.zeros(len(pos), dtype=bool)
    raises = []
    med = np.zeros(8)
    for n, v in pickle.load(open(f"{LAB}/meta.pkl", "rb"))["median_score"].items():
        if n < 8:
            med[n] = v
    for layer, p in spec.get("sources", {}).items():
        tc = _load(f"layer_{layer}_counts")
        tn = _load(f"layer_{layer}_n")
        idx = _load(f"super_{layer}_index")
        medln = np.zeros(8)
        for n, v in pickle.load(open(f"{LAB}/layer_{layer}.pkl", "rb")).items():
            medln[n] = v
        keep = (tc >= p.get("min_count", 2)) & (tn <= p.get("max_n", 6))
        score = med[tn[keep]] + p.get("delta", 0) + p.get("beta", 0) * (np.log(tc[keep]) - medln[tn[keep]])
        tv = np.maximum(0, np.round(score * 10000)).astype(np.int64)
        if p.get("support", True):
            supported[idx[keep]] = True
        if p.get("add", True):
            raises.append((idx[keep], tv))
    base_idx = _load("super_keys_index")
    scale = np.where(_load("base_n") >= 3, spec.get("wx_long", 1.0), 1.0) * spec.get("alpha", 1.0)
    base = np.round(_load("base_vals") * scale).astype(np.int64)
    base -= np.where(supported[base_idx], 0, round(spec.get("wx_penalty", 0) * 10000))
    vals[base_idx] = np.maximum(0, base)
    for idx_keep, tv in raises:
        np.maximum.at(vals, idx_keep, tv)
    if "contrast" in spec:
        c = spec["contrast"]
        cidx = _load("contrast_idx")
        drop = np.round(c["gamma"] * np.minimum(c.get("cap", 99), _load("contrast_logratio")) * 10000).astype(np.int64)
        vals[cidx] = np.maximum(0, vals[cidx] - drop)
    units[pos] = np.uint32(1 << 31) | vals.astype(np.uint32)
    with open(path, "wb") as f:
        f.write(b"Rime::Grammar/1.0".ljust(32, b"\0"))
        f.write(np.array([0, len(units), 4], dtype="<u4").tobytes())
        f.write(units.tobytes())
