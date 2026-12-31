# Takes what train.py came to (net.npz), calibrates it on dev.tsv, rounds it, writes
# assets/bagley.bin and test.expect (what the Rust side must come to, bit for bit).
#   python finish.py          measures dev.tsv
#   python finish.py test     also the held-out test.tsv, and writes the table of the report
import os
import struct
import sys

import numpy as np

import feats
import model
from train import HERE, K, LABELS, read_tsv


class Net:
    pass


def probs(m, rows):
    return [m.ask(r[2]) for r in rows]


def nll(m, zs, rows, t):
    s = 0.0
    for (z, _, _, _), r in zip(zs, rows):
        v = z[:K] * m.gain / t
        v = v - v.max()
        p = np.exp(v)
        p /= p.sum()
        s -= np.log(sum(p[LABELS.index(l)] for l in r[1]) + 1e-9)
    return s / len(rows)


def main():
    out = os.environ.get("BAGLEY_OUT", HERE)
    n = Net()
    for k, v in np.load(os.path.join(out, "net.npz")).items():
        setattr(n, k, v)
    dev = read_tsv("dev.tsv")
    m = model.Model(model.pack(n, LABELS))
    zs = probs(m, dev)
    ts = [0.4 + 0.05 * i for i in range(30)]
    t = min(ts, key=lambda t: nll(m, zs, dev, t))
    blob = model.pack(n, LABELS, t)
    path = os.path.join(HERE, "..", "..", "assets", "bagley.bin")
    open(path, "wb").write(blob)
    m = model.Model(blob)
    print(f"{len(blob)} bytes, temperature {t:.2f}, dev nll {nll(m, zs, dev, 1.0) if False else nll(m, probs(m, dev), dev, 1.0):.4f}")
    sets = [("dev.tsv", dev)] + ([("test.tsv", read_tsv("test.tsv"))] if "test" in sys.argv else [])
    for name, rows in sets:
        rs = probs(m, rows)
        ok = np.array([LABELS[r[1]] in q[1] for r, q in zip(rs, rows)])
        hr = np.array([q[0] == "hr" for q in rows])
        unk = np.array([q[1] == ["unknown"] for q in rows])
        lang = np.array([(r[3] > 0) == (q[0] == "hr") for r, q in zip(rs, rows)])
        print(f"{name}: all {ok.mean():.4f} hr {ok[hr].mean():.4f} en {ok[~hr].mean():.4f} in scope {ok[~unk].mean():.4f} unknown {ok[unk].mean():.4f} language {lang.mean():.4f}")
        for lim in (0.5, 0.6, 0.7, 0.8, 0.9):
            c = np.array([r[2] for r in rs])
            act = np.array([LABELS[r[1]] != "unknown" for r in rs]) & (c >= lim)
            print(f"   sure to {lim}: does {act[~unk].mean():.3f} of what it should, {(act & ~ok)[~unk].mean():.3f} of it wrong; out of scope sets something off {act[unk].mean():.3f}")
    with open(os.path.join(HERE, "test.expect"), "w", newline="\n") as f:
        f.write("; what model.py comes to on dev.tsv and test.tsv: best label, probability (bits), language (bits), digest of all numbers\n")
        for name in ("dev.tsv", "test.tsv"):
            for r in read_tsv(name):
                z, b, p, l = m.ask(r[2])
                f.write(f"{b} {struct.unpack('<Q', struct.pack('<d', p))[0]:016x} {struct.unpack('<Q', struct.pack('<d', l))[0]:016x} {model.digest(z):016x}\n")


if __name__ == "__main__":
    main()
