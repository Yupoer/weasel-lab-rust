"""Keep Traditional Chinese runs from the Taiwan corpora, one run per line.

usage: prep_corpus.py <corpus-dir> <out.txt> <in.txt.gz>...
"""
import gzip, re, sys

D = sys.argv[1]
simplified_only = set()
traditional = set()
for line in open(f"{D}/STCharacters.txt", encoding="utf-8"):
    if line.startswith("#") or "\t" not in line:
        continue
    s, t = line.rstrip("\n").split("\t")
    traditional.update(t.split())
    if s not in t.split():
        simplified_only.add(s)
simplified_only -= traditional
runs = re.compile(r"[㐀-鿿豈-﫿]+")
kept = dropped = chars = 0
with open(f"{D}/{sys.argv[2]}", "w", encoding="utf-8") as out:
    for name in sys.argv[3:]:
        for line in gzip.open(f"{D}/{name}", "rt", encoding="utf-8"):
            if simplified_only.intersection(line):
                dropped += 1
                continue
            kept += 1
            for run in runs.findall(line):
                out.write(run + "\n")
                chars += len(run)
print(f"kept {kept} lines, dropped {dropped} with simplified-only characters, {chars} characters")
