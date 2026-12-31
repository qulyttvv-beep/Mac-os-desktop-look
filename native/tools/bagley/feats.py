# Text -> what the model looks at. The same steps, to the bit, are in src/bagley/model.rs.
import unicodedata

import numpy as np

BITS = 14
B = 1 << BITS  # rows of the embedding table
M = 0xFFFFFFFF
WORDS, LETTERS = 32, 24  # more of a sentence is not looked at

FOLD = {"đ": "d", "ß": "ss", "æ": "ae", "ø": "o", "ł": "l", "œ": "oe", "×": "*", "÷": "/", "–": "-", "—": "-", "−": "-", "‑": "-"}
for _c in "áàâäãåāăąčćçĉċďèéêëēėęěĝğġģĥìíîïīįıĵķĺļľñńņňòóôöõōőŕŗřśŝşšţťùúûüũūŭůűųŵýŷÿźżž":
    FOLD[_c] = {"ı": "i"}.get(_c) or unicodedata.normalize("NFD", _c)[0]


def normalize(text):
    """Lower case, no diacritics, only letters, numbers as zeros, a few signs, one space between."""
    cs = []
    for ch in text.lower():
        cs.extend(FOLD.get(ch, ch))
    out = []
    n = len(cs)
    alnum = lambda c: "a" <= c <= "z" or "0" <= c <= "9"
    digit = lambda c: "0" <= c <= "9"
    for i, c in enumerate(cs):
        if alnum(c):
            out.append(c)
        elif c in "'’‘`´\u0301\u030c":
            continue
        elif c in "+*/%^=":
            out.extend((" ", c, " "))
        elif c in ".,:":
            a = cs[i - 1] if i else " "
            b = cs[i + 1] if i + 1 < n else " "
            if c == "." and alnum(a) and alnum(b):
                out.append(".")
            elif c != "." and digit(a) and digit(b):
                out.append("." if c == "," else ":")
            else:
                out.append(" ")
        elif c == "-":
            j = i - 1
            while j >= 0 and cs[j] == " ":
                j -= 1
            k = i + 1
            while k < n and cs[k] == " ":
                k += 1
            if j >= 0 and k < n and (digit(cs[j]) or cs[j] == ")") and (digit(cs[k]) or cs[k] == "("):
                out.extend((" ", "-", " "))
            else:
                out.append(" ")
        else:
            out.append(" ")
    # 5min -> 0 min, every digit a zero, hallooo -> halo
    t, run, last = [], 0, ""
    for c in out:
        if digit(c):
            if last and "a" <= last <= "z":
                t.append(" ")
            t.append("0")
            last, run = "0", 0
            continue
        if "a" <= c <= "z":
            if last == "0":
                t.append(" ")
                run = 0
            run = run + 1 if c == last else 1
            if run == 3:
                t.pop()
            elif run < 3:
                t.append(c)
            last = c
            continue
        t.append(c)
        last, run = c, 0
    ws = "".join(t).split()
    return " ".join(w[:LETTERS] for w in ws[:WORDS])


OFF, PRIME, WOFF = 0x811C9DC5, 0x01000193, 0x5BD1E995


def mix(h):
    h ^= h >> 16
    h = h * 0x85EBCA6B & M
    h ^= h >> 13
    h = h * 0xC2B2AE35 & M
    return h ^ (h >> 16)


_cache = {}


def word(w):
    """(hash of the word, its features): its pieces of 2 to 5 letters with the ends marked, and itself."""
    got = _cache.get(w)
    if got:
        return got
    b = ("<" + w + ">").encode()
    f = []
    for i in range(len(b) - 1):
        h = (OFF ^ b[i]) * PRIME & M
        for j in range(i + 1, min(i + 5, len(b))):
            h = (h ^ b[j]) * PRIME & M
            f.append(mix(h) & (B - 1))
    h = WOFF
    for c in w.encode():
        h = (h ^ c) * PRIME & M
    f.append(mix(h) & (B - 1))
    got = (h, f)
    _cache[w] = got
    return got


def features(norm):
    """Rows of the table for a normalized sentence: every word's, and one per pair of neighbours."""
    f, prev = [], 1
    for w in norm.split():
        h, fs = word(w)
        f += fs
        f.append(mix((prev * 0x9E3779B1 + h) & M) & (B - 1))
        prev = h
    f.append(mix((prev * 0x9E3779B1 + 2) & M) & (B - 1))
    return f


def table(sentences):
    """All of them one after the other, and where each begins."""
    fs = [features(normalize(s)) for s in sentences]
    off = np.zeros(len(fs) + 1, np.int64)
    off[1:] = np.cumsum([len(f) for f in fs])
    flat = np.fromiter((x for f in fs for x in f), np.uint16 if BITS <= 16 else np.int32, off[-1])
    return flat, off


if __name__ == "__main__":
    for s in ["Čestitam, Đuro!", "7:30 i 1,5 kg", "wi-fi", "youtube.com", "5min", "hallooo", "(3+4)*2 - 1", "what's up?", "cs2 www.index.hr", "20 -5"]:
        print(repr(s), "->", repr(normalize(s)), len(features(normalize(s))))
