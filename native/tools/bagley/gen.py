# Makes Bagley's training sentences out of the templates: hr.txt and en.txt (things he does),
# hr_unknown.txt and en_unknown.txt (things he does not), with the lists of words.py.
#   python gen.py 30 [intent]     shows 30 of them
import os
import random
import sys

import words as W

HERE = os.path.dirname(os.path.abspath(__file__))
R = random.Random(7)
pick = W.pick


# ---------- the templates ----------
def split_top(s, sep="|"):
    out, depth, cur = [], 0, ""
    for ch in s:
        if ch in "{[<":
            depth += 1
        elif ch in "}]>":
            depth -= 1
        if ch == sep and depth == 0:
            out.append(cur)
            cur = ""
        else:
            cur += ch
    out.append(cur)
    return out


CLOSE = {"{": "}", "[": "]", "<": ">"}


def parse(s):
    """A template as a list of parts: text, ("alt", parts..), ("opt", ..), ("verb", ..), ("var", name)."""
    out, i, text = [], 0, ""
    while i < len(s):
        ch = s[i]
        if ch in "{[<":
            depth, j = 0, i
            while True:
                if s[j] in "{[<":
                    depth += 1
                elif s[j] in "}]>":
                    depth -= 1
                    if depth == 0:
                        break
                j += 1
            assert s[j] == CLOSE[ch], s
            if text:
                out.append(text)
                text = ""
            opts = [parse(o) for o in split_top(s[i + 1 : j])]
            out.append(({"{": "alt", "[": "opt", "<": "verb"}[ch], opts))
            i = j + 1
        elif ch == "$":
            j = i + 1
            while j < len(s) and (s[j].isalnum() or s[j] == "_"):
                j += 1
            if text:
                out.append(text)
                text = ""
            out.append(("var", s[i + 1 : j]))
            i = j
        else:
            text += ch
            i += 1
    if text:
        out.append(text)
    return out


def load(name):
    lists, rows, intent = {}, [], None
    for line in open(os.path.join(HERE, name), encoding="utf-8"):
        line = line.strip()
        if not line or line.startswith(";"):
            continue
        if line.startswith("$") and " = " in line:
            k, v = line[1:].split(" = ", 1)
            lists[k] = parse(v)
        elif line.startswith("@"):
            intent = line[1:]
        else:
            rows.append((intent, parse(line), line))
    return lists, rows


def size(parts, lists):
    """How many sentences a template can make, about."""
    n = 1.0
    for p in parts:
        if isinstance(p, str):
            continue
        kind, v = p
        if kind == "var":
            n *= size(lists[v], lists) if v in lists else 40
        elif kind == "opt":
            n *= 1 + sum(size(o, lists) for o in v)
        elif kind == "verb":
            n *= len(v) * 1.5
        else:
            n *= sum(size(o, lists) for o in v)
        if n > 1e6:
            return 1e6
    return n


VERBS = {}
for _l in open(os.path.join(HERE, "verbs.txt"), encoding="utf-8"):
    if "|" in _l and not _l.startswith(";"):
        a, b, c = [x.strip() for x in _l.split("|")]
        VERBS[a] = (b, c)


# ---------- what the templates leave open ----------
def feminine(s):
    """kupio novi auto -> kupila novi auto; otisao -> otisla: only the first word, and a second participle."""
    ws = s.split()
    irregular = {"dosao": "dosla", "otisao": "otisla", "nasao": "nasla", "pao": "pala", "isao": "isla", "rekao": "rekla", "zapeo": "zapela", "poceo": "pocela", "sreo": "srela", "umro": "umrla"}
    w = ws[0]
    if w in irregular:
        w = irregular[w]
    elif w.endswith("io") or w.endswith("ao") or w.endswith("uo") or w.endswith("eo"):
        w = w[:-1] + "la"
    ws[0] = w
    return " ".join(ws)


