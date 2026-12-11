"""Turn corpus.txt into clauses with Daqian Bopomofo keystrokes.

Readings come from the Onion dictionaries in the given Rime user folder:
longest dictionary phrase first (matched from the right), then each character's most frequent reading.
phrases.chtp fills in phrases terra_pinyin lacks, such as 任何, which would
otherwise fall back to 任's first reading. A chtp phrase with several readings
(說得 shui4 / shuo1), or one missing from the essay word list (你覺, 的中), is
left to the characters, and 不/一 keep their base tone as people type them. chtp spells neutral tones as full
tones (覺得 jue2 de2), so non-initial particles get the neutral tone.
usage: python make_keys.py <rime-user-dir> corpus.txt > corpus.tsv
"""
import os
import re
import sys

KEYS = dict(zip("ㄅㄆㄇㄈㄉㄊㄋㄌㄍㄎㄏㄐㄑㄒㄓㄔㄕㄖㄗㄘㄙㄧㄨㄩㄚㄛㄜㄝㄞㄟㄠㄡㄢㄣㄤㄥㄦ",
                "1qaz2wsxedcrfv5tgbyhnujm8ik,9ol.0p;/-"))
NEUTRAL = {"的": "de", "地": "de", "得": "de", "們": "men", "了": "le", "著": "zhe", "子": "zi",
           "麼": "me", "吧": "ba", "呢": "ne", "嗎": "ma", "啦": "la", "呀": "ya"}
TONE_KEYS = {"1": " ", "2": "6", "3": "3", "4": "4", "5": "7"}
INITIALS = {"b": "ㄅ", "p": "ㄆ", "m": "ㄇ", "f": "ㄈ", "d": "ㄉ", "t": "ㄊ", "n": "ㄋ", "l": "ㄌ",
            "g": "ㄍ", "k": "ㄎ", "h": "ㄏ", "j": "ㄐ", "q": "ㄑ", "x": "ㄒ", "zh": "ㄓ", "ch": "ㄔ",
            "sh": "ㄕ", "r": "ㄖ", "z": "ㄗ", "c": "ㄘ", "s": "ㄙ"}
FINALS = {"a": "ㄚ", "o": "ㄛ", "e": "ㄜ", "eh": "ㄝ", "ai": "ㄞ", "ei": "ㄟ", "ao": "ㄠ", "ou": "ㄡ",
          "an": "ㄢ", "en": "ㄣ", "ang": "ㄤ", "eng": "ㄥ", "er": "ㄦ", "ong": "ㄨㄥ",
          "i": "ㄧ", "ia": "ㄧㄚ", "io": "ㄧㄛ", "ie": "ㄧㄝ", "iai": "ㄧㄞ", "iao": "ㄧㄠ", "iu": "ㄧㄡ",
          "iou": "ㄧㄡ", "ian": "ㄧㄢ", "in": "ㄧㄣ", "iang": "ㄧㄤ", "ing": "ㄧㄥ", "iong": "ㄩㄥ",
          "u": "ㄨ", "ua": "ㄨㄚ", "uo": "ㄨㄛ", "uai": "ㄨㄞ", "ui": "ㄨㄟ", "uei": "ㄨㄟ", "uan": "ㄨㄢ",
          "un": "ㄨㄣ", "uen": "ㄨㄣ", "uang": "ㄨㄤ", "ueng": "ㄨㄥ",
          "v": "ㄩ", "ve": "ㄩㄝ", "van": "ㄩㄢ", "vn": "ㄩㄣ"}
Y_W = {"yi": "i", "ya": "ia", "yo": "io", "ye": "ie", "yai": "iai", "yao": "iao", "you": "iou",
       "yan": "ian", "yin": "in", "yang": "iang", "ying": "ing", "yong": "iong", "yu": "v",
       "yue": "ve", "yuan": "van", "yun": "vn", "wu": "u", "wa": "ua", "wo": "uo", "wai": "uai",
       "wei": "uei", "wan": "uan", "wen": "uen", "wang": "uang", "weng": "ueng"}


def syllable_keys(code):
    body, tone = code[:-1], code[-1]
    if body in Y_W:
        initial, final = "", Y_W[body]
    else:
        initial = next((i for i in ("zh", "ch", "sh") if body.startswith(i)), body[:1])
        if initial not in INITIALS:
            initial = ""
        final = body[len(initial):]
        if initial in ("j", "q", "x") and final.startswith("u"):
            final = "v" + final[1:]
        if initial in ("zh", "ch", "sh", "r", "z", "c", "s") and final == "i":
            final = ""
    zhuyin = INITIALS.get(initial, "") + (FINALS[final] if final else "")
    return "".join(KEYS[z] for z in zhuyin) + TONE_KEYS[tone]


def weight(field):
    if not field:
        return 100.0
    return float(field.rstrip("%")) if field.endswith("%") else float(field)


def load(user_dir):
    best, ambiguous = {}, set()
    essay = {line.split("\t", 1)[0] for line in open(os.path.join(user_dir, "essay-zh-hant-mc-mixin.txt"), encoding="utf-8")}
    for name in ("terra_pinyin_onion.dict.yaml", "terra_pinyin_onion_add.dict.yaml", "phrases.chtp.dict.yaml"):
        in_body = False
        for line in open(os.path.join(user_dir, name), encoding="utf-8"):
            if line.startswith("..."):
                in_body = True
                continue
            fields = line.rstrip("\n").split("\t")
            if not in_body or line.startswith("#") or len(fields) < 2 or "(" in fields[1]:
                continue
            if not re.fullmatch(r"([a-z]+[1-5] ?)+", fields[1]):
                continue
            if name.startswith("phrases."):
                if len(fields[0]) < 2 or fields[0] not in essay:
                    continue
                w = float("-inf")
                if fields[0] in best and best[fields[0]][1] == w:
                    ambiguous.add(fields[0])
            else:
                w = weight(fields[2] if len(fields) > 2 else "")
            if fields[0] not in best or w > best[fields[0]][1]:
                best[fields[0]] = (fields[1].split(), w)
    table = {text: codes for text, (codes, _) in best.items() if text not in ambiguous}
    for text, (codes, w) in best.items():
        if w == float("-inf") and text not in ambiguous:
            table[text] = [table[ch][0] if ch in "不一" else
                           c[:-1] + "5" if i and NEUTRAL.get(ch) == c[:-1] else c
                           for i, (ch, c) in enumerate(zip(text, codes))]
    return table


def readings(clause, table, longest):
    """Longest match from the right, which splits 你覺得 as 你|覺得 rather than 你覺|得."""
    j, out = len(clause), []
    while j > 0:
        for size in range(min(longest, j), 0, -1):
            codes = table.get(clause[j - size:j])
            if codes and len(codes) == size:
                out[:0] = codes
                j -= size
                break
        else:
            raise SystemExit(f"no reading for {clause[j - 1]!r} in {clause!r}")
    return out


def main():
    table = load(sys.argv[1])
    longest = max(map(len, table))
    for line in open(sys.argv[2], encoding="utf-8"):
        for clause in re.split(r"[，。？！、；：\s]+", line.strip()):
            if clause:
                print(clause, "".join(syllable_keys(c) for c in readings(clause, table, longest)), sep="\t")


if __name__ == "__main__":
    main()
