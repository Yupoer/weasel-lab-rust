"""Twin every model key that contains a mainland spelling with its Taiwan
spelling at the same score, so the model stops choosing between spellings."""
import pickle, sys, time
import ahocorasick

D = sys.argv[1]
t = time.time()


def table(name):
    for line in open(f"{D}/{name}", encoding="utf-8"):
        if line.startswith("#") or "\t" not in line:
            continue
        k, v = line.rstrip("\n").split("\t")
        yield k, v.split()


char_st = {s: ts[0] for s, ts in table("STCharacters.txt")}
pairs = {}
for simp, trads in table("STPhrases.txt"):
    naive = "".join(char_st.get(c, c) for c in simp)
    if naive != trads[0] and len(naive) == len(trads[0]):
        pairs[naive] = trads[0]
for k, vs in table("TWPhrases.txt"):
    pairs[k] = vs[0]
for k, vs in table("TWVariants.txt"):
    if vs[0] != k:
        pairs[k] = vs[0]
for k, vs in table("TWVariantsPhrases.txt"):
    pairs[k] = vs[0]
print(len(pairs), "spelling pairs; e.g.", [(m, pairs[m]) for m in ("周末", "下周", "界面", "程序", "喫")])

automaton = ahocorasick.Automaton()
for m, tw in pairs.items():
    automaton.add_word(m, (m, tw))
automaton.make_automaton()

keys, texts, values = pickle.load(open("wx.pkl", "rb"))
print("loaded", round(time.time() - t), "s")
twins = {}
for text, v in zip(texts, values):
    if text is None:
        continue
    out, last = [], 0
    for end, (m, tw) in automaton.iter_long(text):
        start = end - len(m) + 1
        out.append(text[last:start] + tw)
        last = end + 1
    if out:
        twin = "".join(out) + text[last:]
        if twin != text and v > twins.get(twin, -1):
            twins[twin] = v
print(len(twins), "twins in", round(time.time() - t), "s")
with open("twins.tsv", "w", encoding="utf-8") as f:
    for k, v in twins.items():
        f.write(f"{k}\t{v / 10000}\n")
