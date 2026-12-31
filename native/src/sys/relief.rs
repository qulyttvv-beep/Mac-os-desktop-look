// App icons in relief: what Windows has for an app (a flat picture on a tile, on a disc or on
// nothing) becomes a solid object, lit by the same studio the shell's own icons were rendered
// in (tools/icons/common.hlsl). First the picture is taken apart: which plate it stands on,
// and what stands on the plate. Then both get a height, and light, shadow and shine follow
// from that. Everything on the CPU, on the icon thread.
use std::sync::OnceLock;

/// The size of the picture, and the plate's share of it.
pub const N: usize = 256;
pub const SHAPE: f32 = 0.92;
/// Half the plate, px.
const HALF: f32 = N as f32 * SHAPE / 2.0;
const MID: f32 = N as f32 / 2.0;

type V3 = [f32; 3];

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn mix3(a: V3, b: V3, t: f32) -> V3 {
    [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)]
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-9);
    [a[0] / l, a[1] / l, a[2] / l]
}
fn lum(c: V3) -> f32 {
    c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
}
fn hex(c: u32) -> V3 {
    [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0]
}

/// sRGB -> light and light -> what the screen shows: as it is up to KNEE, then a soft shoulder,
/// so that a white symbol has room for a highlight.
struct Curves {
    lin: Vec<f32>,
    dev: Vec<f32>,
}
const LIGHT_MAX: f32 = 2.0;
const KNEE: f32 = 0.88;
fn curves() -> &'static Curves {
    static C: OnceLock<Curves> = OnceLock::new();
    C.get_or_init(|| Curves {
        lin: (0..=1024).map(|i| (i as f32 / 1024.0).powf(2.2)).collect(),
        dev: (0..=2048)
            .map(|i| {
                let x = i as f32 / 2048.0 * LIGHT_MAX;
                let y = if x < KNEE { x } else { KNEE + (1.0 - KNEE) * (1.0 - (-(x - KNEE) / (1.0 - KNEE)).exp()) };
                y.powf(1.0 / 2.2)
            })
            .collect(),
    })
}
fn look_up(t: &[f32], x: f32) -> f32 {
    let f = x.clamp(0.0, 1.0) * (t.len() - 1) as f32;
    let i = (f as usize).min(t.len() - 2);
    mix(t[i], t[i + 1], f - i as f32)
}
fn lin(c: V3) -> V3 {
    let t = &curves().lin;
    [look_up(t, c[0]), look_up(t, c[1]), look_up(t, c[2])]
}
/// A highlight keeps some of its hue instead of clipping channel by channel.
fn develop(c: V3) -> V3 {
    let t = &curves().dev;
    let m = c[0].max(c[1]).max(c[2]).max(1e-5);
    if m < KNEE {
        return [look_up(t, c[0] / LIGHT_MAX), look_up(t, c[1] / LIGHT_MAX), look_up(t, c[2] / LIGHT_MAX)];
    }
    let top = look_up(t, m / LIGHT_MAX).powf(2.2) / m;
    let f = |x: f32| mix(look_up(t, x / LIGHT_MAX), look_up(t, x * top / LIGHT_MAX), 0.45);
    [f(c[0]), f(c[1]), f(c[2])]
}

// ------------------------------------------------------------------ pictures
/// Premultiplied, 0..1.
#[derive(Clone)]
struct Pic {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}
impl Pic {
    fn new(w: usize, h: usize) -> Pic {
        Pic { w, h, px: vec![[0.0; 4]; w * h] }
    }
    fn from_bgra(w: usize, h: usize, px: &[u8]) -> Pic {
        let px = px
            .chunks_exact(4)
            .take(w * h)
            .map(|p| {
                let a = p[3] as f32 / 255.0;
                [p[2] as f32 / 255.0 * a, p[1] as f32 / 255.0 * a, p[0] as f32 / 255.0 * a, a]
            })
            .collect();
        Pic { w, h, px }
    }
    /// The colour of a pixel, not premultiplied.
    fn col(&self, i: usize) -> V3 {
        let p = self.px[i];
        let a = p[3].max(1e-4);
        [(p[0] / a).min(1.0), (p[1] / a).min(1.0), (p[2] / a).min(1.0)]
    }
    /// The picture at `n`x`n`, spot (x, y) of it in the middle, `k` times as big. The filter
    /// widens when it shrinks, so nothing is skipped.
    fn place(&self, n: usize, x: f32, y: f32, k: f32) -> Pic {
        let wide = (1.0 / k).max(1.0);
        let weights = |len: usize, at: f32| -> Vec<(usize, Vec<f32>)> {
            (0..n)
                .map(|i| {
                    let c = at + (i as f32 + 0.5 - n as f32 / 2.0) / k;
                    let (a, b) = ((c - 2.0 * wide - 0.5).ceil().max(0.0), (c + 2.0 * wide - 0.5).floor().min(len as f32 - 1.0));
                    if b < a {
                        return (0, vec![]);
                    }
                    // (what lies outside counts as see-through: the sum is over all of the filter)
                    let v: Vec<f32> = (a as usize..=b as usize).map(|j| cubic((j as f32 + 0.5 - c) / wide) / wide).collect();
                    (a as usize, v)
                })
                .collect()
        };
        let (wx, wy) = (weights(self.w, x), weights(self.h, y));
        let mut rows = vec![[0f32; 4]; n * self.h];
        for j in 0..self.h {
            let src = &self.px[j * self.w..(j + 1) * self.w];
            for (i, (a, v)) in wx.iter().enumerate() {
                let mut s = [0f32; 4];
                for (q, w) in src[*a..].iter().zip(v) {
                    for c in 0..4 {
                        s[c] += q[c] * w;
                    }
                }
                rows[j * n + i] = s;
            }
        }
        let mut o = Pic::new(n, n);
        for (j, (a, v)) in wy.iter().enumerate() {
            for (m, w) in v.iter().enumerate() {
                let r = &rows[(a + m) * n..(a + m + 1) * n];
                for (d, s) in o.px[j * n..(j + 1) * n].iter_mut().zip(r) {
                    for c in 0..4 {
                        d[c] += s[c] * w;
                    }
                }
            }
        }
        for p in &mut o.px {
            p[3] = p[3].clamp(0.0, 1.0);
            for c in 0..3 {
                p[c] = p[c].clamp(0.0, p[3]);
            }
        }
        o
    }
    /// A finished disc stretched to the plate's outline: the middle stays, the rim moves out.
    fn stretch(&self) -> Pic {
        let mut o = Pic::new(N, N);
        for y in 0..N {
            for x in 0..N {
                let (dx, dy) = (x as f32 + 0.5 - MID, y as f32 + 0.5 - MID);
                let l = (dx * dx + dy * dy).sqrt().max(1e-3);
                let (a, b) = ((dx / l).abs(), (dy / l).abs());
                // how far out the plate reaches this way
                let far = HALF / (a.powi(5) + b.powi(5)).powf(0.2);
                let k = mix(1.0, HALF / far, smooth(0.62, 1.0, l / far));
                let (sx, sy) = ((MID + dx * k - 0.5).clamp(0.0, N as f32 - 1.001), (MID + dy * k - 0.5).clamp(0.0, N as f32 - 1.001));
                let (i, j) = (sx as usize, sy as usize);
                let (tx, ty) = (sx - i as f32, sy - j as f32);
                let q = j * N + i;
                for c in 0..4 {
                    o.px[y * N + x][c] = mix(mix(self.px[q][c], self.px[q + 1][c], tx), mix(self.px[q + N][c], self.px[q + N + 1][c], tx), ty);
                }
            }
        }
        o
    }
}

/// An old small picture, `k` times enlarged by place(): smooth but soft. Its edges are drawn
/// together again: every pixel moves towards the nearer one of the two extremes around it.
fn crisp(p: &mut Pic, k: f32) {
    let (w, h) = (p.w, p.h);
    // (steps of single pixels are rounded off first)
    for c in 0..4 {
        let mut v: Vec<f32> = p.px.iter().map(|q| q[c]).collect();
        blur(&mut v, w, h, 0.34 * k);
        for (q, v) in p.px.iter_mut().zip(v) {
            q[c] = v;
        }
    }
    let src = p.clone();
    let l: Vec<f32> = (0..w * h).map(|i| lum(src.col(i))).collect();
    let r = (0.95 * k).round().max(1.0) as i32;
    let ways: Vec<(i32, i32)> = (-r..=r).flat_map(|y| (-r..=r).map(move |x| (x, y))).filter(|(x, y)| x * x + y * y <= r * r + 1).collect();
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let i = (y * w as i32 + x) as usize;
            if src.px[i][3] < 0.004 {
                continue;
            }
            let (mut a0, mut a1) = (1f32, 0f32);
            let (mut lo, mut hi) = (i, i);
            for (dx, dy) in &ways {
                let (xx, yy) = (x + dx, y + dy);
                if xx < 0 || yy < 0 || xx >= w as i32 || yy >= h as i32 {
                    continue;
                }
                let j = (yy * w as i32 + xx) as usize;
                let a = src.px[j][3];
                a0 = a0.min(a);
                a1 = a1.max(a);
                if a > 0.4 {
                    if l[j] < l[lo] { lo = j; }
                    if l[j] > l[hi] { hi = j; }
                }
            }
            let steep = |t: f32| smooth(0.24, 0.76, t);
            let a = if a1 - a0 > 0.02 { mix(a0, a1, steep((src.px[i][3] - a0) / (a1 - a0))) } else { src.px[i][3] };
            let (c, c0, c1) = (src.col(i), src.col(lo), src.col(hi));
            let d = sub(c1, c0);
            let ll = dot(d, d);
            let c = if ll > 0.002 {
                let t = (dot(sub(c, c0), d) / ll).clamp(0.0, 1.0);
                let m = steep(t) - t;
                [(c[0] + d[0] * m).clamp(0.0, 1.0), (c[1] + d[1] * m).clamp(0.0, 1.0), (c[2] + d[2] * m).clamp(0.0, 1.0)]
            } else {
                c
            };
            p.px[i] = [c[0] * a, c[1] * a, c[2] * a, a];
        }
    }
}

