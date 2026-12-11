import pickle, random, sys, time
from gram import Gram, dump, decode

def text_of(key):
    try:
        return decode(key)
    except (IndexError, ValueError):
        return None

t = time.time()
g = Gram(sys.argv[1])
keys, values = dump(g.units)
texts = [text_of(k) for k in keys]
print(len(keys), "keys,", texts.count(None), "undecodable, in", round(time.time() - t), "s")
for i in random.sample(range(len(keys)), 3000):
    if texts[i] is not None:
        assert g.score(texts[i]) == values[i] / 10000, (texts[i], values[i])
print("3000 random keys round-trip through lookup")
pickle.dump((keys, texts, values.tolist()), open(sys.argv[2], "wb"))
