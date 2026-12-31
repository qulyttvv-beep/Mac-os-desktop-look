# The model as it runs in the program: whole numbers only, up to the last step. src/bagley/model.rs
# does the same, and must come to the same bits (test.expect holds what this file came to).
#
# bagley.bin, little endian:
#   "BGL1", u8 bits of the table, u8 D, u8 H, u8 labels, u8 shift, 3 x u8 0,
#   f64 gain (whole number -> logit, the calibration in it), u32 length of the labels, labels by \n,
#   i32 b1[H], i32 b2[labels + 1], i8 W1[D][H], i8 W2[H][labels + 1], i8 E[1 << bits][D]
import struct

import numpy as np

import feats

RECIP = [0] + [int(65536 / np.sqrt(float(n))) for n in range(1, 2048)]


def pack(net, labels, temperature=1.0):
    q = lambda w: (max(float(np.abs(w).max()) / 127.0, 1e-9))
    se, s1, s2 = q(net.E), q(net.W1), q(net.W2)
    r = lambda w, s: np.clip(np.round(w.astype(np.float64) / s), -127, 127).astype(np.int8)
    sa = se * s1 / 16.0
    shift = 6
    sh = sa * (1 << shift)
    sz = sh * s2
    b1 = np.round(net.b1.astype(np.float64) / sa).astype(np.int64)
    b2 = np.round(net.b2.astype(np.float64) / sz).astype(np.int64)
    names = "\n".join(labels).encode()
    D, H = net.W1.shape
    head = b"BGL1" + bytes([feats.BITS, D, H, len(labels), shift, 0, 0, 0]) + struct.pack("<dI", sz / temperature, len(names)) + names
    return head + b1.astype("<i4").tobytes() + b2.astype("<i4").tobytes() + r(net.W1, s1).tobytes() + r(net.W2, s2).tobytes() + r(net.E, se).tobytes()


class Model:
    def __init__(self, blob):
        assert blob[:4] == b"BGL1"
        bits, D, H, k, self.shift = blob[4:9]
        self.gain, n = struct.unpack_from("<dI", blob, 12)
        at = 24
        self.labels = blob[at : at + n].decode().split("\n")
        at += n
        take = lambda t, c: (np.frombuffer(blob, t, c, at), at + c * np.dtype(t).itemsize)
        self.b1, at = take("<i4", H)
        self.b2, at = take("<i4", k + 1)
        w, at = take("i1", D * H)
        self.W1 = w.reshape(D, H).astype(np.int64)
        w, at = take("i1", H * (k + 1))
        self.W2 = w.reshape(H, k + 1).astype(np.int64)
        w, at = take("i1", (1 << bits) * D)
        self.E = w.reshape(1 << bits, D)
        assert at == len(blob)

    def raw(self, text):
        f = feats.features(feats.normalize(text))
        acc = self.E[f].astype(np.int64).sum(0)
        x = (acc * RECIP[min(len(f), 2047)]) >> 12
        h = np.maximum(x @ self.W1 + self.b1, 0) >> self.shift
        return h @ self.W2 + self.b2

    def ask(self, text):
        """(numbers, best label, its probability, Croatian or not)"""
        z = self.raw(text)
        k = len(self.labels)
        best = int(np.argmax(z[:k]))
        top, s = int(z[best]), 0.0
        for v in z[:k]:
            s += ex(float(int(v) - top) * self.gain)
        return z, best, 1.0 / s, float(int(z[k])) * self.gain


def ex(x):
    """e to the x for x <= 0, out of plain sums and products, so that every computer agrees."""
    if x < -60.0:
        return 0.0
    y = 1.0 + x / 1024.0
    for _ in range(10):
        y = y * y
    return y


def digest(z):
    """All the numbers in one."""
    h = 0xCBF29CE484222325
    for v in z:
        h = ((h ^ (int(v) & 0xFFFFFFFF)) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h