def var(name, lang, lists):
    hr = lang == "hr"
    if name in lists:
        return None
    if name == "app":
        a = W.app()
        return W.acc(a) if hr else a
    if name == "app_g":
        return W.gen_(W.app())
    if name == "app_l":
        return W.loc_(W.app())
    if name == "app_i":
        return W.ins_(W.app())
    if name == "newapp":
        return W.newapp()
    if name == "game":
        g = pick(W.GAMES)
        return W.acc(g) if hr else ("a game" if g == "igru" else g)
    if name == "num":
        return W.num()
    if name == "numw":
        return W.numw(lang)
    if name == "n10":
        return W.n10(lang)
    if name == "big":
        return W.big()
    if name == "expr":
        return W.expr(lang)
    if name in ("un", "ua", "ub", "ub_g"):
        return W.unit(name, lang)
    if name == "q":
        return W.q(lang)
    if name == "media":
        return W.media(lang)
    if name == "artist":
        return pick(W.ARTISTS)
    if name == "songname":
        return pick(W.SONGS)
    if name == "genre":
        return pick(W.GENRE_HR if hr else W.GENRE_EN)
    if name == "vid":
        return pick(W.VID_HR if hr else W.VID_EN)
    if name == "topic":
        return pick(W.TOPIC_HR if hr else W.TOPIC_EN)
    if name == "place":
        return pick(W.PLACES)[0] if hr else pick(W.PLACES_EN)
    if name == "place_g":
        return pick(W.PLACES)[1]
    if name == "poi":
        return pick(W.POI_HR if hr else W.POI_EN)
    if name == "site":
        return pick(W.SITES if hr else W.SITES_EN)
    if name == "domain":
        return pick(W.DOMAINS)
    if name == "city":
        return pick(W.CITIES)[0] if hr else pick(W.CITIES_EN)
    if name == "city_l":
        return pick(["u ", "u ", "za "][:2]) + pick(W.CITIES)[2]
    if name == "dur":
        return W.dur(lang)
    if name == "clock":
        return W.clock(lang)
    if name == "task":
        return ("da " + pick(W.TASK_HR)) if hr else pick(W.TASK_EN)
    if name == "task_n":
        return pick(W.TASKN_HR if hr else W.TASKN_EN)
    if name == "inf":
        return pick(W.INF_HR)
    if name == "note":
        return pick(W.NOTE_HR if hr else W.NOTE_EN)
    if name == "buy":
        return pick(W.BUY_HR if hr else W.BUY_EN)
    if name == "x":
        return pick(W.X_HR if hr else W.X_EN)
    if name == "date_n":
        return W.date("n", lang)
    if name == "date_g":
        return W.date("g", lang)
    raise KeyError(name)


# ---------- moods ----------
ASK_HR = "mozes li|mozes li|mozes li|mozes|mozes|jel mozes|mozel|mos|bi li mogao|bi mogao|mozes molim te|hoces li|oces li|oces|da li mozes|jel bi mogao|jel bi|mozes li molim te|ajde mozes|mogao bi|hocu|zelim|zelio bih|htio bih|treba|trebam|trebas|moras|daj da mogu|mogu li".split("|")
DA_HR = "hocu da|hocu da|zelim da|zelim da|ocu da|treba da|trebas da|moze da|daj da|molim te da|bilo bi super da|volio bih da|mogu li te zamoliti da|trebam te da|trebam da|reci mu da|zelio bih da".split("|")
ASK_EN = "can you|can you|can you|could you|could you|please|please|can you please|could you please|would you|will you|can u|i want you to|i need you to|id like you to|go ahead and|lets|just|now|quickly|i want to|i need to|i wanna|you should|would you kindly|hey can you|kindly|would you mind to|please can you|time to|be so kind and|you can".split("|")
CLITIC = {"mi", "me", "se", "si", "ga", "ju", "ih"}


