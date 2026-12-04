// The body of a Neon Dancer, the way the figures in the video look: a decimated 3D scan of
// an athletic person. One closed skin of irregular triangles, finer on the face and hands,
// big and long on the limbs, skinned to a 21-joint skeleton.
//
// Built once, at first use: the body is a smooth union of anatomical shapes (signed
// distances: ellipsoids and tapered capsules, the eye sockets carved out). It is meshed
// with surface nets on a 7.5 mm grid, only near the skin, then collapsed edge by edge
// (quadric error, Garland-Heckbert) to about 1400 triangles. Skin weights come from which
// shapes a vertex lies on.
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::OnceLock;

// ------------------------------------------------------------------ vectors
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct V3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}
pub const fn v3(x: f32, y: f32, z: f32) -> V3 {
    V3 { x, y, z }
}
pub const UP: V3 = v3(0.0, 1.0, 0.0);
impl std::ops::Add for V3 {
    type Output = V3;
    fn add(self, o: V3) -> V3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl std::ops::Sub for V3 {
    type Output = V3;
    fn sub(self, o: V3) -> V3 {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl std::ops::Mul<f32> for V3 {
    type Output = V3;
    fn mul(self, k: f32) -> V3 {
        v3(self.x * k, self.y * k, self.z * k)
    }
}
impl std::ops::Neg for V3 {
    type Output = V3;
    fn neg(self) -> V3 {
        v3(-self.x, -self.y, -self.z)
    }
}
impl V3 {
    pub fn dot(self, o: V3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: V3) -> V3 {
        v3(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    pub fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    pub fn norm(self) -> V3 {
        let l = self.len();
        if l > 1e-7 {
            self * (1.0 / l)
        } else {
            v3(0.0, 1.0, 0.0)
        }
    }
    pub fn lerp(self, o: V3, k: f32) -> V3 {
        self + (o - self) * k
    }
    pub fn a(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }
    pub fn mx(self) -> V3 {
        v3(-self.x, self.y, self.z)
    }
    /// The part of self at right angles to the unit vector d.
    pub fn perp(self, d: V3) -> V3 {
        self - d * self.dot(d)
    }
}
/// v turned by `ang` about the unit axis k (Rodrigues).
pub fn rot(v: V3, k: V3, ang: f32) -> V3 {
    let (s, c) = ang.sin_cos();
    v * c + k.cross(v) * s + k * (k.dot(v) * (1.0 - c))
}
pub fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A rotation: its columns are where x, y and z go.
#[derive(Clone, Copy, Debug)]
pub struct M3 {
    pub x: V3,
    pub y: V3,
    pub z: V3,
}
impl M3 {
    pub const I: M3 = M3 { x: v3(1.0, 0.0, 0.0), y: v3(0.0, 1.0, 0.0), z: v3(0.0, 0.0, 1.0) };
    pub fn ap(&self, v: V3) -> V3 {
        self.x * v.x + self.y * v.y + self.z * v.z
    }
    pub fn mul(&self, o: &M3) -> M3 {
        M3 { x: self.ap(o.x), y: self.ap(o.y), z: self.ap(o.z) }
    }
    pub fn t(&self) -> M3 {
        M3 { x: v3(self.x.x, self.y.x, self.z.x), y: v3(self.x.y, self.y.y, self.z.y), z: v3(self.x.z, self.y.z, self.z.z) }
    }
    pub fn axis(k: V3, a: f32) -> M3 {
        M3 { x: rot(v3(1.0, 0.0, 0.0), k, a), y: rot(v3(0.0, 1.0, 0.0), k, a), z: rot(v3(0.0, 0.0, 1.0), k, a) }
    }
    /// From a rotation vector (axis times angle).
    pub fn rv(r: V3) -> M3 {
        let a = r.len();
        if a < 1e-6 {
            M3::I
        } else {
            M3::axis(r * (1.0 / a), a)
        }
    }
    pub fn rx(a: f32) -> M3 {
        M3::axis(v3(1.0, 0.0, 0.0), a)
    }
    pub fn ry(a: f32) -> M3 {
        M3::axis(v3(0.0, 1.0, 0.0), a)
    }
    pub fn rz(a: f32) -> M3 {
        M3::axis(v3(0.0, 0.0, 1.0), a)
    }
    /// Turn (about y), then lean forward (x pitch: the top goes toward +z), then roll (z).
    pub fn euler(e: V3) -> M3 {
        M3::ry(e.y).mul(&M3::rx(e.x)).mul(&M3::rz(e.z))
    }
    /// An orthonormal frame with d first and f (made square to d) second.
    pub fn frame(d: V3, f: V3) -> M3 {
        let d = d.norm();
        let mut f2 = f.perp(d);
        if f2.len() < 1e-5 {
            f2 = if d.y.abs() < 0.9 { UP.perp(d) } else { v3(1.0, 0.0, 0.0).perp(d) };
        }
        let f2 = f2.norm();
        M3 { x: d, y: f2, z: d.cross(f2) }
    }
    /// The rotation taking the pair (d0, f0) onto (d1, f1).
    pub fn map(d0: V3, f0: V3, d1: V3, f1: V3) -> M3 {
        M3::frame(d1, f1).mul(&M3::frame(d0, f0).t())
    }
}

// ------------------------------------------------------------------ the skeleton
pub const NJ: usize = 21;
pub const HIPS: usize = 0;
pub const SPINE: usize = 1;
pub const CHEST: usize = 2;
pub const NECK: usize = 3;
pub const HEAD: usize = 4;
pub const CLAV: [usize; 2] = [5, 9];
pub const UARM: [usize; 2] = [6, 10];
pub const FARM: [usize; 2] = [7, 11];
pub const HAND: [usize; 2] = [8, 12];
pub const THIGH: [usize; 2] = [13, 17];
pub const SHIN: [usize; 2] = [14, 18];
pub const FOOT: [usize; 2] = [15, 19];
pub const TOE: [usize; 2] = [16, 20];
pub const PARENT: [usize; NJ] = [0, 0, 1, 2, 3, 2, 5, 6, 7, 2, 9, 10, 11, 0, 13, 14, 15, 0, 17, 18, 19];

/// +1 for the left side (the body's left is +x; it faces +z), -1 for the right.
pub fn sx(s: usize) -> f32 {
    if s == 0 {
        1.0
    } else {
        -1.0
    }
}
/// The arms hang 42 degrees below level in the bind pose.
const ARM_DROP: f32 = 0.733;
pub fn arm_dir(s: usize) -> V3 {
    v3(sx(s) * ARM_DROP.cos(), -ARM_DROP.sin(), 0.0)
}
/// Where the palm faces in the bind pose (down and in toward the body).
fn palm_n(s: usize) -> V3 {
    v3(-sx(s) * ARM_DROP.sin(), -ARM_DROP.cos(), 0.0)
}
pub const UPPER_ARM: f32 = 0.29;
pub const FOREARM: f32 = 0.255;
/// Ankle height when standing flat.
pub const ANKLE: f32 = 0.085;

/// Joint positions in the bind pose (1.80 m tall, standing at the origin facing +z).
pub fn bind() -> [V3; NJ] {
    let mut b = [V3::default(); NJ];
    b[HIPS] = v3(0.0, 0.95, 0.0);
    b[SPINE] = v3(0.0, 1.07, -0.012);
    b[CHEST] = v3(0.0, 1.27, -0.015);
    b[NECK] = v3(0.0, 1.49, -0.025);
    b[HEAD] = v3(0.0, 1.605, -0.005);
    for s in 0..2 {
        let k = sx(s);
        b[CLAV[s]] = v3(0.025 * k, 1.455, 0.015);
        b[UARM[s]] = v3(0.182 * k, 1.44, -0.012);
        b[FARM[s]] = b[UARM[s]] + arm_dir(s) * UPPER_ARM;
        b[HAND[s]] = b[FARM[s]] + arm_dir(s) * FOREARM;
        b[THIGH[s]] = v3(0.09 * k, 0.92, 0.0);
        b[SHIN[s]] = v3(0.095 * k, 0.505, 0.012);
        b[FOOT[s]] = v3(0.1 * k, ANKLE, -0.018);
        b[TOE[s]] = v3(0.11 * k, 0.026, 0.125);
    }
    b
}

// ------------------------------------------------------------------ the shapes
#[derive(Clone, Copy)]
enum Sh {
    /// A capsule whose radius tapers from ra at a to rb at b.
    Cap { a: V3, b: V3, ra: f32, rb: f32 },
    /// An ellipsoid on its own axes.
    Ell { c: V3, ax: M3, r: V3 },
}
#[derive(Clone, Copy)]
struct Prim {
    sh: Sh,
    bone: u8,
    k: f32,     // how softly it melts into what is already there
    soft: f32,  // skin-weight falloff
    group: u8,  // 0 the trunk and head, 1 the left limbs, 2 the right limbs
    neg: bool,  // carved out
    detail: f32,
    lo: V3,
    hi: V3,
}
impl Prim {
    fn dist(&self, p: V3) -> f32 {
        match self.sh {
            Sh::Cap { a, b, ra, rb } => {
                let ba = b - a;
                let pa = p - a;
                let h = (pa.dot(ba) / ba.dot(ba).max(1e-12)).clamp(0.0, 1.0);
                (pa - ba * h).len() - (ra + (rb - ra) * h)
            }
            Sh::Ell { c, ax, r } => {
                let d = p - c;
                let q = v3(d.dot(ax.x), d.dot(ax.y), d.dot(ax.z));
                let k0 = v3(q.x / r.x, q.y / r.y, q.z / r.z).len();
                let k1 = v3(q.x / (r.x * r.x), q.y / (r.y * r.y), q.z / (r.z * r.z)).len();
                if k1 < 1e-9 {
                    -r.x.min(r.y).min(r.z)
                } else {
                    k0 * (k0 - 1.0) / k1
                }
            }
        }
    }
    fn boxd(&self, p: V3) -> f32 {
        let dx = (self.lo.x - p.x).max(p.x - self.hi.x).max(0.0);
        let dy = (self.lo.y - p.y).max(p.y - self.hi.y).max(0.0);
        let dz = (self.lo.z - p.z).max(p.z - self.hi.z).max(0.0);
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}
fn smin(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

struct Shapes {
    p: Vec<Prim>,
}
impl Shapes {
    fn push(&mut self, sh: Sh, bone: usize, k: f32, soft: f32, group: u8, neg: bool, detail: f32) {
        let (lo, hi) = match sh {
            Sh::Cap { a, b, ra, rb } => {
                let r = ra.max(rb);
                (v3(a.x.min(b.x) - r, a.y.min(b.y) - r, a.z.min(b.z) - r), v3(a.x.max(b.x) + r, a.y.max(b.y) + r, a.z.max(b.z) + r))
            }
            Sh::Ell { c, r, .. } => {
                let m = r.x.max(r.y).max(r.z);
                (c - v3(m, m, m), c + v3(m, m, m))
            }
        };
        self.p.push(Prim { sh, bone: bone as u8, k, soft, group, neg, detail, lo, hi });
    }
    fn cap(&mut self, a: V3, b: V3, ra: f32, rb: f32, bone: usize, k: f32, group: u8) {
        self.push(Sh::Cap { a, b, ra, rb }, bone, k, 0.02, group, false, 1.0);
    }
    /// An ellipsoid with radii (rx, ry, rz) on the world axes.
    fn ell(&mut self, c: V3, r: V3, bone: usize, k: f32, group: u8) {
        self.push(Sh::Ell { c, ax: M3::I, r }, bone, k, 0.02, group, false, 1.0);
    }
    /// An ellipsoid stretched along `along` (radius rl), rf toward `fwd`, rs across both.
    fn ello(&mut self, c: V3, along: V3, fwd: V3, rl: f32, rf: f32, rs: f32, bone: usize, k: f32, group: u8) {
        let f = M3::frame(along, fwd);
        self.push(Sh::Ell { c, ax: f, r: v3(rl, rf, rs) }, bone, k, 0.02, group, false, 1.0);
    }
    fn last(&mut self) -> &mut Prim {
        self.p.last_mut().unwrap()
    }
}

/// The body as a list of shapes, in the bind pose.
fn shapes() -> Shapes {
    let b = bind();
    let mut s = Shapes { p: vec![] };
    let z = v3(0.0, 0.0, 1.0);
    // ---- trunk (group 0)
    s.ell(v3(0.0, 0.955, -0.008), v3(0.152, 0.105, 0.104), HIPS, 0.04, 0);
    s.last().soft = 0.035;
    s.ell(v3(0.0, 1.02, 0.0), v3(0.142, 0.075, 0.098), SPINE, 0.05, 0);
    s.last().soft = 0.035;
    s.ell(v3(0.0, 1.11, 0.012), v3(0.128, 0.13, 0.097), SPINE, 0.05, 0);
    s.last().soft = 0.035;
    s.ell(v3(0.0, 1.29, -0.004), v3(0.152, 0.17, 0.112), CHEST, 0.05, 0);
    s.last().soft = 0.035;
    // the six-pack and the line down the middle of the belly
    s.ell(v3(0.0, 1.13, 0.072), v3(0.07, 0.11, 0.035), SPINE, 0.03, 0);
    s.ell(v3(0.0, 1.355, -0.075), v3(0.11, 0.1, 0.05), CHEST, 0.04, 0); // upper back
    for k in [1.0f32, -1.0] {
        // pecs, lats, glutes, shoulder tops, collarbones
        s.ell(v3(0.072 * k, 1.348, 0.066), v3(0.074, 0.054, 0.04), CHEST, 0.03, 0);
        s.ell(v3(0.098 * k, 1.28, -0.035), v3(0.06, 0.125, 0.07), CHEST, 0.04, 0);
        s.ell(v3(0.07 * k, 0.905, -0.062), v3(0.083, 0.094, 0.074), HIPS, 0.03, 0);
        s.last().soft = 0.03;
        s.cap(v3(0.02 * k, 1.495, -0.035), v3(0.165 * k, 1.462, -0.022), 0.052, 0.045, CHEST, 0.04, 0);
        s.cap(v3(0.02 * k, 1.46, 0.05), v3(0.15 * k, 1.47, 0.0), 0.014, 0.016, CHEST, 0.02, 0);
        // the obliques over the hips
        s.ell(v3(0.11 * k, 1.03, 0.0), v3(0.05, 0.07, 0.075), SPINE, 0.04, 0);
    }
    // neck
    s.cap(v3(0.0, 1.465, -0.022), v3(0.0, 1.625, 0.0), 0.06, 0.05, NECK, 0.03, 0);
    s.last().soft = 0.025;
    for k in [1.0f32, -1.0] {
        // the cords down the sides of the neck
        s.cap(v3(0.035 * k, 1.66, -0.01), v3(0.018 * k, 1.475, 0.05), 0.018, 0.016, NECK, 0.02, 0);
    }
    // head: skull, face, jaw, chin, cheekbones, brow, nose, ears, the eye sockets carved in
    let hd = 6.0;
    s.ell(v3(0.0, 1.718, -0.012), v3(0.076, 0.097, 0.099), HEAD, 0.02, 0);
    s.last().detail = 3.0;
    s.ell(v3(0.0, 1.676, 0.038), v3(0.064, 0.077, 0.066), HEAD, 0.025, 0);
    s.last().detail = hd;
    s.ell(v3(0.0, 1.622, 0.03), v3(0.056, 0.042, 0.062), HEAD, 0.025, 0);
    s.last().detail = hd;
    s.ell(v3(0.0, 1.597, 0.074), v3(0.025, 0.021, 0.019), HEAD, 0.016, 0);
    s.last().detail = hd;
    s.ell(v3(0.0, 1.731, 0.084), v3(0.064, 0.016, 0.022), HEAD, 0.016, 0);
    s.last().detail = hd;
    s.cap(v3(0.0, 1.718, 0.097), v3(0.0, 1.672, 0.121), 0.009, 0.0155, HEAD, 0.012, 0);
    s.last().detail = hd;
    s.ell(v3(0.0, 1.645, 0.098), v3(0.026, 0.012, 0.012), HEAD, 0.01, 0); // lips
    s.last().detail = hd;
    for k in [1.0f32, -1.0] {
        s.ell(v3(0.047 * k, 1.688, 0.071), v3(0.025, 0.017, 0.023), HEAD, 0.016, 0);
        s.last().detail = hd;
        s.ell(v3(0.05 * k, 1.622, 0.0), v3(0.02, 0.032, 0.036), HEAD, 0.02, 0);
        s.last().detail = hd;
        s.ell(v3(0.077 * k, 1.69, -0.004), v3(0.012, 0.03, 0.019), HEAD, 0.01, 0);
        s.last().detail = hd;
        s.push(Sh::Ell { c: v3(0.033 * k, 1.705, 0.099), ax: M3::I, r: v3(0.021, 0.015, 0.02) }, HEAD, 0.012, 0.02, 0, true, hd);
    }
    s.push(Sh::Ell { c: v3(0.0, 1.643, 0.112), ax: M3::I, r: v3(0.021, 0.0035, 0.01) }, HEAD, 0.005, 0.02, 0, true, hd);

    // ---- limbs, one side at a time (groups 1 and 2)
    for side in 0..2 {
        let k = sx(side);
        let g = 1 + side as u8;
        let u = arm_dir(side);
        let n = palm_n(side);
        let (sh, el, wr) = (b[UARM[side]], b[FARM[side]], b[HAND[side]]);
        // deltoid, upper arm, biceps, triceps
        s.ello(sh + v3(0.012 * k, -0.012, 0.0), u, z, 0.075, 0.058, 0.056, UARM[side], 0.035, g);
        s.last().soft = 0.03;
        s.cap(sh, el, 0.046, 0.036, UARM[side], 0.03, g);
        s.ello(sh + u * 0.15 + z * 0.018, u, z, 0.1, 0.033, 0.036, UARM[side], 0.02, g);
        s.ello(sh + u * 0.13 - z * 0.017, u, z, 0.11, 0.034, 0.036, UARM[side], 0.02, g);
        // elbow, forearm and its muscle
        s.push(Sh::Ell { c: el - z * 0.012, ax: M3::I, r: v3(0.036, 0.036, 0.036) }, FARM[side], 0.02, 0.018, g, false, 1.0);
        s.cap(el, wr, 0.039, 0.025, FARM[side], 0.025, g);
        s.ello(el + u * 0.075 + n * 0.006, u, z, 0.085, 0.042, 0.036, FARM[side], 0.02, g);
        // the hand: a palm, four fingers and a thumb (bent a little, open)
        let hdt = 3.0;
        let pc = wr + u * 0.048;
        s.push(Sh::Ell { c: pc, ax: M3::frame(u, z), r: v3(0.05, 0.043, 0.015) }, HAND[side], 0.012, 0.015, g, false, hdt);
        for (i, (off, len)) in [(0.026f32, 0.074f32), (0.009, 0.082), (-0.009, 0.077), (-0.025, 0.063)].iter().enumerate() {
            let base = wr + u * 0.094 + z * *off;
            let dir = (u + n * 0.18 + z * (*off * 1.2)).norm();
            let r0 = if i == 3 { 0.0085 } else { 0.0095 };
            s.push(Sh::Cap { a: base, b: base + dir * *len, ra: r0, rb: 0.0065 }, HAND[side], 0.008, 0.012, g, false, hdt);
        }
        let tb = wr + u * 0.02 + z * 0.026 + n * 0.008;
        let td = (u * 0.55 + z * 0.75 + n * 0.35).norm();
        s.push(Sh::Cap { a: tb, b: tb + td * 0.062, ra: 0.0125, rb: 0.0075 }, HAND[side], 0.01, 0.012, g, false, hdt);
        // thigh, quads, inner thigh, hamstring
        let (hp, kn, an) = (b[THIGH[side]], b[SHIN[side]], b[FOOT[side]]);
        let th = (kn - hp).norm();
        s.cap(hp + v3(0.0, 0.035, 0.0), kn, 0.088, 0.052, THIGH[side], 0.04, g);
        s.last().soft = 0.03;
        s.ello(hp + (kn - hp) * 0.45 + z * 0.032, th, z, 0.2, 0.055, 0.062, THIGH[side], 0.03, g);
        s.ello(hp + (kn - hp) * 0.28 - v3(0.032 * k, 0.0, 0.0), th, z, 0.14, 0.052, 0.05, THIGH[side], 0.03, g);
        s.ello(hp + (kn - hp) * 0.42 - z * 0.03, th, z, 0.18, 0.05, 0.056, THIGH[side], 0.03, g);
        // knee and kneecap
        s.push(Sh::Ell { c: kn + z * 0.008, ax: M3::I, r: v3(0.047, 0.047, 0.047) }, SHIN[side], 0.02, 0.02, g, false, 1.0);
        s.push(Sh::Ell { c: kn + z * 0.041 + v3(0.0, 0.01, 0.0), ax: M3::I, r: v3(0.024, 0.026, 0.016) }, SHIN[side], 0.012, 0.015, g, false, 1.0);
        // shin and calf
        let sd = (an - kn).norm();
        s.cap(kn, an, 0.048, 0.031, SHIN[side], 0.03, g);
        s.ello(kn + (an - kn) * 0.3 - z * 0.028 + v3(0.006 * k, 0.0, 0.0), sd, z, 0.13, 0.05, 0.048, SHIN[side], 0.025, g);
        // foot: heel, arch, instep, toes
        s.push(Sh::Ell { c: an + v3(0.0, -0.045, -0.035), ax: M3::I, r: v3(0.032, 0.036, 0.036) }, FOOT[side], 0.02, 0.02, g, false, 1.0);
        s.push(Sh::Ell { c: v3(0.104 * k, 0.04, 0.05), ax: M3::I, r: v3(0.043, 0.036, 0.1) }, FOOT[side], 0.025, 0.02, g, false, 1.0);
        s.cap(an + v3(0.0, -0.01, 0.0), v3(0.11 * k, 0.04, 0.115), 0.034, 0.027, FOOT[side], 0.02, g);
        s.push(Sh::Ell { c: v3(0.115 * k, 0.023, 0.168), ax: M3::I, r: v3(0.044, 0.02, 0.04) }, TOE[side], 0.018, 0.015, g, false, 1.0);
    }
    s
}

impl Shapes {
    fn group(&self, g: u8, p: V3) -> f32 {
        let mut d = 1e3f32;
        for pr in self.p.iter() {
            if pr.group != g || pr.neg {
                continue;
            }
            if pr.boxd(p) > d + pr.k {
                continue;
            }
            d = smin(d, pr.dist(p), pr.k);
        }
        d
    }
    /// Signed distance to the skin (negative inside). The left and right limbs each melt
    /// into the trunk, but never into each other (the thighs stay apart).
    fn field(&self, p: V3) -> f32 {
        let t = self.group(0, p);
        let l = if p.x > -0.08 { self.group(1, p) } else { 1e3 };
        let r = if p.x < 0.08 { self.group(2, p) } else { 1e3 };
        let mut d = smin(t, l, 0.03).min(smin(t, r, 0.03));
        for pr in self.p.iter().filter(|q| q.neg) {
            if pr.boxd(p) > pr.k + 0.002 {
                continue;
            }
            d = -smin(-d, pr.dist(p), pr.k);
        }
        d
    }
}

// ------------------------------------------------------------------ the mesh
pub struct Body {
    pub bind: [V3; NJ],
    pub pos: Vec<V3>,
    pub bones: Vec<[u8; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub tris: Vec<[u32; 3]>,
    pub edges: Vec<[u32; 2]>,
}

static BODY: OnceLock<Body> = OnceLock::new();
/// The body, built on first use.
pub fn body() -> &'static Body {
    BODY.get_or_init(|| build(1400))
}

fn build(target: usize) -> Body {
    let sh = shapes();
    let (mut pos, mut tris, detail) = nets(&sh, 0.0075);
    decimate(&mut pos, &mut tris, &detail, target);
    // compact
    let mut used = vec![u32::MAX; pos.len()];
    let mut p2: Vec<V3> = vec![];
    for t in tris.iter_mut() {
        for v in t.iter_mut() {
            if used[*v as usize] == u32::MAX {
                used[*v as usize] = p2.len() as u32;
                let q = pos[*v as usize];
                p2.push(v3(q[0] as f32, q[1] as f32, q[2] as f32));
            }
            *v = used[*v as usize];
        }
    }
    let (bones, weights) = skin(&sh, &p2);
    let mut edges: Vec<[u32; 2]> = vec![];
    for t in &tris {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            edges.push([a.min(b), a.max(b)]);
        }
    }
    edges.sort_unstable();
    edges.dedup();
    Body { bind: bind(), pos: p2, bones, weights, tris, edges }
}

/// Surface nets over the field, evaluated only near the skin: positions, triangles, and
/// how much detail each vertex wants kept.
fn nets(sh: &Shapes, h: f32) -> (Vec<[f64; 3]>, Vec<[u32; 3]>, Vec<f64>) {
    const C: usize = 4;
    let mut lo = v3(1e9, 1e9, 1e9);
    let mut hi = v3(-1e9, -1e9, -1e9);
    for p in &sh.p {
        lo = v3(lo.x.min(p.lo.x), lo.y.min(p.lo.y), lo.z.min(p.lo.z));
        hi = v3(hi.x.max(p.hi.x), hi.y.max(p.hi.y), hi.z.max(p.hi.z));
    }
    lo = lo - v3(3.0 * h, 3.0 * h, 3.0 * h);
    hi = hi + v3(3.0 * h, 3.0 * h, 3.0 * h);
    let cells = |a: f32, b: f32| ((((b - a) / h).ceil() as usize + C - 1) / C) * C;
    let (cx, cy, cz) = (cells(lo.x, hi.x), cells(lo.y, hi.y), cells(lo.z, hi.z));
    let (nx, ny, nz) = (cx + 1, cy + 1, cz + 1);
    let node = |i: usize, j: usize, k: usize| (k * ny + j) * nx + i;
    let at = |i: usize, j: usize, k: usize| lo + v3(i as f32 * h, j as f32 * h, k as f32 * h);
    let mut val = vec![f32::NAN; nx * ny * nz];
    // coarse pass: which C^3 blocks can the skin pass through?
    let (bx, by, bz) = (cx / C, cy / C, cz / C);
    let mut coarse = vec![0f32; (bx + 1) * (by + 1) * (bz + 1)];
    for k in 0..=bz {
        for j in 0..=by {
            for i in 0..=bx {
                coarse[(k * (by + 1) + j) * (bx + 1) + i] = sh.field(at(i * C, j * C, k * C));
            }
        }
    }
    let reach = C as f32 * h * 1.5;
    let mut active = vec![false; bx * by * bz];
    for k in 0..bz {
        for j in 0..by {
            for i in 0..bx {
                let mut near = false;
                for c in 0..8 {
                    let v = coarse[((k + (c >> 2 & 1)) * (by + 1) + j + (c >> 1 & 1)) * (bx + 1) + i + (c & 1)];
                    near |= v.abs() < reach;
                }
                if near {
                    active[(k * by + j) * bx + i] = true;
                    for kk in k * C..=k * C + C {
                        for jj in j * C..=j * C + C {
                            for ii in i * C..=i * C + C {
                                let n = node(ii, jj, kk);
                                if val[n].is_nan() {
                                    val[n] = sh.field(at(ii, jj, kk));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // a vertex in every cell the skin crosses, at the mean of its edge crossings
    let cell = |i: usize, j: usize, k: usize| (k * cy + j) * cx + i;
    let mut vid = vec![u32::MAX; cx * cy * cz];
    let mut pos: Vec<[f64; 3]> = vec![];
    const E: [(usize, usize); 12] = [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)];
    for k in 0..cz {
        for j in 0..cy {
            for i in 0..cx {
                if !active[((k / C) * by + j / C) * bx + i / C] {
                    continue;
                }
                let mut v = [0f32; 8];
                let mut ok = true;
                for c in 0..8 {
                    v[c] = val[node(i + (c & 1), j + (c >> 1 & 1), k + (c >> 2 & 1))];
                    ok &= !v[c].is_nan();
                }
                if !ok {
                    continue;
                }
                let neg = v.iter().filter(|x| **x < 0.0).count();
                if neg == 0 || neg == 8 {
                    continue;
                }
                let mut sum = v3(0.0, 0.0, 0.0);
                let mut n = 0.0;
                for (a, b) in E {
                    if (v[a] < 0.0) != (v[b] < 0.0) {
                        let t = v[a] / (v[a] - v[b]);
                        let pa = v3((a & 1) as f32, (a >> 1 & 1) as f32, (a >> 2 & 1) as f32);
                        let pb = v3((b & 1) as f32, (b >> 1 & 1) as f32, (b >> 2 & 1) as f32);
                        sum = sum + pa.lerp(pb, t);
                        n += 1.0;
                    }
                }
                let p = at(i, j, k) + (sum * (1.0 / n)) * h;
                vid[cell(i, j, k)] = pos.len() as u32;
                pos.push([p.x as f64, p.y as f64, p.z as f64]);
            }
        }
    }
    // a quad across every grid edge with a sign change, wound so it faces outward
    let mut tris: Vec<[u32; 3]> = vec![];
    let mut quad = |a: u32, b: u32, c: u32, d: u32, flip: bool| {
        if a == u32::MAX || b == u32::MAX || c == u32::MAX || d == u32::MAX {
            return;
        }
        if flip {
            tris.push([a, c, b]);
            tris.push([a, d, c]);
        } else {
            tris.push([a, b, c]);
            tris.push([a, c, d]);
        }
    };
    for k in 1..cz {
        for j in 1..cy {
            for i in 1..cx {
                let v0 = val[node(i, j, k)];
                if v0.is_nan() {
                    continue;
                }
                let inside = v0 < 0.0;
                let vx = val[node(i + 1, j, k)];
                if !vx.is_nan() && (vx < 0.0) != inside {
                    quad(vid[cell(i, j - 1, k - 1)], vid[cell(i, j, k - 1)], vid[cell(i, j, k)], vid[cell(i, j - 1, k)], !inside);
                }
                let vy = val[node(i, j + 1, k)];
                if !vy.is_nan() && (vy < 0.0) != inside {
                    quad(vid[cell(i - 1, j, k - 1)], vid[cell(i - 1, j, k)], vid[cell(i, j, k)], vid[cell(i, j, k - 1)], !inside);
                }
                let vz = val[node(i, j, k + 1)];
                if !vz.is_nan() && (vz < 0.0) != inside {
                    quad(vid[cell(i - 1, j - 1, k)], vid[cell(i, j - 1, k)], vid[cell(i, j, k)], vid[cell(i - 1, j, k)], !inside);
                }
            }
        }
    }
    // how much detail each vertex wants: from the shape it lies closest to
    let detail: Vec<f64> = pos
        .iter()
        .map(|q| {
            let p = v3(q[0] as f32, q[1] as f32, q[2] as f32);
            let mut best = (1e9f32, 1.0f32);
            for pr in &sh.p {
                if pr.boxd(p) > best.0 {
                    continue;
                }
                let d = pr.dist(p).abs();
                if d < best.0 {
                    best = (d, pr.detail);
                }
            }
            best.1 as f64
        })
        .collect();
    (pos, tris, detail)
}

// ------------------------------------------------------------------ decimation
type Q = [f64; 10];
fn qadd(a: &Q, b: &Q) -> Q {
    let mut r = [0.0; 10];
    for i in 0..10 {
        r[i] = a[i] + b[i];
    }
    r
}
fn qplane(n: [f64; 3], d: f64, w: f64) -> Q {
    let [a, b, c] = n;
    [a * a * w, a * b * w, a * c * w, a * d * w, b * b * w, b * c * w, b * d * w, c * c * w, c * d * w, d * d * w]
}
fn qpoint(p: [f64; 3], w: f64) -> Q {
    [w, 0.0, 0.0, -p[0] * w, w, 0.0, -p[1] * w, w, -p[2] * w, (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]) * w]
}
fn qeval(q: &Q, p: [f64; 3]) -> f64 {
    let [x, y, z] = p;
    q[0] * x * x + 2.0 * q[1] * x * y + 2.0 * q[2] * x * z + 2.0 * q[3] * x + q[4] * y * y + 2.0 * q[5] * y * z + 2.0 * q[6] * y + q[7] * z * z + 2.0 * q[8] * z + q[9]
}
fn qsolve(q: &Q) -> Option<[f64; 3]> {
    let (a, b, c, d, e, f) = (q[0], q[1], q[2], q[4], q[5], q[7]);
    let det = a * (d * f - e * e) - b * (b * f - e * c) + c * (b * e - d * c);
    let scale = (a + d + f).abs().max(1e-30);
    if det.abs() < 1e-9 * scale * scale * scale {
        return None;
    }
    let (r0, r1, r2) = (-q[3], -q[6], -q[8]);
    let x = (r0 * (d * f - e * e) - b * (r1 * f - e * r2) + c * (r1 * e - d * r2)) / det;
    let y = (a * (r1 * f - e * r2) - r0 * (b * f - e * c) + c * (b * r2 - r1 * c)) / det;
    let z = (a * (d * r2 - r1 * e) - b * (b * r2 - r1 * c) + r0 * (b * e - d * c)) / det;
    Some([x, y, z])
}
fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn len3(a: [f64; 3]) -> f64 {
    dot3(a, a).sqrt()
}

/// Quadric edge collapse down to `target` triangles. A light pull toward every vertex's
/// own spot (weighted by the area it stands for) keeps the triangles from growing huge on
/// flat ground, and `detail` keeps more of them where it is high (face, hands).
fn decimate(pos: &mut Vec<[f64; 3]>, tris: &mut Vec<[u32; 3]>, detail: &[f64], target: usize) {
    let nv = pos.len();
    let mut q: Vec<Q> = vec![[0.0; 10]; nv];
    let mut vt: Vec<Vec<u32>> = vec![vec![]; nv];
    let mut area = vec![0.0f64; nv];
    for (ti, t) in tris.iter().enumerate() {
        let (a, b, c) = (pos[t[0] as usize], pos[t[1] as usize], pos[t[2] as usize]);
        let n = cross3(sub3(b, a), sub3(c, a));
        let l = len3(n);
        if l < 1e-14 {
            for v in t {
                vt[*v as usize].push(ti as u32);
            }
            continue;
        }
        let nn = [n[0] / l, n[1] / l, n[2] / l];
        let ar = l * 0.5;
        let w = ar * (detail[t[0] as usize] + detail[t[1] as usize] + detail[t[2] as usize]) / 3.0;
        let k = qplane(nn, -dot3(nn, a), w);
        for v in t {
            q[*v as usize] = qadd(&q[*v as usize], &k);
            vt[*v as usize].push(ti as u32);
            area[*v as usize] += ar / 3.0;
        }
    }
    // the pull toward each vertex's own spot (per unit area, scaled by detail)
    const REG: f64 = 0.0022;
    for v in 0..nv {
        let k = qpoint(pos[v], REG * area[v] * detail[v] * detail[v]);
        q[v] = qadd(&q[v], &k);
    }
    let mut alive_t = vec![true; tris.len()];
    let mut alive_v = vec![true; nv];
    let mut stamp = vec![0u32; nv];
    let mut ntri = tris.len();

    let best = |q: &Q, pa: [f64; 3], pb: [f64; 3]| -> ([f64; 3], f64) {
        let mid = [(pa[0] + pb[0]) * 0.5, (pa[1] + pb[1]) * 0.5, (pa[2] + pb[2]) * 0.5];
        let el = len3(sub3(pa, pb));
        let mut cands = vec![pa, pb, mid];
        if let Some(x) = qsolve(q) {
            if len3(sub3(x, mid)) < el * 1.5 {
                cands.push(x);
            }
        }
        let mut out = (mid, f64::MAX);
        for c in cands {
            let e = qeval(q, c);
            if e < out.1 {
                out = (c, e);
            }
        }
        (out.0, out.1.max(0.0))
    };

    let mut heap: BinaryHeap<Reverse<(u64, u32, u32, u32, u32)>> = BinaryHeap::new();
    let mut edges: Vec<(u32, u32)> = vec![];
    for t in tris.iter() {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            edges.push((a.min(b), a.max(b)));
        }
    }
    edges.sort_unstable();
    edges.dedup();
    for (a, b) in edges {
        let (_, c) = best(&qadd(&q[a as usize], &q[b as usize]), pos[a as usize], pos[b as usize]);
        heap.push(Reverse((c.to_bits(), a, b, 0, 0)));
    }

    let mut nbr_a: Vec<u32> = vec![];
    let mut nbr_b: Vec<u32> = vec![];
    while ntri > target {
        let Some(Reverse((_, a, b, sa, sb))) = heap.pop() else { break };
        let (a, b) = (a as usize, b as usize);
        if !alive_v[a] || !alive_v[b] || stamp[a] != sa || stamp[b] != sb {
            continue;
        }
        // the link condition: the two ends may share only the two vertices across the edge
        nbr_a.clear();
        nbr_b.clear();
        for &t in &vt[a] {
            for &v in &tris[t as usize] {
                if v as usize != a {
                    nbr_a.push(v);
                }
            }
        }
        for &t in &vt[b] {
            for &v in &tris[t as usize] {
                if v as usize != b {
                    nbr_b.push(v);
                }
            }
        }
        nbr_a.sort_unstable();
        nbr_a.dedup();
        nbr_b.sort_unstable();
        nbr_b.dedup();
        if !nbr_a.contains(&(b as u32)) {
            continue;
        }
        let shared = nbr_a.iter().filter(|v| nbr_b.binary_search(v).is_ok()).count();
        if shared > 2 {
            continue;
        }
        let qq = qadd(&q[a], &q[b]);
        let (x, _) = best(&qq, pos[a], pos[b]);
        // no triangle may fold over or turn into a sliver
        let mut ok = true;
        'check: for &v in [a, b].iter() {
            for &t in &vt[v] {
                let tr = tris[t as usize];
                if tr.contains(&(a as u32)) && tr.contains(&(b as u32)) {
                    continue;
                }
                let p: Vec<[f64; 3]> = tr.iter().map(|&i| pos[i as usize]).collect();
                let n0 = cross3(sub3(p[1], p[0]), sub3(p[2], p[0]));
                let p2: Vec<[f64; 3]> = tr.iter().map(|&i| if i as usize == v { x } else { pos[i as usize] }).collect();
                let n1 = cross3(sub3(p2[1], p2[0]), sub3(p2[2], p2[0]));
                let (l0, l1) = (len3(n0), len3(n1));
                if l1 < 1e-12 || dot3(n0, n1) < 0.25 * l0 * l1 {
                    ok = false;
                    break 'check;
                }
                let e2 = dot3(sub3(p2[1], p2[0]), sub3(p2[1], p2[0])) + dot3(sub3(p2[2], p2[1]), sub3(p2[2], p2[1])) + dot3(sub3(p2[0], p2[2]), sub3(p2[0], p2[2]));
                if 2.0 * 3f64.sqrt() * l1 / e2 < 0.12 {
                    ok = false;
                    break 'check;
                }
            }
        }
        if !ok {
            continue;
        }
        // collapse b into a
        let bt = std::mem::take(&mut vt[b]);
        for t in bt {
            let ti = t as usize;
            if !alive_t[ti] {
                continue;
            }
            if tris[ti].contains(&(a as u32)) {
                alive_t[ti] = false;
                ntri -= 1;
                for &v in &tris[ti] {
                    if v as usize != b {
                        vt[v as usize].retain(|&x| x != t);
                    }
                }
            } else {
                for v in tris[ti].iter_mut() {
                    if *v as usize == b {
                        *v = a as u32;
                    }
                }
                vt[a].push(t);
            }
        }
        alive_v[b] = false;
        pos[a] = x;
        q[a] = qq;
        stamp[a] += 1;
        let mut nb: Vec<u32> = vec![];
        for &t in &vt[a] {
            for &v in &tris[t as usize] {
                if v as usize != a {
                    nb.push(v);
                }
            }
        }
        nb.sort_unstable();
        nb.dedup();
        for v in nb {
            let v = v as usize;
            let (_, c) = best(&qadd(&q[a], &q[v]), pos[a], pos[v]);
            let (lo, hi) = (a.min(v), a.max(v));
            heap.push(Reverse((c.to_bits(), lo as u32, hi as u32, stamp[lo], stamp[hi])));
        }
    }
    let kept: Vec<[u32; 3]> = tris.iter().zip(alive_t.iter()).filter(|(_, a)| **a).map(|(t, _)| *t).collect();
    *tris = kept;
}

/// Skin weights: each vertex follows the bones of the shapes it lies on, most of all the
/// nearest; never a bone of the other side's arm or leg.
fn skin(sh: &Shapes, pos: &[V3]) -> (Vec<[u8; 4]>, Vec<[f32; 4]>) {
    let mut bones = vec![];
    let mut weights = vec![];
    for &p in pos {
        let side_ok = |g: u8| match g {
            1 => p.x > -0.015,
            2 => p.x < 0.015,
            _ => true,
        };
        let mut ds: Vec<(f32, &Prim)> = vec![];
        let mut dmin = 1e9f32;
        for pr in sh.p.iter().filter(|q| !q.neg && side_ok(q.group)) {
            if pr.boxd(p) > dmin + 0.12 {
                continue;
            }
            let d = pr.dist(p);
            dmin = dmin.min(d);
            ds.push((d, pr));
        }
        let mut acc = [0f32; NJ];
        for (d, pr) in ds {
            let x = (d - dmin) / pr.soft;
            if x < 6.0 {
                acc[pr.bone as usize] += (-x).exp();
            }
        }
        let mut idx: Vec<usize> = (0..NJ).collect();
        idx.sort_by(|a, b| acc[*b].partial_cmp(&acc[*a]).unwrap());
        let tot: f32 = idx[..4].iter().map(|i| acc[*i]).sum::<f32>().max(1e-9);
        let mut bi = [0u8; 4];
        let mut wi = [0f32; 4];
        for k in 0..4 {
            bi[k] = idx[k] as u8;
            wi[k] = acc[idx[k]] / tot;
        }
        // drop the faint ones
        for k in 0..4 {
            if wi[k] < 0.02 {
                wi[k] = 0.0;
            }
        }
        let t2: f32 = wi.iter().sum();
        for w in wi.iter_mut() {
            *w /= t2;
        }
        bones.push(bi);
        weights.push(wi);
    }
    (bones, weights)
}

// ------------------------------------------------------------------ posing
/// A pose as targets: where the hips are and how the spine bends, where the hands and feet
/// go (the arms and legs reach for them), and an optional whole-body turn for acrobatics.
#[derive(Clone, Copy, Debug)]
pub struct Tgt {
    /// hips joint, in the dancer's space (floor at y = 0, facing +z)
    pub root: V3,
    /// turns (x lean forward, y turn left, z roll) of the hips, spine, chest and head
    pub hip: V3,
    pub spine: V3,
    pub chest: V3,
    pub head: V3,
    pub shrug: [f32; 2],
    /// wrists, from the shoulder, in the chest's frame
    pub hand: [V3; 2],
    /// where the elbows point, in the chest's frame
    pub elbow: [V3; 2],
    /// wrist: x bend toward the palm, z twist
    pub wrist: [V3; 2],
    /// ankles, in the dancer's space
    pub foot: [V3; 2],
    /// where the knees point
    pub knee: [V3; 2],
    /// foot: x toes down, y turn
    pub fang: [V3; 2],
    pub toe: [f32; 2],
    /// whole-body turn (rotation vector) about `pivot`
    pub flip: V3,
    pub pivot: V3,
}

impl Tgt {
    /// Standing easy.
    pub fn stand() -> Tgt {
        Tgt {
            root: v3(0.0, 0.94, 0.0),
            hip: V3::default(),
            spine: V3::default(),
            chest: V3::default(),
            head: V3::default(),
            shrug: [0.0; 2],
            hand: [v3(0.07, -0.51, 0.04), v3(-0.07, -0.51, 0.04)],
            elbow: [v3(0.4, 0.0, -1.0), v3(-0.4, 0.0, -1.0)],
            wrist: [V3::default(); 2],
            foot: [v3(0.11, ANKLE, 0.0), v3(-0.11, ANKLE, 0.0)],
            knee: [v3(0.15, 0.0, 1.0), v3(-0.15, 0.0, 1.0)],
            fang: [v3(0.0, 0.12, 0.0), v3(0.0, -0.12, 0.0)],
            toe: [0.0; 2],
            flip: V3::default(),
            pivot: v3(0.0, 0.95, 0.0),
        }
    }
    pub fn lerp(&self, o: &Tgt, k: f32) -> Tgt {
        let l = |a: V3, b: V3| a.lerp(b, k);
        let f = |a: f32, b: f32| a + (b - a) * k;
        Tgt {
            root: l(self.root, o.root),
            hip: l(self.hip, o.hip),
            spine: l(self.spine, o.spine),
            chest: l(self.chest, o.chest),
            head: l(self.head, o.head),
            shrug: [f(self.shrug[0], o.shrug[0]), f(self.shrug[1], o.shrug[1])],
            hand: [l(self.hand[0], o.hand[0]), l(self.hand[1], o.hand[1])],
            elbow: [l(self.elbow[0], o.elbow[0]), l(self.elbow[1], o.elbow[1])],
            wrist: [l(self.wrist[0], o.wrist[0]), l(self.wrist[1], o.wrist[1])],
            foot: [l(self.foot[0], o.foot[0]), l(self.foot[1], o.foot[1])],
            knee: [l(self.knee[0], o.knee[0]), l(self.knee[1], o.knee[1])],
            fang: [l(self.fang[0], o.fang[0]), l(self.fang[1], o.fang[1])],
            toe: [f(self.toe[0], o.toe[0]), f(self.toe[1], o.toe[1])],
            flip: l(self.flip, o.flip),
            pivot: l(self.pivot, o.pivot),
        }
    }
    /// The same pose, left for right.
    pub fn mirror(&self) -> Tgt {
        let r = |e: V3| v3(e.x, -e.y, -e.z);
        Tgt {
            root: self.root.mx(),
            hip: r(self.hip),
            spine: r(self.spine),
            chest: r(self.chest),
            head: r(self.head),
            shrug: [self.shrug[1], self.shrug[0]],
            hand: [self.hand[1].mx(), self.hand[0].mx()],
            elbow: [self.elbow[1].mx(), self.elbow[0].mx()],
            wrist: [self.wrist[1], self.wrist[0]],
            foot: [self.foot[1].mx(), self.foot[0].mx()],
            knee: [self.knee[1].mx(), self.knee[0].mx()],
            fang: [r(self.fang[1]), r(self.fang[0])],
            toe: [self.toe[1], self.toe[0]],
            flip: v3(self.flip.x, -self.flip.y, -self.flip.z),
            pivot: self.pivot.mx(),
        }
    }
}

/// Two-bone reach from `a` toward `t` (bone lengths l1, l2), bending toward `pole`:
/// the middle joint and where the end lands.
pub fn ik2(a: V3, t: V3, l1: f32, l2: f32, pole: V3) -> (V3, V3) {
    let d = t - a;
    let dist = d.len().clamp((l1 - l2).abs() + 1e-3, (l1 + l2) * 0.9995);
    let dir = d.norm();
    let end = a + dir * dist;
    let x = (l1 * l1 - l2 * l2 + dist * dist) / (2.0 * dist);
    let h = (l1 * l1 - x * x).max(0.0).sqrt();
    let mut pp = pole.perp(dir);
    if pp.len() < 1e-4 {
        pp = if dir.y.abs() < 0.9 { UP.perp(dir) } else { v3(0.0, 0.0, 1.0).perp(dir) };
    }
    (a + dir * x + pp.norm() * h, end)
}

#[derive(Clone, Copy, Debug)]
pub struct Xf {
    pub r: M3,
    pub p: V3,
}

/// Every joint's turn and place for a pose (in the dancer's space).
pub fn solve(b: &[V3; NJ], t: &Tgt) -> [Xf; NJ] {
    let mut x = [Xf { r: M3::I, p: V3::default() }; NJ];
    let child = |x: &[Xf; NJ], j: usize, r: M3| -> Xf {
        let pa = PARENT[j];
        Xf { r, p: x[pa].p + x[pa].r.ap(b[j] - b[pa]) }
    };
    let r0 = M3::euler(t.hip);
    x[HIPS] = Xf { r: r0, p: t.root };
    x[SPINE] = child(&x, SPINE, r0.mul(&M3::euler(t.spine)));
    x[CHEST] = child(&x, CHEST, x[SPINE].r.mul(&M3::euler(t.chest)));
    x[NECK] = child(&x, NECK, x[CHEST].r.mul(&M3::euler(t.head * 0.45)));
    x[HEAD] = child(&x, HEAD, x[NECK].r.mul(&M3::euler(t.head * 0.55)));
    let back = v3(0.0, 0.0, -1.0);
    for s in 0..2 {
        let k = sx(s);
        let rc = x[CHEST].r;
        x[CLAV[s]] = child(&x, CLAV[s], rc.mul(&M3::rz(k * t.shrug[s])));
        let sh = x[CLAV[s]].p + x[CLAV[s]].r.ap(b[UARM[s]] - b[CLAV[s]]);
        let pole = rc.ap(t.elbow[s]);
        let (e, w) = ik2(sh, sh + rc.ap(t.hand[s]), UPPER_ARM, FOREARM, pole);
        let d1 = (e - sh).norm();
        let line = (w - sh).norm();
        let off = (e - sh).perp(line);
        let f1 = if off.len() > 0.01 { off } else { pole };
        let u = arm_dir(s);
        x[UARM[s]] = Xf { r: M3::map(u, back, d1, f1), p: sh };
        let d2 = (w - e).norm();
        let rf = M3::map(u, back, d2, f1.perp(d2));
        x[FARM[s]] = Xf { r: rf, p: e };
        let wr = t.wrist[s];
        let rh = M3::axis(d2, wr.z * k).mul(&rf).mul(&M3::rz(-k * wr.x)).mul(&M3::ry(wr.y * k));
        x[HAND[s]] = Xf { r: rh, p: w };
        // legs
        let hp = x[HIPS].p + r0.ap(b[THIGH[s]] - b[HIPS]);
        let l1 = (b[SHIN[s]] - b[THIGH[s]]).len();
        let l2 = (b[FOOT[s]] - b[SHIN[s]]).len();
        let (kn, an) = ik2(hp, t.foot[s], l1, l2, t.knee[s]);
        let fwd = v3(0.0, 0.0, 1.0);
        let line = (an - hp).norm();
        let off = (kn - hp).perp(line);
        let f1 = if off.len() > 0.01 { off } else { t.knee[s] };
        x[THIGH[s]] = Xf { r: M3::map((b[SHIN[s]] - b[THIGH[s]]).norm(), fwd, (kn - hp).norm(), f1), p: hp };
        let d2 = (an - kn).norm();
        x[SHIN[s]] = Xf { r: M3::map((b[FOOT[s]] - b[SHIN[s]]).norm(), fwd, d2, f1.perp(d2)), p: kn };
        let rft = M3::ry(t.fang[s].y).mul(&M3::rx(t.fang[s].x)).mul(&M3::rz(t.fang[s].z));
        x[FOOT[s]] = Xf { r: rft, p: an };
        x[TOE[s]] = child(&x, TOE[s], rft.mul(&M3::rx(-t.toe[s])));
    }
    if t.flip.len() > 1e-5 {
        let r = M3::rv(t.flip);
        for j in x.iter_mut() {
            j.p = t.pivot + r.ap(j.p - t.pivot);
            j.r = r.mul(&j.r);
        }
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builds_a_body() {
        let t0 = std::time::Instant::now();
        let b = build(1400);
        let el = t0.elapsed().as_secs_f32();
        println!("body: {} verts, {} tris, {} edges in {:.3}s", b.pos.len(), b.tris.len(), b.edges.len(), el);
        assert!(b.tris.len() <= 1400 && b.tris.len() > 1000);
        // a closed skin: every edge has two triangles
        let mut count = std::collections::HashMap::new();
        for t in &b.tris {
            for i in 0..3 {
                let (a, c) = (t[i], t[(i + 1) % 3]);
                *count.entry((a.min(c), a.max(c))).or_insert(0) += 1;
            }
        }
        let open = count.values().filter(|c| **c != 2).count();
        println!("open or crowded edges: {open}");
        let lo = b.pos.iter().fold(1e9f32, |m, p| m.min(p.y));
        let hi = b.pos.iter().fold(-1e9f32, |m, p| m.max(p.y));
        println!("height {lo:.3}..{hi:.3}");
        assert!(hi > 1.75 && hi < 1.86 && lo < 0.02);
    }
    #[test]
    fn reaches() {
        let b = bind();
        let x = solve(&b, &Tgt::stand());
        let foot = x[FOOT[0]].p;
        assert!((foot - v3(0.11, ANKLE, 0.0)).len() < 0.03, "{foot:?}");
    }
}
