"""Count 2..6 character strings in tw_runs.txt; keep those seen at least twice."""
import collections, pickle, sys, time

t = time.time()
runs = open(sys.argv[1], encoding="utf-8").read().split("\n")
counts = {}
for n in range(1, 7):
    c = collections.Counter()
    for r in runs:
        for i in range(len(r) - n + 1):
            c[r[i:i + n]] += 1
    counts[n] = {k: v for k, v in c.items() if v >= 2}
    print(n, len(c), "distinct,", len(counts[n]), "kept", round(time.time() - t), "s", flush=True)
    del c
pickle.dump(counts, open(sys.argv[2], "wb"))