def expand(parts, lang, lists, mood, out):
    for p in parts:
        if isinstance(p, str):
            out.append(p)
            continue
        kind, v = p
        if kind == "opt":
            if R.random() < 0.36:
                expand(pick(v), lang, lists, mood, out)
        elif kind == "alt":
            expand(pick(v), lang, lists, mood, out)
        elif kind == "var":
            if v in lists:
                expand(lists[v], lang, lists, mood, out)
            else:
                out.append(var(v, lang, lists))
        else:
            verb = pick(v)[0]
            if lang == "hr" and mood != "imp" and verb in VERBS:
                inf, da = VERBS[verb]
                if mood == "da":
                    verb = da
                else:
                    if inf.endswith("ti") and R.random() < 0.5:
                        inf = inf[:-1]
                    verb = inf
            out.append(verb)


def verbs_in(parts):
    n = 0
    for p in parts:
        if not isinstance(p, str):
            if p[0] == "verb":
                n += 1
            elif p[0] in ("opt", "alt"):
                n += max(verbs_in(o) for o in p[1])
    return n


def sentence(tpl, lang, lists):
    parts = tpl
    mood = "imp"
    first = parts and not isinstance(parts[0], str) and parts[0][0] == "verb"
    if first and verbs_in(parts) == 1:
        r = R.random()
        if lang == "hr":
            mood = "imp" if r < 0.68 else "ask" if r < 0.85 else "da" if r < 0.94 else "inf"
        else:
            mood = "imp" if r < 0.68 else "ask"
    out = []
    expand(parts, lang, lists, mood, out)
    s = " ".join("".join(out).split())
    if mood != "imp" and s:
        if lang == "en":
            return pick(ASK_EN) + " " + s
        ws = s.split()
        # the little words go in front: "mozes li mi otvoriti"
        if len(ws) > 1 and ws[1] in CLITIC:
            ws[0], ws[1] = ws[1], ws[0]
        s = " ".join(ws)
        if mood == "ask":
            s = pick(ASK_HR) + " " + s
        elif mood == "da":
            s = pick(DA_HR) + " " + s
    return s


# ---------- how people really write ----------
PRE_HR = "bagley|bagley|bagley|hej bagley|hej bagley|ej bagley|e bagley|ok bagley|e|ej|daj|daj|ajde|ajde|molim te|molim te|pliz|brate|stari|slusaj|okej|ok|aj|e daj|joj|ma|hajde|a|pa|bagli|bejgli|begli|beglej|dobro sad|sad|samo|bagley molim te|bagley daj|ajde bagley|hej|jebote|e brate|de|majstore|ma daj|a daj".split("|")
POST_HR = "molim te|molim te|molim te|molim|molim|pliz|pls|plz|brate|sad|sad|odmah|bagley|bagley|hvala|ajde|stari|brzo|please|moze|sada|ako mozes|kad stignes|jebote|buraz|druze|molim lijepo|molim te lijepo|bagley molim te|hvala ti|vise|majke ti|ti".split("|")
PRE_EN = "bagley|bagley|bagley|hey bagley|hey bagley|hi bagley|ok bagley|okay|ok|hey|please|please|alright|so|well|now|bagly|bagely|badgley|yo|yo bagley|bagley please|listen|dude|man|just|quick|um|uh|right|oh".split("|")
POST_EN = "please|please|please|pls|plz|now|now|right now|bagley|bagley|thanks|thank you|for me|for me please|will you|would you|quickly|ok|mate|asap|if you can|real quick|immediately|dude|man|damn it|already|bagley please|could you|can you".split("|")
TALK = set("yes no greet bye thanks who help how praise insult repeat more less undo joke".split())

KEYS = {}
for _row in ("qwertzuiop", "asdfghjkl", "yxcvbnm"):
    for _i, _c in enumerate(_row):
        KEYS[_c] = [_row[_j] for _j in (_i - 1, _i + 1) if 0 <= _j < len(_row)]

