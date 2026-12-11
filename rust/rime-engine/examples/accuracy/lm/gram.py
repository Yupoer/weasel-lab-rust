"""Read and edit librime-octagram .gram files (darts-clone double array).

Key layout follows librime-octagram gram_encoding.cc; a leaf value is
round(log(frequency) * 10000).
"""
import struct
import numpy as np

HEADER = 44
SCALE = 10000


def encode(text):
    out = bytearray()
    for ch in text:
        u = ord(ch)
        if u < 0x80:
            out.append(u or 0xE0)
        elif 0x4000 <= u < 0xA000:
            if u & 0xFF == 0:
                out += bytes([0xE1, (u >> 8) + 0x40])
            else:
                out += bytes([(u >> 8) + 0x40, u & 0xFF])
        else:
            bits = 32
            while bits > 0 and u & 0xFE000000 == 0:
                bits -= 7
                u = (u << 7) & 0xFFFFFFFF
            n = (bits + 6) // 7
            out.append(0xE0 | n)
            for _ in range(n):
                out.append(((u >> 25) & 0x7F) | 0x80)
                u = (u << 7) & 0xFFFFFFFF
    return bytes(out)


class Gram:
    def __init__(self, path, mode="r"):
        head = open(path, "rb").read(HEADER)
        assert head.startswith(b"Rime::Grammar/"), "not a gram file"
        size = struct.unpack_from("<I", head, 36)[0]
        self.units = np.memmap(path, dtype="<u4", mode=mode, offset=HEADER, shape=(size,))

    @staticmethod
    def _offset(unit):
        return (unit >> 10) << ((unit & (1 << 9)) >> 6)

    def leaf(self, text):
        """Index of the value unit for `text`, or None."""
        units = self.units
        node = 0
        unit = int(units[0])
        for c in encode(text):
            node ^= self._offset(unit) ^ c
            unit = int(units[node])
            if unit & ((1 << 31) | 0xFF) != c:
                return None
        if not (unit >> 8) & 1:
            return None
        return node ^ self._offset(unit)

    def score(self, text):
        i = self.leaf(text)
        return None if i is None else (int(self.units[i]) & 0x7FFFFFFF) / SCALE

    def set_score(self, text, value):
        i = self.leaf(text)
        assert i is not None, f"{text} is not in the model"
        self.units[i] = (1 << 31) | max(0, round(value * SCALE))

    def scale_all(self, factor):
        units = self.units
        leaves = (units & np.uint32(1 << 31)) != 0
        values = (units[leaves] & np.uint32(0x7FFFFFFF)).astype(np.float64)
        units[leaves] = np.uint32(1 << 31) | np.round(values * factor).astype(np.uint32)
        return int(leaves.sum())


def decode(raw):
    out, i = [], 0
    while i < len(raw):
        b = raw[i]
        if b < 0x80:
            out.append(chr(b)); i += 1
        elif b == 0xE0:
            out.append("\0"); i += 1
        elif b == 0xE1:
            out.append(chr((raw[i + 1] - 0x40) << 8)); i += 2
        elif b & 0xF0 == 0xE0:
            n, u = b & 0x0F, 0
            for k in range(n):
                u = (u << 7) | (raw[i + 1 + k] & 0x7F)
            out.append(chr(u >> 3)); i += n + 1
        else:
            out.append(chr(((b - 0x40) << 8) | raw[i + 1])); i += 2
    return "".join(out)


def dump(units):
    """Every (key, raw value) in a darts-clone array, expanded level by level
    from the root, so subtrees that darts-clone shares are walked once per key."""
    n = len(units)
    u = np.asarray(units, dtype=np.uint32)
    idx = np.arange(n, dtype=np.uint32)
    label = (u & 0xFF).astype(np.uint8)
    base = idx ^ ((u >> 10) << ((u & 512) >> 6))
    child = np.flatnonzero(((u >> 31) == 0) & (label != 0)).astype(np.uint32)
    parent_base = child ^ label[child]
    order = np.argsort(parent_base, kind="stable")
    child, parent_base = child[order], parent_base[order]
    frontier = np.zeros(1, dtype=np.uint32)
    prefix = np.zeros((1, 0), dtype=np.uint8)
    keys, values = [], []
    while len(frontier):
        b = base[frontier]
        has_leaf = ((u[frontier] >> 8) & 1).astype(bool)
        for row, v in zip(prefix[has_leaf], u[b[has_leaf]] & 0x7FFFFFFF):
            keys.append(row.tobytes())
            values.append(int(v))
        lo = np.searchsorted(parent_base, b, "left")
        hi = np.searchsorted(parent_base, b, "right")
        counts = hi - lo
        if not counts.sum():
            break
        starts = np.repeat(lo - np.cumsum(counts) + counts, counts)
        picks = starts + np.arange(counts.sum())
        frontier = child[picks]
        prefix = np.hstack([np.repeat(prefix, counts, axis=0), label[frontier][:, None]])
    return keys, np.asarray(values, dtype=np.uint32)


def save(path, keys, values):
    """Build and write a gram file; keys are encoded bytes, values raw ints."""
    import dartsclone
    order = sorted(range(len(keys)), key=keys.__getitem__)
    trie = dartsclone.DoubleArray()
    trie.build([keys[i] for i in order], values=[int(values[i]) for i in order])
    image = trie.array()
    with open(path, "wb") as f:
        f.write(b"Rime::Grammar/1.0".ljust(32, b"\0"))
        f.write(struct.pack("<III", 0, trie.size(), 4))
        f.write(image[: trie.total_size()])
