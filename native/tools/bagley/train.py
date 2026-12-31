# Trains Bagley's model and writes ../../assets/bagley.bin. Numpy only, two threads.
#   python train.py [epochs] [size]     size: 1.0 = the whole corpus
# sentence -> rows of a table (feats.py), added up -> a hidden layer -> one number per intent,
# and one that says Croatian (> 0) or English. The last epochs train with the weights rounded
# as they will be saved (int8), so that nothing is lost by it.
import os
import sys
import time

for _k in ("OPENBLAS_NUM_THREADS", "OMP_NUM_THREADS", "MKL_NUM_THREADS"):
    os.environ.setdefault(_k, "2")
import numpy as np

import feats
import gen

HERE = os.path.dirname(os.path.abspath(__file__))
LABELS = """unknown app_open app_close app_hide close_all show_desktop win_left win_right win_full win_min
vol_set vol_up vol_down mute unmute mic_mute mic_unmute bright_set bright_up bright_down dark_on dark_off
bt_on bt_off hp_on hp_off battery play pause next prev now_playing timer_set alarm_set remind_set timer_list
timer_cancel time date days_until weather calc convert web_search youtube wikipedia maps site_open folder_open
settings_open wall_set wall_next wall_on wall_off eq_preset bass_up bass_down lock sleep restart shutdown signout
trash_empty screenshot note_add sysinfo coin dice random_num choose joke greet bye thanks who help how praise
insult yes no repeat more less undo""".split()
K = len(LABELS)
ID = {l: i for i, l in enumerate(LABELS)}
D, H = 48, 96
F = np.float32


def read_tsv(name):
    rows = []
    for line in open(os.path.join(HERE, name), encoding="utf-8"):
        line = line.rstrip("\n")
        if line and not line.startswith("#"):
            lang, lab, s = line.split("\t")
            rows.append((lang, lab.split("|"), s))
    return rows


class Data:
    def __init__(self, sentences, y, lang):
        self.f, self.off = feats.table(sentences)
        self.y = np.array(y, np.int64)
        self.lang = np.array(lang, F)
        self.n = len(self.y)


def gather(d, idx, drop=0.0, rng=None):
    """The feature rows of a batch and which sentence each belongs to."""
    a, b = d.off[idx], d.off[idx + 1]
    ln = b - a
    start = np.cumsum(ln) - ln
    pos = np.repeat(a - start, ln) + np.arange(ln.sum())
    f = d.f[pos]
    seg = np.repeat(np.arange(len(idx)), ln)
    if drop > 0:
        keep = rng.random(len(f)) >= drop
        keep[start] = True
        f, seg = f[keep], seg[keep]
        ln = np.bincount(seg, minlength=len(idx))
        start = np.cumsum(ln) - ln
    return f, seg, ln, start


class Net:
    def __init__(self, seed=3):
        r = np.random.default_rng(seed)
        self.rng = r
        self.E = (r.normal(0, 0.05, (feats.B, D))).astype(F)
        self.W1 = (r.normal(0, 1, (D, H)) * np.sqrt(2.0 / D)).astype(F)
        self.b1 = np.zeros(H, F) + F(0.05)
        self.W2 = (r.normal(0, 1, (H, K + 1)) * np.sqrt(1.0 / H)).astype(F)
        self.b2 = np.zeros(K + 1, F)
        self.t = 0
        self.m = {k: np.zeros_like(getattr(self, k)) for k in ("E", "W1", "b1", "W2", "b2")}
        self.v = {k: np.zeros_like(getattr(self, k)) for k in ("E", "W1", "b1", "W2", "b2")}
        self.qat = False

    def scales(self):
        return tuple(float(np.abs(getattr(self, k)).max()) / 127.0 for k in ("E", "W1", "W2"))

    def rounded(self, k, s, rows=None):
        w = getattr(self, k)
        w = w if rows is None else w[rows]
        return np.round(w / F(s)).astype(F) * F(s) if self.qat else w

    def forward(self, d, idx):
        f, seg, ln, start = gather(d, idx)
        x = np.add.reduceat(self.E[f], start, axis=0) / np.sqrt(ln)[:, None].astype(F)
        h = np.maximum(x @ self.W1 + self.b1, 0)
        return h @ self.W2 + self.b2

    def predict(self, d, step=4096):
        return np.concatenate([self.forward(d, np.arange(i, min(i + step, d.n))) for i in range(0, d.n, step)])

    def step(self, d, idx, lr, drop, smooth, weight):
        se, s1, s2 = self.scales() if self.qat else (0, 0, 0)
        f, seg, ln, start = gather(d, idx, drop, self.rng)
        inv = (1.0 / np.sqrt(ln))[:, None].astype(F)
        rows = self.E[f] if not self.qat else self.rounded("E", se, f)
        x = np.add.reduceat(rows, start, axis=0) * inv
        W1, W2 = self.rounded("W1", s1), self.rounded("W2", s2)
        a = x @ W1 + self.b1
        h = np.maximum(a, 0)
        keep = (self.rng.random(h.shape) >= 0.15).astype(F) / F(0.85)
        hd = h * keep
        z = hd @ W2 + self.b2
        n = len(idx)
        zi = z[:, :K]
        p = np.exp(zi - zi.max(1, keepdims=True))
        p /= p.sum(1, keepdims=True)
        y = d.y[idx]
        w = weight[y][:, None]
        g = p.copy()
        g -= smooth / K
        g[np.arange(n), y] -= 1 - smooth
        g *= w
        loss = float(-(w[:, 0] * np.log(p[np.arange(n), y] + 1e-9)).mean())
        q = 1 / (1 + np.exp(-z[:, K]))
        gl = 0.25 * (q - d.lang[idx])
        G = np.concatenate([g, gl[:, None]], 1).astype(F) / n
        gW2, gb2 = hd.T @ G, G.sum(0)
        gh = (G @ W2.T) * keep * (a > 0)
        gW1, gb1 = x.T @ gh, gh.sum(0)
        gx = (gh @ W1.T) * inv
        order = np.argsort(f, kind="stable")
        fo = f[order]
        cut = np.flatnonzero(np.concatenate([[True], fo[1:] != fo[:-1]]))
        gE = np.add.reduceat(gx[seg[order]], cut, axis=0)
        self.t += 1
        self.adam("W1", gW1, lr)
        self.adam("b1", gb1, lr)
        self.adam("W2", gW2, lr)
        self.adam("b2", gb2, lr)
        self.adam("E", gE, lr, fo[cut])
        return loss, float((p.argmax(1) == y).mean())

    def adam(self, k, g, lr, rows=None):
        b1, b2 = 0.9, 0.99
        P, m, v = getattr(self, k), self.m[k], self.v[k]
        if rows is None:
            m += (1 - b1) * (g - m)
            v += (1 - b2) * (g * g - v)
            P -= F(lr) * m / (np.sqrt(v) + F(1e-8))
        else:
            mr, vr = m[rows], v[rows]
            mr += F(1 - b1) * (g - mr)
            vr += F(1 - b2) * (g * g - vr)
            m[rows], v[rows] = mr, vr
            P[rows] -= F(lr) * mr / (np.sqrt(vr) + F(1e-8))