SWAP_HR = [("sto ", "sta "), ("sta ", "sto "), ("ije", "je"), ("ije", "ije"), ("lje", "lije"), ("hoce", "oce"), ("hocu", "ocu"), ("sada", "sad"), ("gdje", "di"), ("kako", "kak"), ("koliko", "kolko"), ("koliko", "kolko"), ("mozes", "mozs"), ("nadi", "nadji"), ("pronadi", "pronadji"), ("izadi", "izadji"), ("predi", "predji"), ("udi ", "udji "), ("sljede", "slede"), ("sljede", "slijede"), ("jel ", "je l "), ("je li", "jel"), ("ga ", "ga "), ("cu ", "cu "), ("svijetl", "svjetl"), ("svjetl", "svijetl"), ("nesto", "nes"), ("nego", "neg"), ("ovdje", "ode"), ("prije", "prej"), ("ljep", "lijep"), ("bi li", "bil"), ("zelim", "zelin"), ("ponov", "ponovn"), ("glazb", "glazb"), ("muzik", "muzk"), ("cemo", "cmo"), ("minut", "minuti"), ("minuta", "min"), ("sekundi", "sek"), ("posto", "posto"), ("racunalo", "racunlo"), ("kompjuter", "kompjuter"), ("ekran", "ekran"), ("zatvori", "zatvor"), ("otvori", "otvor"), ("alarm", "alram"), ("timer", "tajmer"), ("sutra", "sutr"), ("youtube", "yutube"), ("trebam", "tribam"), ("li ", "l "), ("tko", "ko"), ("nista", "nis"), ("ch", "c"), ("ck", "k"), ("x", "ks"), ("w", "v"), ("ij", "i"), ("dz", "dj"), ("ph", "f")]
SWAP_EN = [("you", "u"), ("please", "pls"), ("are", "r"), ("ing ", "in "), ("the ", ""), ("the ", "teh "), ("to ", "too "), ("volume", "volum"), ("ght", "te"), ("ee", "e"), ("ou", "o"), ("ll", "l"), ("ck", "k"), ("because", "cuz"), ("tomorrow", "tomorow"), ("tomorrow", "tmrw"), ("minutes", "min"), ("computer", "computr"), ("screen", "scren"), ("window", "windw"), ("music", "musik"), ("what", "wat"), ("whats", "wats"), ("brightness", "brightnes"), ("their", "there"), ("remind", "remind"), ("headphones", "headfones"), ("wallpaper", "walpaper"), ("bluetooth", "bluetoth"), ("for ", "4 "), ("and ", "n "), ("ph", "f"), ("ie", "ei"), ("ea", "ee"), ("ss", "s"), ("tt", "t"), ("mm", "m"), ("a ", "")]


def typo(s, k):
    for _ in range(k):
        ws = s.split(" ")
        idx = [i for i, w in enumerate(ws) if len(w) >= 4 and w.isalpha()]
        if not idx:
            return s
        i = pick(idx)
        w = ws[i]
        r = R.random()
        j = R.randrange(len(w))
        if r < 0.3:
            w = w[:j] + w[j + 1 :]
        elif r < 0.55 and len(w) > 4:
            j = R.randrange(len(w) - 1)
            w = w[:j] + w[j + 1] + w[j] + w[j + 2 :]
        elif r < 0.68:
            w = w[:j] + w[j] + w[j:]
        elif r < 0.88:
            w = w[:j] + pick(KEYS.get(w[j], [w[j]])) + w[j + 1 :]
        elif r < 0.95:
            w = w[:j] + pick(KEYS.get(w[j], [w[j]])) + w[j:]
        else:
            w = w[:-1] if len(w) > 4 else w
        ws[i] = w
        s = " ".join(ws)
    return s