/// Catmull-Rom: sharp, hardly any ringing.
fn cubic(x: f32) -> f32 {
    let x = x.abs();
    if x < 1.0 {
        1.5 * x * x * x - 2.5 * x * x + 1.0
    } else if x < 2.0 {
        -0.5 * x * x * x + 2.5 * x * x - 4.0 * x + 2.0
    } else {
        0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Bounds {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}
impl Bounds {
    fn w(&self) -> usize {
        self.x1 - self.x0 + 1
    }
    fn h(&self) -> usize {
        self.y1 - self.y0 + 1
    }
}
fn bounds(w: usize, h: usize, on: impl Fn(usize) -> bool) -> Option<Bounds> {
    let mut b = Bounds { x0: w, y0: h, x1: 0, y1: 0 };
    for y in 0..h {
        for x in 0..w {
            if on(y * w + x) {
                b = Bounds { x0: b.x0.min(x), y0: b.y0.min(y), x1: b.x1.max(x), y1: b.y1.max(y) };
            }
        }
    }
    (b.x0 <= b.x1 && b.y0 <= b.y1).then_some(b)
}

/// Distance to the edge of a soft mask in px, below 0 inside, good to a fraction of a pixel:
/// a pixel half covered lies on the edge (Felzenszwalb and Huttenlocher's transform).
fn distance(m: &[f32], w: usize, h: usize) -> Vec<f32> {
    let far = 1e10f32;
    let run = |init: &dyn Fn(f32) -> f32| -> Vec<f32> {
        let mut g: Vec<f32> = m.iter().map(|&a| init(a)).collect();
        let n = w.max(h);
        let (mut f, mut v, mut z) = (vec![0f32; n], vec![0usize; n], vec![0f32; n + 1]);
        let mut line = |g: &mut [f32], from: usize, step: usize, len: usize| {
            for i in 0..len {
                f[i] = g[from + i * step];
            }
            let mut k = 0usize;
            v[0] = 0;
            z[0] = -far;
            z[1] = far;
            for q in 1..len {
                loop {
                    let r = v[k];
                    let s = ((f[q] + (q * q) as f32) - (f[r] + (r * r) as f32)) / (2 * q - 2 * r) as f32;
                    if s <= z[k] && k > 0 {
                        k -= 1;
                        continue;
                    }
                    if s <= z[k] {
                        v[0] = q;
                        z[1] = far;
                    } else {
                        k += 1;
                        v[k] = q;
                        z[k] = s;
                        z[k + 1] = far;
                    }
                    break;
                }
            }
            k = 0;
            for q in 0..len {
                while z[k + 1] < q as f32 {
                    k += 1;
                }
                let d = q as f32 - v[k] as f32;
                g[from + q * step] = d * d + f[v[k]];
            }
        };
        for x in 0..w {
            line(&mut g, x, w, h);
        }
        for y in 0..h {
            line(&mut g, y * w, 1, w);
        }
        g
    };
    let out = run(&|a| if a >= 0.996 { 0.0 } else if a <= 0.004 { far } else { (0.5 - a).max(0.0).powi(2) });
    let ins = run(&|a| if a <= 0.004 { 0.0 } else if a >= 0.996 { far } else { (a - 0.5).max(0.0).powi(2) });
    out.iter().zip(&ins).map(|(o, i)| o.max(0.0).sqrt().min(1e4) - i.max(0.0).sqrt().min(1e4)).collect()
}

/// Three box blurs: near enough to a Gaussian of deviation `s`.
fn blur(v: &mut [f32], w: usize, h: usize, s: f32) {
    let r = (((4.0 * s * s + 1.0).sqrt() - 1.0) / 2.0).max(0.0);
    let (ri, edge) = (r.floor() as usize, r.fract());
    let k = 1.0 / (2.0 * r + 1.0);
    // a line with its ends drawn out, so that nothing has to be clamped on the way
    let pad = ri + 1;
    let mut line = vec![0f32; w.max(h) + 2 * pad];
    let mut out = vec![0f32; w.max(h)];
    for (lines, len, step, next) in [(h, w, 1, w), (w, h, w, 1)] {
        for l in 0..lines {
            for (t, q) in line[pad..pad + len].iter_mut().zip(v[l * next..].iter().step_by(step)) {
                *t = *q;
            }
            for _ in 0..3 {
                let (a, b) = (line[pad], line[pad + len - 1]);
                line[..pad].fill(a);
                line[pad + len..2 * pad + len].fill(b);
                let mut sum: f32 = line[pad - ri..=pad + ri].iter().sum();
                for i in 0..len {
                    let (l, r) = (line[i], line[i + 2 * pad]);
                    out[i] = (sum + edge * (l + r)) * k;
                    sum += r - line[i + 1];
                }
                line[pad..pad + len].copy_from_slice(&out[..len]);
            }
            for (t, q) in line[pad..pad + len].iter().zip(v[l * next..].iter_mut().step_by(step)) {
                *q = *t;
            }
        }
    }
}

// ------------------------------------------------------------------ taking the picture apart
/// A smooth colour over a tile: a polynomial in x and y (-1..1 across it), kept to the range
/// of colours that were really there.
#[derive(Clone, Debug)]
struct Ground {
    c: [[f32; 6]; 3],
    lo: V3,
    hi: V3,
}
fn terms(x: f32, y: f32) -> [f32; 6] {
    [1.0, x, y, x * x, x * y, y * y]
}
impl Ground {
    fn at(&self, x: f32, y: f32) -> V3 {
        let t = terms(x, y);
        let mut o = [0.0; 3];
        for i in 0..3 {
            let v: f32 = self.c[i].iter().zip(&t).map(|(a, b)| a * b).sum();
            o[i] = v.clamp(self.lo[i], self.hi[i]);
        }
        o
    }
    /// Least squares over (x, y, colour, weight) with the first `n` terms.
    fn fit(pts: &[(f32, f32, V3, f32)], n: usize) -> Option<Ground> {
        let mut m = [[0f64; 9]; 6];
        for (x, y, c, w) in pts {
            let t = terms(*x, *y);
            for i in 0..n {
                for j in 0..n {
                    m[i][j] += (t[i] * t[j] * w) as f64;
                }
                for k in 0..3 {
                    m[i][6 + k] += (t[i] * c[k] * w) as f64;
                }
            }
        }
        for i in 0..n {
            m[i][i] += 1e-4;
            let p = (i..n).max_by(|a, b| m[*a][i].abs().total_cmp(&m[*b][i].abs()))?;
            m.swap(i, p);
            if m[i][i].abs() < 1e-9 {
                return None;
            }
            for r in 0..n {
                if r != i {
                    let f = m[r][i] / m[i][i];
                    for c in i..9 {
                        m[r][c] -= f * m[i][c];
                    }
                }
            }
        }
        let mut g = Ground { c: [[0.0; 6]; 3], lo: [1.0; 3], hi: [0.0; 3] };
        for i in 0..n {
            for k in 0..3 {
                g.c[k][i] = (m[i][6 + k] / m[i][i]) as f32;
            }
        }
        for (_, _, c, w) in pts {
            if *w > 0.5 {
                for k in 0..3 {
                    g.lo[k] = g.lo[k].min(c[k]);
                    g.hi[k] = g.hi[k].max(c[k]);
                }
            }
        }
        Some(g)
    }
}

/// The outline of a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Outline {
    /// square, its corners rounded by this share of its width
    Tile(f32),
    Disc,
    Free,
}

/// What a tile or a disc is made of.
struct Split {
    ground: Ground,
    /// the outline that was left away, px
    inset: f32,
    /// what stands on it, premultiplied
    top: Pic,
    /// what is only printed on it: faint patterns
    print: Option<Pic>,
    /// share of the rim it covers
    touches: f32,
    seen: Seen,
}
/// How well the ground fits, and how much is on it (shares of the tile).
#[derive(Clone, Copy, Debug)]
struct Seen {
    rms: f32,
    share: f32,
    printed: f32,
}

fn outline(p: &Pic, b: &Bounds) -> (Outline, Vec<bool>) {
    let (w, h) = (p.w, p.h);
    // the silhouette without its holes
    let mut out = vec![false; w * h];
    let mut stack: Vec<usize> = vec![];
    let open = |i: usize| p.px[i][3] < 0.5;
    for x in 0..w {
        stack.extend([x, (h - 1) * w + x]);
    }
    for y in 0..h {
        stack.extend([y * w, y * w + w - 1]);
    }
    while let Some(i) = stack.pop() {
        if out[i] || !open(i) {
            continue;
        }
        out[i] = true;
        let (x, y) = (i % w, i / w);
        if x > 0 { stack.push(i - 1); }
        if x + 1 < w { stack.push(i + 1); }
        if y > 0 { stack.push(i - w); }
        if y + 1 < h { stack.push(i + w); }
    }
    let full: Vec<bool> = out.iter().map(|o| !o).collect();
    let (bw, bh) = (b.w() as f32, b.h() as f32);
    let (cx, cy) = (b.x0 as f32 + bw / 2.0, b.y0 as f32 + bh / 2.0);
    let mut miss = [0f32; 4];
    for y in b.y0..=b.y1 {
        for x in b.x0..=b.x1 {
            if !full[y * w + x] {
                miss[(x as f32 + 0.5 > cx) as usize + 2 * (y as f32 + 0.5 > cy) as usize] += 1.0;
            }
        }
    }
    // a corner rounded by r misses (1 - pi/4) r^2
    let r = miss.map(|m| (m / 0.2146).sqrt());
    let (lo, hi) = (r.iter().cloned().fold(f32::MAX, f32::min), r.iter().cloned().fold(0.0, f32::max));
    let mean = r.iter().sum::<f32>() / 4.0;
    let side = bw.min(bh);
    if hi - lo > side * 0.12 {
        return (Outline::Free, full);
    }
    let r = mean.min(side / 2.0);
    let (mut both, mut any) = (0f32, 0f32);
    for y in b.y0..=b.y1 {
        for x in b.x0..=b.x1 {
            let (dx, dy) = ((x as f32 + 0.5 - cx).abs() - (bw / 2.0 - r), (y as f32 + 0.5 - cy).abs() - (bh / 2.0 - r));
            let i = dx <= 0.0 || dy <= 0.0 || dx * dx + dy * dy <= r * r;
            let f = full[y * w + x];
            both += (i && f) as u32 as f32;
            any += (i || f) as u32 as f32;
        }
    }
    let o = if both < any * 0.975 {
        Outline::Free
    } else if r > side * 0.455 && bw.max(bh) < side * 1.06 {
        Outline::Disc
    } else {
        Outline::Tile(r / side)
    };
    (o, full)
}

fn far_off(a: V3, b: V3) -> f32 {
    let d = sub(a, b);
    dot(d, d).sqrt()
}

/// Take a tile or a disc apart, if that can be done without a trace: its ground has to be one
/// smooth colour all around the rim, and what is not ground has to be clear of it.
fn split(p: &Pic, full: &[bool], b: &Bounds) -> Option<Split> {
    let (w, h) = (p.w, p.h);
    let side = b.w().max(b.h()) as f32;
    let u = side / 256.0;
    let mask: Vec<f32> = full.iter().map(|f| *f as u32 as f32).collect();
    let deep: Vec<f32> = {
        // (a frame of nothing around it, or a tile that fills the picture has no edge)
        let (pw, ph) = (w + 2, h + 2);
        let mut m = vec![0f32; pw * ph];
        for y in 0..h {
            m[(y + 1) * pw + 1..(y + 1) * pw + 1 + w].copy_from_slice(&mask[y * w..(y + 1) * w]);
        }
        let d = distance(&m, pw, ph);
        (0..w * h).map(|i| -d[(i / w + 1) * pw + i % w + 1]).collect()
    };
    let (cx, cy) = (b.x0 as f32 + b.w() as f32 / 2.0, b.y0 as f32 + b.h() as f32 / 2.0);
    let at = |i: usize| (((i % w) as f32 + 0.5 - cx) / (b.w() as f32 / 2.0), ((i / w) as f32 + 0.5 - cy) / (b.h() as f32 / 2.0));
    for inset in [1.6f32, 5.0, 9.0, 13.0, 17.0] {
        let inset = (inset * u).max(1.0);
        let ring: Vec<usize> = (0..w * h).filter(|&i| deep[i] >= inset && deep[i] < inset + (4.0 * u).max(1.5) && p.px[i][3] > 0.9).collect();
        if ring.len() < 40 {
            continue;
        }
        // the colour along the rim, whatever crosses it left out step by step
        let mut pts: Vec<(f32, f32, V3, f32)> = ring.iter().map(|&i| { let (x, y) = at(i); (x, y, p.col(i), 1.0) }).collect();
        let mut g = Ground::fit(&pts, 3)?;
        for s in [0.4f32, 0.25, 0.16, 0.1, 0.07, 0.05, 0.05] {
            for q in &mut pts {
                let r = far_off(q.2, g.at(q.0, q.1)) / s;
                q.3 = if r < 1.0 { (1.0 - r * r) * (1.0 - r * r) } else { 0.0 };
            }
            g = Ground::fit(&pts, 3)?;
            g.lo = [0.0; 3];
            g.hi = [1.0; 3];
        }
        let inl = pts.iter().filter(|q| q.3 > 0.0).count() as f32 / pts.len() as f32;
        if inl < 0.62 {
            continue;
        }
        // everything the same smooth colour runs on into
        let mut on = vec![false; w * h];
        let mut rms = 0.0;
        for (step, near) in [(0.030f32, 0.14f32), (0.030, 0.07), (0.035, 0.05)] {
            on.iter_mut().for_each(|o| *o = false);
            let mut stack: Vec<usize> = ring.iter().zip(&pts).filter(|(_, q)| q.3 > 0.0).map(|(i, _)| *i).collect();
            for &i in &stack {
                on[i] = true;
            }
            while let Some(i) = stack.pop() {
                let (x, y, c) = (i % w, i / w, p.col(i));
                for (ok, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (y > 0, i.wrapping_sub(w)), (y + 1 < h, i + w)] {
                    if !ok || on[j] || deep[j] < inset || p.px[j][3] < 0.9 {
                        continue;
                    }
                    let (d, (qx, qy)) = (p.col(j), at(j));
                    if (0..3).all(|k| (d[k] - c[k]).abs() < step) && far_off(d, g.at(qx, qy)) < near {
                        on[j] = true;
                        stack.push(j);
                    }
                }
            }
            let all: Vec<(f32, f32, V3, f32)> = (0..w * h).filter(|&i| on[i]).step_by(2).map(|i| { let (x, y) = at(i); (x, y, p.col(i), 1.0) }).collect();
            g = Ground::fit(&all, 6)?;
            rms = (all.iter().map(|q| far_off(q.2, g.at(q.0, q.1)).powi(2)).sum::<f32>() / all.len().max(1) as f32).sqrt();
        }
        let area = deep.iter().filter(|d| **d >= inset).count() as f32;
        let cover = on.iter().filter(|o| **o).count() as f32 / area;
        if cover < 0.17 || rms > 0.03 {
            continue;
        }
        return take_off(p, &deep, inset, g, rms, area, &ring, &at);
    }
    None
}

/// The largest value within `d` px to every side.
fn most_near(v: &[f32], w: usize, h: usize, d: usize) -> Vec<f32> {
    let mut a = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            a[y * w + x] = v[y * w + x.saturating_sub(d)..=y * w + (x + d).min(w - 1)].iter().cloned().fold(0.0, f32::max);
        }
    }
    let mut b = a.clone();
    for y in 0..h {
        for yy in y.saturating_sub(d)..=(y + d).min(h - 1) {
            for x in 0..w {
                b[y * w + x] = b[y * w + x].max(a[yy * w + x]);
            }
        }
    }
    b
}

