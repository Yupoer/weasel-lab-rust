"""Clause-start n-grams: every run in a runs file starts a clause.
usage: prep_bos.py <runs.txt> <out.tsv> <min-count>
Writes `P<prefix>\tcount` for each punctuation P librime may see as the preceding commit."""
import collections, sys

PUNCT = "，。！？、；："
c = collections.Counter()
for run in open(sys.argv[1], encoding="utf-8"):
    run = run.rstrip("\n")
    for n in range(1, min(4, len(run)) + 1):
        c[run[:n]] += 1
with open(sys.argv[2], "w", encoding="utf-8") as f:
    for k, v in c.items():
        if v >= int(sys.argv[3]):
            for p in PUNCT:
                f.write(f"{p}{k}\t{v}\n")
print(sum(1 for v in c.values() if v >= int(sys.argv[3])), "prefixes")