def people(s, lang, intent):
    """Politeness, slang, the spelling of a hurry."""
    talk = intent in TALK
    hr = lang == "hr"
    r = R.random()
    if r < (0.05 if talk else 0.16):
        s = (pick(["bagley", "hej bagley", "e", "ma", "ej"]) if hr else pick(["bagley", "hey bagley", "oh", "well", "ok"])) + " " + s if talk else pick(PRE_HR if hr else PRE_EN) + " " + s
    r = R.random()
    if r < (0.04 if talk else 0.17):
        s = s + " " + (pick(["bagley", "brate", "stari"]) if hr else pick(["bagley", "mate"])) if talk else s + " " + pick(POST_HR if hr else POST_EN)
    if R.random() < 0.16:
        a, b = pick(SWAP_HR if hr else SWAP_EN)
        s = s.replace(a, b, 1)
    r = R.random()
    if r < 0.24:
        s = typo(s, 1)
    elif r < 0.31:
        s = typo(s, 2)
    if R.random() < 0.025 and " " in s:
        i = pick([i for i, c in enumerate(s) if c == " "])
        s = s[:i] + s[i + 1 :]
    return " ".join(s.split())


def salad(lang):
    """Words in no order, and words that are none: neither may set anything off."""
    n = W.NOUNS_HR if lang == "hr" else W.NOUNS_EN
    small = "i u na se je da ne za od do sa po ali ili kad jer pa te to ta sam si smo ste su bi ce cu".split() if lang == "hr" else "and in on is that not for from to with by but or when so the a i you we they would will was were".split()
    r = R.random()
    if r < 0.3:
        return " ".join(pick(n) for _ in range(R.randint(1, 4)))
    if r < 0.6:
        return " ".join(pick(n if R.random() < 0.5 else small) for _ in range(R.randint(2, 7)))
    if r < 0.8:
        return "".join(pick("abcdefghijklmnoprstuvzxyw") for _ in range(R.randint(2, 9)))
    return " ".join("".join(pick(W.SYL) for _ in range(R.randint(1, 3))) for _ in range(R.randint(1, 3)))


# ---------- all of it ----------
def corpus(per_hr=2600, per_en=2100, unknown=46000, seed=7, noise=True):
    """[(lang, intent, sentence)], about as many for every intent, more of the unknown."""
    R.seed(seed)
    W.R.seed(seed + 1)
    out = []
    for lang, name, uname, per in (("hr", "hr.txt", "hr_unknown.txt", per_hr), ("en", "en.txt", "en_unknown.txt", per_en)):
        lists, rows = load(name)
        ulists, urows = load(uname)
        if "vpm" in ulists:
            ulists["vpf"] = [("alt", [[feminine(o[0])] for o in ulists["vpm"][0][1]])]
        ulists = {**lists, **ulists}
        by = {}
        for intent, parts, line in rows:
            by.setdefault(intent, []).append((parts, size(parts, lists) ** 0.42))
        # an intent with little to say needs fewer sentences
        for intent, ts in by.items():
            total = sum(w for _, w in ts)
            room = sum(size(p, lists) for p, _ in ts)
            want = int(per * min(1.0, 0.35 + room / 4000))
            for parts, w in ts:
                for _ in range(max(2, round(want * w / total))):
                    s = sentence(parts, lang, lists)
                    out.append((lang, intent, people(s, lang, intent) if noise else s))
        us = [(parts, size(parts, ulists) ** 0.42) for _, parts, _ in urows]
        total = sum(w for _, w in us)
        for parts, w in us:
            for _ in range(max(3, round(unknown * w / total))):
                s = sentence(parts, lang, ulists)
                out.append((lang, "unknown", people(s, lang, "unknown") if noise else s))
        for _ in range(unknown // 12):
            out.append((lang, "unknown", salad(lang)))
    R.shuffle(out)
    return out


if __name__ == "__main__":
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 40
    want = sys.argv[2] if len(sys.argv) > 2 else None
    rows = [r for r in corpus(300, 300, 3000, seed=random.randrange(10**6)) if not want or r[1] == want]
    for r in rows[:n]:
        print("\t".join(r))