def report(name, z, rows, show=0):
    """How much of a hand-written set comes out right."""
    zi = z[:, :K]
    p = np.exp(zi - zi.max(1, keepdims=True))
    p /= p.sum(1, keepdims=True)
    y = p.argmax(1)
    ok = np.array([LABELS[y[i]] in r[1] for i, r in enumerate(rows)])
    unk = np.array([r[1] == ["unknown"] for r in rows])
    hr = np.array([r[0] == "hr" for r in rows])
    lang = (z[:, K] > 0) == hr
    s = f"{name}: all {ok.mean():.4f}  hr {ok[hr].mean():.4f}  en {ok[~hr].mean():.4f}  in scope {ok[~unk].mean():.4f}  unknown {ok[unk].mean():.4f}  language {lang.mean():.4f}"
    if show:
        for i in np.flatnonzero(~ok)[:show]:
            s += f"\n   {p[i].max():.2f}  {rows[i][2]}  |  {'|'.join(rows[i][1])} -> {LABELS[y[i]]}"
    return s


def main():
    epochs = int(sys.argv[1]) if len(sys.argv) > 1 else 6
    size = float(sys.argv[2]) if len(sys.argv) > 2 else 1.0
    t0 = time.time()
    rows = gen.corpus(int(2600 * size), int(2100 * size), int(46000 * size))
    print(f"{len(rows)} sentences, {time.time() - t0:.1f} s", flush=True)
    d = Data([r[2] for r in rows], [ID[r[1]] for r in rows], [r[0] == "hr" for r in rows])
    print(f"features {len(d.f) / d.n:.1f} per sentence, {time.time() - t0:.1f} s", flush=True)
    dev = read_tsv("dev.tsv")
    dd = Data([r[2] for r in dev], [0] * len(dev), [0] * len(dev))
    net = Net()
    count = np.bincount(d.y, minlength=K).astype(F)
    weight = np.ones(K, F)
    bs = 512
    steps = d.n // bs
    total = steps * epochs
    it = 0
    for e in range(epochs):
        perm = net.rng.permutation(d.n)
        ls, ac = 0.0, 0.0
        net.qat = e >= epochs - 1
        for b in range(steps):
            lr = 0.004 * min(1, (it + 1) / 200) * (0.5 * (1 + np.cos(np.pi * it / total)) * 0.97 + 0.03)
            l, a = net.step(d, perm[b * bs : (b + 1) * bs], lr, 0.1, 0.05, weight)
            ls, ac, it = ls + l, ac + a, it + 1
        print(f"epoch {e + 1}: loss {ls / steps:.4f} train {ac / steps:.4f}  {time.time() - t0:.0f} s   " + report("dev", net.predict(dd), dev), flush=True)
    print(report("dev", net.predict(dd), dev, 200))
    np.savez(os.path.join(os.environ.get("BAGLEY_OUT", HERE), "net.npz"), **{k: getattr(net, k) for k in ("E", "W1", "b1", "W2", "b2")})


if __name__ == "__main__":
    main()