/// What stands on the ground `g`, cut out with soft edges: a pixel on the edge is a mix of the
/// ground and of a colour near by, and which mix it is says how much of it belongs to what.
fn take_off(p: &Pic, deep: &[f32], inset: f32, ground: Ground, rms: f32, area: f32, ring: &[usize], at: &dyn Fn(usize) -> (f32, f32)) -> Option<Split> {
    let (w, h) = (p.w, p.h);
    let low = (rms * 3.5).max(0.04);
    let b: Vec<V3> = (0..w * h).map(|i| { let (x, y) = at(i); ground.at(x, y) }).collect();
    let r: Vec<f32> = (0..w * h).map(|i| if deep[i] >= inset - 0.5 { far_off(p.col(i), b[i]) } else { 0.0 }).collect();
    let mut top = Pic::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if r[i] <= low {
                continue;
            }
            let c = p.col(i);
            let q = sub(c, b[i]);
            let around = || (y.saturating_sub(2)..=(y + 2).min(h - 1)).flat_map(move |yy| (x.saturating_sub(2)..=(x + 2).min(w - 1)).map(move |xx| (xx, yy)));
            let (mut edge, mut most) = (false, 0f32);
            for (xx, yy) in around() {
                let j = yy * w + xx;
                if deep[j] >= inset - 0.5 {
                    edge |= r[j] <= low && xx.abs_diff(x) + yy.abs_diff(y) < 3;
                    most = most.max(r[j]);
                }
            }
            let mut best = None::<(f32, f32, V3)>;
            if edge {
                // of the colours that stand well clear of the ground, the one that explains it best
                for (xx, yy) in around() {
                    let j = yy * w + xx;
                    if r[j] < most * 0.6 || r[j] <= r[i] || r[j] <= low {
                        continue;
                    }
                    let d = sub(p.col(j), b[i]);
                    let k = (dot(q, d) / dot(d, d).max(1e-6)).clamp(0.0, 1.0);
                    let off = far_off(q, [d[0] * k, d[1] * k, d[2] * k]);
                    if off < 0.04 + 0.1 * r[j] && best.is_none_or(|(o, ..)| off < o) {
                        best = Some((off, k, p.col(j)));
                    }
                }
            }
            let (a, f) = match best {
                Some((_, k, f)) => (k, f),
                // the halo a resampled picture has along its edges is ground
                None if edge && most > r[i] * 3.0 => continue,
                None => (1.0, c),
            };
            top.px[i] = [f[0] * a, f[1] * a, f[2] * a, a];
        }
    }
    // a hole shows the ground: its edge is sharp all around. Where a smooth shade only passes
    // the colour of the ground, it is part of what stands there.
    let soon = most_near(&r, w, h, 3);
    let u = (area / 60000.0).sqrt().max(0.2);
    let mut broad: Vec<f32> = top.px.iter().map(|q| q[3]).collect();
    blur(&mut broad, w, h, 5.0 * u);
    let mut seen = vec![false; w * h];
    let mut stack = vec![];
    for s0 in 0..w * h {
        if seen[s0] || top.px[s0][3] >= 0.5 || deep[s0] < inset {
            continue;
        }
        let (mut part, mut rim, mut weak, mut line) = (vec![], 0u32, 0u32, 0u32);
        let mut open = false;
        stack.push(s0);
        seen[s0] = true;
        while let Some(i) = stack.pop() {
            part.push(i);
            let (x, y) = (i % w, i / w);
            for (ok, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (y > 0, i.wrapping_sub(w)), (y + 1 < h, i + w)] {
                if !ok || deep[j] < inset {
                    open = true;
                } else if top.px[j][3] >= 0.5 {
                    rim += 1;
                    // (beyond a faint line there is ground again, a shade goes on)
                    weak += (soon[j] < 0.2 && broad[j] > 0.42) as u32;
                    line += (soon[j] < 0.2 && broad[j] <= 0.42) as u32;
                } else if !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        if !open && weak * 9 > rim && line * 9 < rim {
            for i in part {
                let c = p.col(i);
                top.px[i] = [c[0], c[1], c[2], 1.0];
            }
        }
    }
    // faint lines and tiny things are printed on the ground, not standing on it
    let mut wide: Vec<f32> = top.px.iter().map(|q| q[3]).collect();
    blur(&mut wide, w, h, 2.5 * u);
    let strong: Vec<bool> = (0..w * h).map(|i| top.px[i][3] > 0.5 && (r[i] > 0.34 || (wide[i] > 0.62 && (r[i] > 0.16 || r[i] <= low)))).collect();
    let mut keep = vec![false; w * h];
    seen.iter_mut().for_each(|s| *s = false);
    let mut big = 0.0;
    for s0 in 0..w * h {
        if !strong[s0] || seen[s0] {
            continue;
        }
        let (mut part, mut in_most) = (vec![], 0f32);
        stack.push(s0);
        seen[s0] = true;
        while let Some(i) = stack.pop() {
            part.push(i);
            in_most = in_most.max(deep[i]);
            let (x, y) = (i % w, i / w);
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = yy * w + xx;
                    if strong[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        // (what only runs along the rim is a leftover of the outline)
        if part.len() as f32 > area * 0.0007 && in_most > inset + 9.0 * u {
            big += part.len() as f32;
            for i in part {
                keep[i] = true;
            }
        }
    }
    let share = big / area;
    if !(0.012..0.86).contains(&share) {
        return None;
    }
    // a faint part in the middle of solid ones belongs to them
    seen.iter_mut().for_each(|s| *s = false);
    for s0 in 0..w * h {
        if seen[s0] || keep[s0] || top.px[s0][3] < 0.5 {
            continue;
        }
        let (mut part, mut solid, mut bare) = (vec![], 0u32, 0u32);
        stack.push(s0);
        seen[s0] = true;
        while let Some(i) = stack.pop() {
            part.push(i);
            let (x, y) = (i % w, i / w);
            for (ok, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (y > 0, i.wrapping_sub(w)), (y + 1 < h, i + w)] {
                if !ok || top.px[j][3] < 0.5 {
                    bare += 1;
                } else if keep[j] {
                    solid += 1;
                } else if !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        if solid > bare * 3 {
            for i in part {
                keep[i] = true;
            }
        }
    }
    // (with the soft edge around what is kept)
    let mut near: Vec<f32> = keep.iter().map(|k| *k as u32 as f32).collect();
    near = distance(&near, w, h);
    let mut print = Pic::new(w, h);
    let mut printed = 0.0;
    for i in 0..w * h {
        if near[i] > 2.6 && top.px[i][3] > 0.0 {
            if deep[i] > inset + 5.0 * u {
                print.px[i] = top.px[i];
                printed += top.px[i][3];
            }
            top.px[i] = [0.0; 4];
        }
    }
    // a ground that is full of faint things, or a restless one, is a picture
    if printed > area * if rms > 0.015 { 0.045 } else if rms > 0.006 { 0.09 } else { 0.18 } {
        return None;
    }
    let touches = ring.iter().filter(|&&i| top.px[i][3] > 0.5).count() as f32 / ring.len() as f32;
    let seen = Seen { rms, share, printed: printed / area };
    Some(Split { ground, inset: inset + 1.5 * u, top, print: (printed > area * 0.004).then_some(print), touches, seen })
}

// ------------------------------------------------------------------ light
/// How bright a surface is that looks towards (x, y, z), for each x and y: by the big soft
/// lamp above, by the walls of the studio, and by what its lacquer mirrors.
struct Studio {
    key: Vec<f32>,
    walls: Vec<f32>,
    shine: Vec<f32>,
    /// key and walls on a surface that looks straight at us, and what that one mirrors
    face: f32,
    flat: f32,
}
const LUT: usize = 49;
const KEY_P: V3 = [-0.9, 4.2, 3.4];
const KEY_N: V3 = [0.1178, -0.7852, -0.6085];
const KEY_U: f32 = 2.3;
const KEY_V: V3 = [0.0, -0.7606, 0.9815];
const KEY_L: f32 = 11.3;
const KEY_A: f32 = 4.0 * 2.3 * 1.2417;

/// What is seen in a direction (without the lamp): tools/icons/common.hlsl's studio().
fn walls(d: V3) -> f32 {
    let mut c = mix(0.135, 0.895, smooth(-0.7, 0.95, d[1]));
    c *= mix(1.0, 0.6, smooth(0.2, 1.0, d[2]));
    c *= mix(1.0, 0.22, smooth(0.12, -0.30, d[1]) * smooth(0.1, -0.6, d[2]));
    c + 8.0 * smooth(0.16, 0.55, d[1]) * smooth(0.42, -0.10, d[2]) * smooth(1.0, 0.45, d[0].abs())
}
/// The lamp itself, seen in a direction from the middle of the plate.
fn lamp(d: V3) -> f32 {
    let dn = dot(d, KEY_N);
    if dn >= 0.0 {
        return 0.0;
    }
    let t = dot(KEY_P, KEY_N) / dn;
    let q = [d[0] * t - KEY_P[0], d[1] * t - KEY_P[1], d[2] * t - KEY_P[2]];
    let (u, v) = ((q[0] / KEY_U).abs(), (dot(q, KEY_V) / dot(KEY_V, KEY_V)).abs());
    KEY_L * 1.25 * smooth(1.0, 0.82, u) * smooth(1.0, 0.82, v)
}
fn around(n: V3, v: V3) -> V3 {
    let s = if n[2] >= 0.0 { 1.0 } else { -1.0 };
    let a = -1.0 / (s + n[2]);
    let b = n[0] * n[1] * a;
    [
        v[0] * (1.0 + s * n[0] * n[0] * a) + v[1] * b + v[2] * n[0],
        v[0] * s * b + v[1] * (s + n[1] * n[1] * a) + v[2] * n[1],
        -v[0] * s * n[0] - v[1] * n[1] + v[2] * n[2],
    ]
}
/// Spots of the lamp, as directions from the middle of the plate and how much each gives.
fn lamp_spots(n: usize) -> Vec<(V3, f32)> {
    let mut v = vec![];
    for i in 0..n {
        for j in 0..n {
            let (a, b) = ((i as f32 + 0.5) / n as f32 * 2.0 - 1.0, (j as f32 + 0.5) / n as f32 * 2.0 - 1.0);
            let q = [KEY_P[0] + KEY_U * a, KEY_P[1] + KEY_V[1] * b, KEY_P[2] + KEY_V[2] * b];
            let r2 = dot(q, q);
            let l = unit(q);
            v.push((l, KEY_L * dot(l, KEY_N).abs() * KEY_A / (std::f32::consts::PI * r2) / (n * n) as f32));
        }
    }
    v
}

fn studio() -> &'static Studio {
    static S: OnceLock<Studio> = OnceLock::new();
    S.get_or_init(|| {
        let spots = lamp_spots(6);
        // evenly spread over the unit disc
        let disc: Vec<(f32, f32)> = (0..96).map(|i| (((i as f32 + 0.5) / 96.0).sqrt(), i as f32 * 2.399_963)).collect();
        let mut s = Studio { key: vec![0.0; LUT * LUT], walls: vec![0.0; LUT * LUT], shine: vec![0.0; LUT * LUT], face: 1.0, flat: 0.0 };
        for j in 0..LUT {
            for i in 0..LUT {
                let (mut x, mut y) = (i as f32 / (LUT - 1) as f32 * 2.0 - 1.0, j as f32 / (LUT - 1) as f32 * 2.0 - 1.0);
                let l = (x * x + y * y).sqrt();
                if l > 0.985 {
                    x *= 0.985 / l;
                    y *= 0.985 / l;
                }
                let n = [x, y, (1.0 - x * x - y * y).sqrt()];
                let o = j * LUT + i;
                s.key[o] = spots.iter().map(|(l, k)| dot(n, *l).max(0.0) * k).sum();
                let (mut w, mut m) = (0.0, 0.0);
                for (r, a) in &disc {
                    let d = around(n, [r * a.cos(), r * a.sin(), (1.0 - r * r).sqrt()]);
                    w += walls(d);
                    // a facet of the lacquer (roughness 0.27), and what it mirrors
                    let t = 0.27f32 * 0.27 * (r * r / (1.0 - r * r * 0.985)).sqrt();
                    let k = 1.0 / (1.0 + t * t).sqrt();
                    let f = around(n, [t * k * a.cos(), t * k * a.sin(), k]);
                    let e = [2.0 * f[2] * f[0], 2.0 * f[2] * f[1], 2.0 * f[2] * f[2] - 1.0];
                    if dot(e, n) > 0.0 {
                        let fresnel = 0.05 + 0.95 * (1.0 - f[2].clamp(0.0, 1.0)).powi(5);
                        m += (walls(e) + lamp(e)) * fresnel;
                    }
                }
                s.walls[o] = w / disc.len() as f32;
                s.shine[o] = m / disc.len() as f32;
            }
        }
        let c = LUT * LUT / 2;
        s.face = s.key[c] + s.walls[c];
        s.flat = s.shine[c];
        s
    })
}
impl Studio {
    /// (lamp, walls, shine) for a surface normal; y points up. The shine is what a surface
    /// mirrors beyond a flat one: flat faces keep the very colour they have in the picture.
    fn at(&self, x: f32, y: f32) -> (f32, f32, f32) {
        let f = |v: f32| ((v.clamp(-1.0, 1.0) + 1.0) / 2.0 * (LUT - 1) as f32).min(LUT as f32 - 1.001);
        let (fx, fy) = (f(x), f(y));
        let (i, j) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - i as f32, fy - j as f32);
        let o = j * LUT + i;
        let g = |t: &[f32]| mix(mix(t[o], t[o + 1], tx), mix(t[o + LUT], t[o + LUT + 1], tx), ty);
        (g(&self.key), g(&self.walls), (g(&self.shine) - self.flat).max(0.0))
    }
}

/// How much of the lamp and of the walls each spot of the plate still sees, with something of
/// height `z` (px) standing around it. At half the size: shadows are soft.
fn shadows(z: &[f32]) -> (Vec<f32>, Vec<f32>) {
    const M: usize = N / 2;
    let mut s = vec![0f32; M * M];
    let mut most = 0f32;
    for y in 0..M {
        for x in 0..M {
            let i = y * 2 * N + x * 2;
            s[y * M + x] = (z[i] + z[i + 1] + z[i + N] + z[i + N + 1]) / 8.0;
            most = most.max(s[y * M + x]);
        }
    }
    if most <= 0.0 {
        return (vec![1.0; N * N], vec![1.0; N * N]);
    }
    // Every step of a ray is the same shift for all of the picture: `f` gets each pixel's own
    // height, the height (dx, dy) away from it, and its place in `to`. What lies outside is low.
    let shifted = |dx: f32, dy: f32, to: &mut [f32], f: &dyn Fn(&mut [f32], &[f32], [&[f32]; 4], [f32; 4])| {
        let (ix, iy) = (dx.floor() as i32, dy.floor() as i32);
        let (tx, ty) = (dx - ix as f32, dy - iy as f32);
        let k = [(1.0 - tx) * (1.0 - ty), tx * (1.0 - ty), (1.0 - tx) * ty, tx * ty];
        let m = M as i32;
        let (x0, x1) = ((-ix).max(0), (m - 1 - ix).min(m));
        let (y0, y1) = ((-iy).max(0), (m - 1 - iy).min(m));
        if x0 >= x1 {
            return;
        }
        let n = (x1 - x0) as usize;
        for y in y0..y1 {
            let o = (y * m + x0) as usize;
            let q = ((y + iy) * m + x0 + ix) as usize;
            f(&mut to[o..o + n], &s[o..o + n], [&s[q..q + n], &s[q + 1..q + 1 + n], &s[q + M..q + M + n], &s[q + M + 1..q + M + 1 + n]], k);
        }
    };
    let (mut key, mut sky) = (vec![0f32; M * M], vec![0f32; M * M]);
    let mut part = vec![0f32; M * M];
    let spots = lamp_spots(5);
    let total: f32 = spots.iter().map(|(l, k)| l[2] * k).sum();
    for (l, k) in &spots {
        let (dx, dy, k) = (l[0] / l[2], -l[1] / l[2], l[2] * k / total);
        part.fill(1.0);
        for i in 0..8 {
            // the height of the ray that far out
            let up = most * ((i as f32 + 0.6) / 8.0).powf(1.4);
            shifted(dx * up, dy * up, &mut part, &|to, own, [a, b, c, d], w| {
                for (i, to) in to.iter_mut().enumerate() {
                    let z = a[i] * w[0] + b[i] * w[1] + c[i] * w[2] + d[i] * w[3];
                    // (soft over a pixel's height, or 25 spots show as 25 edges)
                    let v = 1.0 - (z - own[i] - up) * (1.0 / 1.2);
                    *to = if v < *to { v } else { *to };
                }
            });
        }
        for (s, p) in key.iter_mut().zip(&part) {
            *s += p.max(0.0) * k;
        }
    }
    for i in 0..12 {
        let a = (i as f32 + 0.5) / 12.0 * std::f32::consts::TAU;
        part.fill(0.0);
        for d in [1.5f32, 3.0, 5.0, 8.0, 12.0] {
            shifted(a.cos() * d, a.sin() * d, &mut part, &|to, own, [a, b, c, e], w| {
                for (i, to) in to.iter_mut().enumerate() {
                    let t = (a[i] * w[0] + b[i] * w[1] + c[i] * w[2] + e[i] * w[3] - own[i]) / d;
                    *to = if t > *to { t } else { *to };
                }
            });
        }
        // the part of the sky above the horizon, weighed by how straight it falls in
        for (s, t) in sky.iter_mut().zip(&part) {
            *s += 1.0 / (1.0 + t * t) / 12.0;
        }
    }
    blur(&mut key, M, M, 0.8);
    blur(&mut sky, M, M, 0.8);
    let big = |v: Vec<f32>| -> Vec<f32> {
        (0..N * N)
            .map(|i| {
                let (x, y) = ((((i % N) as f32 - 0.5) / 2.0).max(0.0), (((i / N) as f32 - 0.5) / 2.0).max(0.0));
                let (a, b) = ((x as usize).min(M - 2), (y as usize).min(M - 2));
                let (tx, ty) = ((x - a as f32).min(1.0), (y - b as f32).min(1.0));
                let o = b * M + a;
                mix(mix(v[o], v[o + 1], tx), mix(v[o + M], v[o + M + 1], tx), ty)
            })
            .collect()
    };
    (big(key), big(sky))
}

// ------------------------------------------------------------------ the plate
/// |x|^5 + |y|^5 = r^5, about how far away it is (px, below 0 inside), and which way is out.
fn squircle(x: f32, y: f32) -> (f32, f32, f32) {
    let (ax, ay) = (x.abs() / HALF, y.abs() / HALF);
    let (a4, b4) = (ax * ax * ax * ax, ay * ay * ay * ay);
    let k = (a4 * ax + b4 * ay).max(1e-9).powf(0.2);
    let k4 = k * k * k * k;
    let (gx, gy) = (a4 / k4, b4 / k4);
    let l = (gx * gx + gy * gy).sqrt().max(1e-6);
    ((k - 1.0) * HALF / l.max(0.6), gx / l * x.signum(), gy / l * y.signum())
}

/// The colour of the plate.
enum Plate {
    /// from the bottom to the top
    Fade(V3, V3),
    /// the ground of a tile, `k` px of the icon to one half of the tile
    Ground(Ground, f32),
    /// the picture is the plate
    Art(Pic),
}
/// Everything render() needs: px are those of the finished picture.
struct Scene {
    plate: Plate,
    print: Option<Pic>,
    top: Pic,
    /// how high it stands, how far its edge is rounded, how strongly that shows
    high: f32,
    round: f32,
    bold: f32,
    /// how far its face bulges, px
    pillow: f32,
}

/// The side away from the light, `k` as dark as it really would be.
fn shade(l: f32, k: f32) -> f32 {
    if l < 1.0 { 1.0 - (1.0 - l) * k } else { l }
}

fn render(s: &Scene) -> Vec<u8> {
    let st = studio();
    let any = s.top.px.iter().any(|p| p[3] > 0.5);
    let mut plate = vec![(0f32, 0f32, 0f32); N * N];
    for y in 0..N {
        for x in 0..N {
            plate[y * N + x] = squircle(x as f32 + 0.5 - MID, y as f32 + 0.5 - MID);
        }
    }
    // The height of what stands on the plate. A blurred mask is a distance to its edge that is
    // smooth and good to a fraction of a pixel, and thin strokes come out lower by themselves.
    // Where the plate's own edge falls away, it sinks into it.
    let (mut z, mut edge) = (vec![0f32; N * N], vec![0f32; N * N]);
    if any {
        for (m, p) in edge.iter_mut().zip(&s.top.px) {
            *m = ((p[3] - 0.25) / 0.5).clamp(0.0, 1.0);
        }
        z.copy_from_slice(&edge);
        // (its face is a little convex, or it would look like a print with a rim)
        let mut face = edge.clone();
        blur(&mut face, N, N, s.round * 1.7);
        blur(&mut edge, N, N, s.round * 0.42);
        for i in 0..N * N {
            let t = ((edge[i] - 0.33) / 0.65).clamp(0.0, 1.0);
            let f = ((face[i] - 0.3) / 0.7).clamp(0.0, 1.0);
            let sink = smooth(-1.0, 12.0, -plate[i].0);
            edge[i] = (s.round * (1.0 - (1.0 - t) * (1.0 - t)).sqrt() + s.pillow * f * (2.0 - f)) * sink;
            z[i] *= s.high * sink;
        }
    }
    let (key, sky) = shadows(&z);
    let mut out = vec![0u8; N * N * 4];
    const EDGE: f32 = 8.0;
    // The plate keeps its colour as a whole, however much shadow falls on it.
    let expose = {
        let (mut sum, mut n) = (0.0, 0.0);
        for i in (0..N * N).step_by(7) {
            if plate[i].0 < -EDGE && s.top.px[i][3] < 0.1 {
                sum += 0.74 * key[i] + 0.26 * sky[i];
                n += 1.0;
            }
        }
        if n > 60.0 { (n / sum as f32).clamp(1.0, 1.22) } else { 1.0 }
    };
    for y in 0..N {
        for x in 0..N {
            let i = y * N + x;
            let (d, gx, gy) = plate[i];
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let (px, py) = ((x as f32 + 0.5 - MID) / HALF, (y as f32 + 0.5 - MID) / HALF);
            // the plate: a little convex, its edge rounded
            let mut c = match &s.plate {
                Plate::Fade(a, b) => mix3(*a, *b, smooth(0.0, 1.0, 0.5 - py / 2.0)),
                Plate::Ground(g, k) => {
                    // (a black plate has to be seen on a dark Dock)
                    let c = g.at((x as f32 + 0.5 - MID) / k, (y as f32 + 0.5 - MID) / k);
                    let low = mix3(hex(0x141416), hex(0x2a2a2f), 0.5 - py / 2.0);
                    [c[0].max(low[0]), c[1].max(low[1]), c[2].max(low[2])]
                }
                Plate::Art(p) => p.col(i),
            };
            if let Some(p) = &s.print {
                let q = p.px[i];
                for k in 0..3 {
                    c[k] = c[k] * (1.0 - q[3]) + q[k];
                }
            }
            let t = (1.0 + d.min(0.0) / EDGE).clamp(0.0, 0.93);
            let (nx, ny) = (gx * t + 0.03 * px, -gy * t - 0.03 * py);
            let (k, w, shine) = st.at(nx, ny);
            let fall = 1.0 - 0.13 * py;
            let l = shade((k * key[i] + w * sky[i]) / st.face * expose, 0.80) * fall;
            let c = lin(c);
            let sh = shine * (0.35 + 0.65 * key[i]);
            let mut o = develop([c[0] * l + sh, c[1] * l + sh, c[2] * l + sh]);
            let q = s.top.px[i];
            if q[3] > 0.0 {
                let c = lin(s.top.col(i));
                let (xm, xp) = (edge[y * N + x.saturating_sub(1)], edge[y * N + (x + 1).min(N - 1)]);
                let (ym, yp) = (edge[y.saturating_sub(1) * N + x], edge[(y + 1).min(N - 1) * N + x]);
                let (dx, dy) = ((xm - xp) * 0.5 * s.bold, (yp - ym) * 0.5 * s.bold);
                // (never quite sideways: an edge seen along its side would mirror like glass)
                let l = 0.9 / (dx * dx + dy * dy + 0.81).sqrt();
                let (k, w, shine) = st.at(dx * l, dy * l);
                let l = shade((k + w) / st.face, 0.74) * (1.0 - 0.05 * py);
                let e = develop([c[0] * l + shine, c[1] * l + shine, c[2] * l + shine]);
                for k in 0..3 {
                    o[k] = mix(o[k], e[k], q[3]);
                }
            }
            for k in 0..3 {
                out[i * 4 + 2 - k] = (o[k].clamp(0.0, 1.0) * cov * 255.0 + 0.5) as u8;
            }
            out[i * 4 + 3] = (cov * 255.0 + 0.5) as u8;
        }
    }
    out
}

// ------------------------------------------------------------------ putting it together
/// What a picture was taken for, for the contact sheets.
#[derive(Default, Clone, Debug)]
pub struct Notes(pub String);

/// Is this hardly more than a coloured tile (a Store app's icon can be a tiny sign on one), or
/// a very small picture?
pub fn meagre(w: usize, h: usize, px: &[u8]) -> bool {
    let p = Pic::from_bgra(w, h, px);
    let Some(b) = bounds(w, h, |i| p.px[i][3] >= 0.5) else { return true };
    let side = b.w().max(b.h());
    if side <= 64 {
        return true;
    }
    if b.w().min(b.h()) <= 64 {
        return false;
    }
    // the colour of the rim, and how far what differs from it reaches
    let rim: Vec<usize> = (b.x0 + 4..=b.x1 - 4).flat_map(|x| [(b.y0 + 3) * w + x, (b.y1 - 3) * w + x]).filter(|&i| p.px[i][3] > 0.9).collect();
    let mut c = [0.0; 3];
    for &i in &rim {
        let q = p.col(i);
        for k in 0..3 {
            c[k] += q[k] / rim.len() as f32;
        }
    }
    if rim.len() < side || rim.iter().any(|&i| far_off(p.col(i), c) > 0.12) {
        return false;
    }
    let inner = bounds(w, h, |i| p.px[i][3] < 0.9 && i % w > b.x0 + 24 && i % w + 24 < b.x1 && i / w > b.y0 + 24 && i / w + 24 < b.y1 || p.px[i][3] > 0.9 && far_off(p.col(i), c) > 0.2);
    inner.is_none_or(|i| i.w().max(i.h()) * 5 < side * 2)
}

/// The plate for a white symbol with a little of one strong colour in it: that colour, darker
/// towards the bottom. None if there are several, or hardly any.
fn accent(p: &Pic) -> Option<(V3, V3)> {
    let (mut all, mut n, mut hues) = (0.0, 0.0, [0f32; 24]);
    let mut sums = [[0f32; 3]; 24];
    for i in 0..p.w * p.h {
        if p.px[i][3] < 0.8 {
            continue;
        }
        n += 1.0;
        let c = p.col(i);
        let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
        let d = hi - lo;
        if d < 0.35 {
            continue;
        }
        let hue = if hi == c[0] { (c[1] - c[2]) / d } else if hi == c[1] { 2.0 + (c[2] - c[0]) / d } else { 4.0 + (c[0] - c[1]) / d };
        let b = ((hue + 6.0) * 4.0) as usize % 24;
        hues[b] += d;
        all += d;
        for k in 0..3 {
            sums[b][k] += c[k] * d;
        }
    }
    // (a colour spreads over five of the bins; what lies between orange and lime makes an ugly plate)
    let near = |b: usize| (22..27).map(move |k| (b + k) % 24);
    let b = (0..24).filter(|b| !(1..7).contains(b)).max_by(|a, b| near(*a).map(|i| hues[i]).sum::<f32>().total_cmp(&near(*b).map(|i| hues[i]).sum()))?;
    let w: f32 = near(b).map(|i| hues[i]).sum();
    if all < n * 0.02 || w < all * 0.44 {
        return None;
    }
    let mut c = [0.0; 3];
    for i in near(b) {
        for k in 0..3 {
            c[k] += sums[i][k] / w;
        }
    }
    // (dark enough for white to stand out)
    let k = (0.42 / lum(c)).min(1.0);
    let c = [c[0] * k, c[1] * k, c[2] * k];
    Some(([c[0] * 0.72, c[1] * 0.72, c[2] * 0.78], mix3(c, [1.0; 3], 0.12)))
}

/// A letter (its coverage, `w` x `h`) standing on a plate, for apps without an icon of their
/// own. `name` picks the colour, the same one ui::generic_icon() has for it.
pub fn letter(name: &str, w: usize, h: usize, cover: &[u8]) -> Vec<u8> {
    const TILES: [(u32, u32); 10] = [
        (0x6ac4ff, 0x0a7aff),
        (0x8d8bff, 0x5856d6),
        (0xd58cff, 0xa64fd8),
        (0xff7aa0, 0xff2d55),
        (0xff8a7a, 0xf2382d),
        (0xffbe55, 0xff9500),
        (0x6be38a, 0x26b14c),
        (0x5fd8d2, 0x1fa6bb),
        (0xb3b3bb, 0x62626d),
        (0xcfae88, 0x9b7a55),
    ];
    let hash = name.trim().to_lowercase().encode_utf16().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32));
    let (top, bottom) = TILES[hash as usize % TILES.len()];
    let mut p = Pic::new(w, h);
    for (q, a) in p.px.iter_mut().zip(cover) {
        *q = [*a as f32 / 255.0; 4];
    }
    let top = Scene { plate: Plate::Fade(hex(bottom), hex(top)), print: None, top: p.place(N, w as f32 / 2.0, h as f32 / 2.0, 1.0), high: 13.0, round: 6.0, bold: 0.8, pillow: 6.0 };
    render(&top)
}

/// Any icon (straight-alpha BGRA) as a finished one: N x N, premultiplied BGRA.
pub fn normalize(w: usize, h: usize, px: &[u8]) -> Option<Vec<u8>> {
    make(w, h, px).map(|x| x.0)
}

/// A tile or a disc taken apart: its plate fills the whole icon, what is on it stands on it.
/// None if that cannot be done cleanly. `note` gets what was found, for the contact sheets.
fn apart(p: &Pic, b: &Bounds, shape: Outline, full: &[bool], note: &mut String) -> Option<Vec<u8>> {
    let (bw, bh) = (b.w() as f32, b.h() as f32);
    let (cx, cy) = (b.x0 as f32 + bw / 2.0, b.y0 as f32 + bh / 2.0);
    let side = bw.max(bh);
    let square = side < bw.min(bh) * 1.12;
    if shape == Outline::Free || side > bw.min(bh) * 1.5 {
        return None;
    }
    // (a window or a card is a plate only if its ground runs all around)
    let s = split(p, full, b).filter(|s| square || (s.touches < 0.01 && s.inset < side * 0.03))?;
    // the plate takes the ground over, what stands on it keeps its place
    let k = (HALF + 0.5) / (if square { bw.min(bh) } else { side } / 2.0 - s.inset);
    let f = bounds(p.w, p.h, |i| s.top.px[i][3] > 0.5)?;
    let m = f.w().max(f.h()) as f32 * k / (2.0 * HALF);
    // (a tiny symbol on a big plate, as Windows' own tiles have it, grows to a Mac's size, one
    // that nearly fills it keeps clear of the rounded edge)
    let grow = match m {
        _ if s.touches > 0.0 || s.seen.printed > 0.05 => 1.0,
        m if m < 0.5 => (0.56 / m).min(1.6),
        m if m > 0.8 => (0.8 + (m - 0.8) * 0.3) / m,
        _ => 1.0,
    };
    *note += &format!(" split inset {:.0} top {:.2} touches {:.2} rms {:.3} share {:.2} printed {:.3}", s.inset, m, s.touches, s.seen.rms, s.seen.share, s.seen.printed);
    // a symbol that runs into the rim of a disc runs on to the rim of the plate
    let lay = |p: Pic| if shape == Outline::Disc && s.touches > 0.0 { p.place(N, cx, cy, k).stretch() } else { p.place(N, cx, cy, k * grow) };
    Some(render(&Scene { plate: Plate::Ground(s.ground, k * bw / 2.0), print: s.print.map(lay), top: lay(s.top), high: 13.0, round: 6.0, bold: 0.8, pillow: 6.0 }))
}

fn make(w: usize, h: usize, px: &[u8]) -> Option<(Vec<u8>, Notes)> {
    if w == 0 || h == 0 || px.len() < w * h * 4 {
        return None;
    }
    let p = Pic::from_bgra(w, h, px);
    let b = bounds(w, h, |i| p.px[i][3] >= 0.5).or_else(|| bounds(w, h, |i| p.px[i][3] > 0.03))?;
    let (bw, bh) = (b.w() as f32, b.h() as f32);
    let side = bw.max(bh);
    let small = side <= 64.0;
    let (cx, cy) = (b.x0 as f32 + bw / 2.0, b.y0 as f32 + bh / 2.0);
    let (shape, full) = outline(&p, &b);
    let square = side < bw.min(bh) * 1.12;
    let mut note = format!("{bw}x{bh} {shape:?}");
    if !small {
        if let Some(o) = apart(&p, &b, shape, &full, &mut note) {
            return Some((o, Notes(note)));
        }
        if square && matches!(shape, Outline::Tile(_)) {
            let k = (2.0 * HALF + 2.0) / bw.min(bh);
            note += " art";
            return Some((render(&Scene { plate: Plate::Art(p.place(N, cx, cy, k)), print: None, top: Pic::new(N, N), high: 0.0, round: 1.0, bold: 0.0, pillow: 0.0 }), Notes(note)));
        }
    } else if square && side >= 24.0 && shape != Outline::Free {
        // a small one is enlarged first
        let k = (N - 16) as f32 / side;
        let mut e = p.place(N, cx, cy, k);
        crisp(&mut e, k);
        if let Some(b) = bounds(N, N, |i| e.px[i][3] >= 0.5) {
            let (shape, full) = outline(&e, &b);
            if let Some(o) = apart(&e, &b, shape, &full, &mut note) {
                return Some((o, Notes(note)));
            }
        }
    }
    let (mut l, mut n) = (0.0, 0.0);
    for i in 0..w * h {
        if p.px[i][3] > 0.8 {
            l += lum(p.col(i));
            n += 1.0;
        }
    }
    let light = n > 0.0 && l / n > 0.82;
    let accent = if light { accent(&p) } else { None };
    let mut k = N as f32 * 0.66 / side;
    if small {
        k = k.min(4.4);
    }
    let mut top = p.place(N, cx, cy, k);
    if small && k > 1.3 {
        crisp(&mut top, k);
    }
    note += if accent.is_some() { " on its accent" } else if light { " on dark" } else { " on light" };
    let scene = Scene {
        plate: match accent {
            Some((a, b)) => Plate::Fade(a, b),
            _ if light => Plate::Fade(hex(0x232328), hex(0x56565f)),
            _ => Plate::Fade(hex(0xe2e4eb), hex(0xffffff)),
        },
        print: None,
        top,
        high: 12.0,
        round: 5.0,
        bold: 0.8,
        pillow: 6.0,
    };
    Some((render(&scene), Notes(note)))
}

// ------------------------------------------------------------------ previews
/// The flat look the icons had before, for the contact sheets.
fn before(w: usize, h: usize, px: &[u8]) -> Option<Vec<u8>> {
    let p = Pic::from_bgra(w, h, px);
    let b = bounds(w, h, |i| p.px[i][3] > 0.03)?;
    let (bw, bh) = (b.w() as f32, b.h() as f32);
    let (mut l, mut n) = (0.0, 0.0);
    for q in 0..w * h {
        if p.px[q][3] > 0.78 {
            l += lum(p.col(q));
            n += 1.0;
        }
    }
    let side = bw.max(bh);
    let tile = side > 64.0 && n / (bw * bh) > 0.86 && bw / bh > 0.88 && bw / bh < 1.14;
    let k = if tile { (2.0 * HALF + 2.0) / side } else if side <= 64.0 { (N as f32 * 0.62 / side).min(2.5) } else { N as f32 * 0.62 / side };
    let (cx, cy) = (b.x0 as f32 + bw / 2.0, b.y0 as f32 + bh / 2.0);
    let pic = p.place(N, cx, cy, k);
    let (top, bottom) = if n > 0.0 && l / n > 0.82 { ([72.0, 72.0, 78.0], [36.0, 36.0, 40.0]) } else { ([255.0, 255.0, 255.0], [228.0, 228.0, 234.0]) };
    let mut out = vec![0u8; N * N * 4];
    for y in 0..N {
        for x in 0..N {
            let i = y * N + x;
            let (d, _, _) = squircle(x as f32 + 0.5 - MID, y as f32 + 0.5 - MID);
            let cov = (0.5 - d).clamp(0.0, 1.0);
            let q = pic.px[i];
            let t = ((y as f32 + 0.5 - (MID - HALF)) / (2.0 * HALF)).clamp(0.0, 1.0);
            let mut o = [0f32; 4];
            for c in 0..4 {
                o[c] = if tile { q[c] * cov } else { q[c] + (1.0 - q[3]) * cov * if c < 3 { mix(top[c], bottom[c], t) / 255.0 } else { 1.0 } };
            }
            let rim = (1.0 - (d.abs() - 0.25).max(0.0) / 0.75).clamp(0.0, 1.0) * (46.0 / 255.0);
            for c in 0..3 {
                out[i * 4 + 2 - c] = (o[c].clamp(0.0, 1.0) * (1.0 - rim) * 255.0 + 0.5) as u8;
            }
            out[i * 4 + 3] = ((o[3] * (1.0 - rim) + rim).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
    Some(out)
}

struct Shown {
    name: String,
    notes: String,
    old: Option<crate::gfx::Image>,
    new: Option<crate::gfx::Image>,
}

/// `--icons-preview <dir> [part of a name,...] [px]`: the installed apps' icons before and
/// after; with a size as if there were only a picture that small, like the ones windows have.
fn preview(out: &std::path::Path, only: Option<&str>, small: Option<usize>) {
    use crate::gfx::{Align, C, R};
    let _ = std::fs::create_dir_all(out);
    let Ok(gpu) = crate::gfx::Gpu::new() else { return };
    let mut list: Vec<(String, usize, usize, Vec<u8>, super::icons::Raw)> = vec![];
    for (n, a) in super::apps::read_index().iter().enumerate() {
        if only.is_some_and(|o| !o.split(',').any(|x| a.name.to_lowercase().contains(&x.to_lowercase()))) {
            continue;
        }
        let (old, new) = unsafe { (super::icons::jumbo(&a.icon_src), super::icons::Raw::of(&a.icon_src)) };
        if let (Some((mut w, mut h, mut px)), Some(mut raw)) = (old, new) {
            if let Some(n) = small {
                let p = Pic::from_bgra(w as usize, h as usize, &px).place(n, w as f32 / 2.0, h as f32 / 2.0, n as f32 / w.max(h) as f32);
                px = (0..n * n).flat_map(|i| { let c = p.col(i); [c[2], c[1], c[0], p.px[i][3]].map(|v| (v * 255.0 + 0.5) as u8) }).collect();
                (w, h) = (n as u32, n as u32);
                raw = super::icons::Raw::Picture(w, h, px.clone());
            }
            list.push((format!("{n} {}", a.name), w as usize, h as usize, px, raw));
        }
    }
    let _ = studio();
    let half = list.len().div_ceil(2).max(1);
    let t0 = std::time::Instant::now();
    let done: Vec<(Option<Vec<u8>>, Option<(Vec<u8>, Notes)>, f32)> = std::thread::scope(|s| {
        let hs: Vec<_> = list
            .chunks(half)
            .map(|part| {
                s.spawn(move || {
                    part.iter()
                        .map(|(_, w, h, px, raw)| {
                            let old = before(*w, *h, px);
                            let t = std::time::Instant::now();
                            let new = match raw {
                                super::icons::Raw::Picture(w, h, px) => make(*w as usize, *h as usize, px),
                                r => r.finish().map(|p| (p, Notes("letter".into()))),
                            };
                            (old, new, t.elapsed().as_secs_f32() * 1000.0)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    let ms: Vec<f32> = done.iter().map(|d| d.2).collect();
    crate::log!("[icons] {} icons, {:.0} ms each on average, longest {:.0} ms, {:.1} s in all", ms.len(), ms.iter().sum::<f32>() / ms.len().max(1) as f32, ms.iter().cloned().fold(0.0, f32::max), t0.elapsed().as_secs_f32());
    let mut text = String::new();
    let shown: Vec<Shown> = list
        .iter()
        .zip(&done)
        .map(|((name, ..), (old, new, ms))| {
            let notes = new.as_ref().map(|n| n.1 .0.clone()).unwrap_or_default();
            text += &format!("{name}: {notes} ({ms:.0} ms)\n");
            let img = |p: &Vec<u8>| gpu.image_from_pixels(N as u32, N as u32, p);
            if only.is_some() {
                if let Some(n) = new {
                    let file: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
                    let _ = crate::gfx::save_png(&gpu.wic, &out.join(format!("one-{file}.png")), N as u32, N as u32, &n.0, true);
                }
            }
            Shown { name: name.clone(), notes, old: old.as_ref().and_then(img), new: new.as_ref().and_then(|n| img(&n.0)) }
        })
        .collect();
    let _ = std::fs::write(out.join("notes.txt"), text);
    let save = |name: &str, w: u32, h: u32, f: &mut dyn FnMut(&mut crate::gfx::Paint)| {
        let Ok(off) = gpu.offscreen(w, h) else { return };
        gpu.paint(&off.rt, w, h, (0.0, 0.0), 1.0, false, f);
        let _ = crate::gfx::save_png(&gpu.wic, &out.join(name), w, h, &off.read(&gpu), true);
    };
    // before | after at 128 on light, at 91 and 52 on dark
    let (cw, ch) = (312.0, 262.0);
    for (k, part) in shown.chunks(20).enumerate() {
        let (cols, rows) = (part.len().min(5), part.len().div_ceil(5));
        save(&format!("sheet{k:02}.png"), (cols as f32 * cw) as u32, (rows as f32 * ch) as u32, &mut |p| {
            for (i, s) in part.iter().enumerate() {
                let (x, y) = ((i % 5) as f32 * cw, (i / 5) as f32 * ch);
                p.fill(R::new(x, y, cw - 2.0, 152.0), C::hex("#dfe3ea"));
                p.fill(R::new(x, y + 152.0, cw - 2.0, ch - 154.0), C::hex("#1d1e24"));
                p.text(&s.name, x + 8.0, y + 2.0, 11.0, 600, C::black(0.85), 296.0);
                p.text(&s.notes, x + 8.0, y + 246.0, 9.0, 400, C::white(0.6), 296.0);
                for (img, dx) in [(&s.old, 0.0), (&s.new, 1.0)] {
                    let Some(img) = img else { continue };
                    p.image(img, R::new(x + 16.0 + dx * 148.0, y + 20.0, 128.0, 128.0), 1.0);
                    p.image(img, R::new(x + 6.0 + dx * 148.0, y + 153.0, 91.0, 91.0), 1.0);
                    p.image(img, R::new(x + 99.0 + dx * 148.0, y + 172.0, 52.0, 52.0), 1.0);
                }
            }
        });
    }
    // a few of them at their full size
    if only.is_some() {
        let rows = shown.len().div_ceil(5);
        save("big.png", 1400, rows as u32 * 280, &mut |p| {
            for (i, s) in shown.iter().enumerate() {
                let (x, y) = ((i % 5) as f32 * 280.0, (i / 5) as f32 * 280.0);
                p.fill(R::new(x, y, 280.0, 280.0), C::hex(if (i + i / 5) % 2 == 0 { "#dfe3ea" } else { "#23262f" }));
                if let Some(img) = &s.new {
                    p.image(img, R::new(x + 12.0, y + 12.0, 256.0, 256.0), 1.0);
                }
            }
        });
    }
    // all of them the way Launchpad and the Dock show them
    for (name, size, old) in [("all-before.png", 96.0f32, true), ("all-after.png", 96.0, false), ("dock-before.png", 52.0, true), ("dock-after.png", 52.0, false)] {
        let step = size * 1.16;
        let cols = (1560.0 / step) as usize;
        let rows = shown.len().div_ceil(cols);
        save(name, 1560, (rows as f32 * step + 12.0) as u32, &mut |p| {
            let h = p.h;
            p.fill(R::new(0.0, 0.0, 780.0, h), C::hex("#cdd6e4"));
            p.fill(R::new(780.0, 0.0, 780.0, h), C::hex("#23262f"));
            for (i, s) in shown.iter().enumerate() {
                if let Some(img) = if old { &s.old } else { &s.new } {
                    p.image(img, R::new(8.0 + (i % cols) as f32 * step, 8.0 + (i / cols) as f32 * step, size, size), 1.0);
                }
            }
            let _ = Align::Left;
        });
    }
}

pub fn cli(args: &[String]) -> bool {
    if let Some(i) = args.iter().position(|a| a == "--icons-preview") {
        let out = std::path::PathBuf::from(args.get(i + 1).cloned().unwrap_or_else(|| ".".into()));
        preview(&out, args.get(i + 2).map(|s| s.as_str()), args.get(i + 3).and_then(|s| s.parse().ok()));
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture painted by a function of the place (0..1): straight-alpha BGRA, 4x4 samples.
    fn picture(w: usize, h: usize, f: impl Fn(f32, f32) -> Option<V3>) -> Vec<u8> {
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let (mut c, mut n) = ([0f32; 3], 0.0);
                for s in 0..16 {
                    let q = ((x as f32 + (s % 4) as f32 / 4.0 + 0.125) / w as f32, (y as f32 + (s / 4) as f32 / 4.0 + 0.125) / h as f32);
                    if let Some(v) = f(q.0, q.1) {
                        n += 1.0;
                        for k in 0..3 {
                            c[k] += v[k];
                        }
                    }
                }
                let i = (y * w + x) * 4;
                for k in 0..3 {
                    px[i + 2 - k] = (c[k] / f32::max(n, 1.0) * 255.0 + 0.5) as u8;
                }
                px[i + 3] = (n / 16.0 * 255.0 + 0.5) as u8;
            }
        }
        px
    }
    fn off(x: f32, y: f32) -> f32 {
        ((x - 0.5).powi(2) + (y - 0.5).powi(2)).sqrt()
    }
    fn rounded(x: f32, y: f32, r: f32) -> bool {
        let (dx, dy) = (((x - 0.5).abs() - (0.5 - r)).max(0.0), ((y - 0.5).abs() - (0.5 - r)).max(0.0));
        dx * dx + dy * dy <= r * r
    }
    /// The finished picture's colour at a spot (0..1), with its alpha.
    fn at(p: &[u8], x: f32, y: f32) -> (V3, u8) {
        let i = ((y * N as f32) as usize * N + (x * N as f32) as usize) * 4;
        ([p[i + 2] as f32 / 255.0, p[i + 1] as f32 / 255.0, p[i] as f32 / 255.0], p[i + 3])
    }
    fn like(a: V3, b: V3, by: f32) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() <= by)
    }
    const BLUE: V3 = [0.10, 0.35, 0.85];
    const RED: V3 = [0.86, 0.15, 0.12];
    const WHITE: V3 = [1.0; 3];
    /// On the plate, but outside of any disc in the middle of it.
    const CORNER: (f32, f32) = (0.125, 0.125);

    #[test]
    fn distances_are_true() {
        let m: Vec<f32> = (0..100 * 100).map(|i| { let d = ((i % 100) as f32 + 0.5 - 50.0).hypot((i / 100) as f32 + 0.5 - 50.0); (30.0 - d + 0.5).clamp(0.0, 1.0) }).collect();
        let d = distance(&m, 100, 100);
        for (x, y) in [(50usize, 50usize), (50, 25), (10, 50), (70, 70), (90, 90), (50, 79)] {
            let real = (x as f32 + 0.5 - 50.0).hypot(y as f32 + 0.5 - 50.0) - 30.0;
            assert!((d[y * 100 + x] - real).abs() < 0.8, "at {x},{y}: {} instead of {real}", d[y * 100 + x]);
        }
    }

    #[test]
    fn a_blur_keeps_the_sum_and_flat_parts() {
        let mut v = vec![0f32; 64 * 48];
        v[24 * 64 + 32] = 100.0;
        blur(&mut v, 64, 48, 3.0);
        assert!((v.iter().sum::<f32>() - 100.0).abs() < 0.1);
        assert!((v[24 * 64 + 29] - v[24 * 64 + 35]).abs() < 1e-3 && (v[21 * 64 + 32] - v[27 * 64 + 32]).abs() < 1e-3);
        let mut v = vec![0.7f32; 64 * 48];
        blur(&mut v, 64, 48, 5.3);
        assert!(v.iter().all(|x| (x - 0.7).abs() < 1e-3));
    }

    #[test]
    fn outlines_are_told_apart() {
        let of = |f: &dyn Fn(f32, f32) -> bool| {
            let p = Pic::from_bgra(128, 128, &picture(128, 128, |x, y| f(x, y).then_some(RED)));
            let b = bounds(128, 128, |i| p.px[i][3] >= 0.5).unwrap();
            outline(&p, &b).0
        };
        assert!(matches!(of(&|_, _| true), Outline::Tile(r) if r < 0.02));
        assert!(matches!(of(&|x, y| rounded(x, y, 0.22)), Outline::Tile(r) if (r - 0.22).abs() < 0.02));
        assert_eq!(of(&|x, y| off(x, y) < 0.5), Outline::Disc);
        // a ring is a disc too, a triangle and a star are not
        assert_eq!(of(&|x, y| off(x, y) < 0.5 && off(x, y) > 0.3), Outline::Disc);
        assert_eq!(of(&|x, y| (x - 0.5).abs() < y / 2.0), Outline::Free);
        assert_eq!(of(&|x, y| (x - 0.5).abs() + (y - 0.5).abs() < 0.5), Outline::Free);
    }

    #[test]
    fn a_tile_gives_its_colour_to_the_plate() {
        let p = picture(256, 256, |x, y| rounded(x, y, 0.2).then(|| if off(x, y) < 0.25 { WHITE } else { BLUE }));
        let o = normalize(256, 256, &p).unwrap();
        assert_eq!(at(&o, 0.01, 0.01).1, 0);
        assert_eq!(at(&o, 0.5, 0.5).1, 255);
        assert!(like(at(&o, 0.2, 0.5).0, BLUE, 0.05), "{:?}", at(&o, 0.2, 0.5));
        assert!(at(&o, 0.5, 0.5).0.iter().all(|c| *c > 0.94));
        // the symbol throws its shadow down
        assert!(lum(at(&o, 0.5, 0.80).0) < lum(at(&o, 0.5, 0.17).0) - 0.02);
    }

    #[test]
    fn a_disc_fills_the_plate_and_a_ball_stays_a_ball() {
        let disc = picture(256, 256, |x, y| (off(x, y) < 0.5).then(|| if (x - 0.5).abs() < 0.2 && (y - 0.5).abs() < 0.12 { WHITE } else { BLUE }));
        let o = normalize(256, 256, &disc).unwrap();
        assert!(like(at(&o, CORNER.0, CORNER.1).0, BLUE, 0.12), "{:?}", at(&o, CORNER.0, CORNER.1));
        // three colours around a blue eye: that is no ground
        let ball = picture(256, 256, |x, y| {
            let a = (y - 0.5).atan2(x - 0.5);
            (off(x, y) < 0.5).then(|| if off(x, y) < 0.2 { BLUE } else if a < -1.0 { RED } else if a < 1.1 { [0.98, 0.76, 0.05] } else { [0.12, 0.6, 0.25] })
        });
        let o = normalize(256, 256, &ball).unwrap();
        assert!(at(&o, CORNER.0, CORNER.1).0.iter().all(|c| *c > 0.85), "{:?}", at(&o, CORNER.0, CORNER.1));
        assert!(like(at(&o, 0.5, 0.5).0, BLUE, 0.05));
    }

    #[test]
    fn pictures_stay_whole() {
        // (as busy as a game's cover)
        let p = picture(256, 256, |x, y| Some([0.5 + 0.5 * (x * 31.0 + y * 7.0).sin(), 0.5 + 0.5 * (y * 23.0 - x * 11.0).cos(), 0.5 + 0.4 * (x * y * 60.0).sin()]));
        let (o, n) = make(256, 256, &p).unwrap();
        assert!(n.0.ends_with("art"), "{}", n.0);
        for (x, y) in [(0.5, 0.5), (0.3, 0.62), (0.71, 0.4)] {
            // (the plate is a little larger than the canvas has room for)
            let k = |v: f32| 0.5 + (v - 0.5) / SHAPE * (HALF / (HALF + 1.0));
            let i = ((k(y) * 256.0) as usize * 256 + (k(x) * 256.0) as usize) * 4;
            let was = [p[i + 2] as f32 / 255.0, p[i + 1] as f32 / 255.0, p[i] as f32 / 255.0];
            assert!(like(at(&o, x, y).0, was, 0.13), "{:?} was {was:?}", at(&o, x, y));
        }
    }

    #[test]
    fn plates_follow_the_symbol() {
        let star = |c: V3| picture(256, 256, move |x, y| ((x - 0.5).abs() + (y - 0.5).abs() < 0.5).then_some(c));
        let plate = |p: &[u8]| at(&normalize(256, 256, p).unwrap(), 0.13, 0.13).0;
        assert!(lum(plate(&star(RED))) > 0.85);
        assert!(lum(plate(&star([0.05; 3]))) > 0.85);
        assert!(lum(plate(&star(WHITE))) < 0.4);
        // white with one clear colour in it: the plate takes that one
        let accent = |c: V3| picture(256, 256, move |x, y| ((x - 0.5).abs() + (y - 0.5).abs() < 0.5).then(|| if off(x, y) < 0.13 { c } else { WHITE }));
        let c = plate(&accent([0.05, 0.55, 0.95]));
        assert!(c[2] > c[0] + 0.3, "{c:?}");
        // but not a yellow one: white would drown on it
        assert!(lum(plate(&accent([0.98, 0.8, 0.1]))) < 0.4);
    }

    #[test]
    fn flat_faces_keep_their_colour() {
        for c in [RED, BLUE, [0.0, 0.0, 0.0], [0.91, 0.5, 0.05], [0.1, 0.55, 0.3]] {
            let p = picture(256, 256, |x, y| ((x - 0.5).abs() < 0.5 && (y - 0.5).abs() < 0.32).then_some(c));
            let o = normalize(256, 256, &p).unwrap();
            assert!(like(at(&o, 0.5, 0.5).0, c, 0.03), "{:?} instead of {c:?}", at(&o, 0.5, 0.5));
        }
    }

    #[test]
    fn a_tiny_sign_on_a_big_tile_grows() {
        let p = picture(256, 256, |x, y| Some(if (x - 0.5).abs() < 0.12 && (y - 0.5).abs() < 0.12 { WHITE } else { BLUE }));
        assert!(meagre(256, 256, &p));
        let o = normalize(256, 256, &p).unwrap();
        let wide = (0..N).filter(|x| at(&o, (*x as f32 + 0.5) / N as f32, 0.5).0[0] > 0.6).count();
        assert!((80..130).contains(&wide), "{wide}");
        let p = picture(256, 256, |x, y| Some(if off(x, y) < 0.35 { WHITE } else { BLUE }));
        assert!(!meagre(256, 256, &p));
        assert!(meagre(48, 48, &picture(48, 48, |_, _| Some(RED))));
    }

    #[test]
    fn small_old_icons_come_out_sharp() {
        let p = picture(32, 32, |x, y| (off(x, y) < 0.5).then(|| if x < 0.5 { [0.05; 3] } else { [0.95, 0.6, 0.1] }));
        let o = normalize(32, 32, &p).unwrap();
        // from the one colour to the other within a few pixels, though a pixel became three
        let soft = (0..N).filter(|x| { let c = at(&o, (*x as f32 + 0.5) / N as f32, 0.5).0; (0.5 - *x as f32 / N as f32).abs() < 0.1 && c[0] > 0.2 && c[0] < 0.8 }).count();
        assert!((1..=4).contains(&soft), "{soft}");
        assert!(o.chunks_exact(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
    }

    #[test]
    fn nothing_breaks_it() {
        assert!(normalize(0, 0, &[]).is_none());
        assert!(normalize(16, 16, &[0; 10]).is_none());
        assert!(normalize(16, 16, &[0; 16 * 16 * 4]).is_none());
        assert!(meagre(16, 16, &[0; 16 * 16 * 4]));
        for (w, h) in [(1usize, 1usize), (3, 2), (1, 200), (300, 7), (65, 65), (128, 40)] {
            let p = picture(w, h, |x, _| Some([x, 0.5, 0.2]));
            assert_eq!(normalize(w, h, &p).map(|o| o.len()), Some(N * N * 4), "{w}x{h}");
            let _ = meagre(w, h, &p);
        }
        // hardly there at all
        let ghost: Vec<u8> = [200u8, 100, 50, 20].repeat(64 * 64);
        assert!(normalize(64, 64, &ghost).is_some());
    }

    #[test]
    fn a_letter_stands_on_its_colour() {
        let o = letter("Electron", 40, 100, &vec![255u8; 4000]);
        assert!(at(&o, 0.5, 0.5).0.iter().all(|c| *c > 0.9));
        assert!(lum(at(&o, 0.2, 0.5).0) < 0.8 && at(&o, 0.2, 0.5).1 == 255);
        assert_ne!(letter("a", 2, 2, &[0; 4]), letter("b", 2, 2, &[0; 4]));
    }
}
