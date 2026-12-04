// Dance moves for the Neon Dancers: each is a pose as a function of the beat, in the
// dancer's own space (floor at y = 0, facing +z, the left hand on +x). Arms and legs are
// placed by where the hands and feet go (human.rs reaches for them), so planted feet stay
// planted while the hips bounce, sway and turn over them.
use super::human::{sx, v3, Tgt, V3, ANKLE};
use std::f32::consts::{PI, TAU};

pub const GROOVE: usize = 0;
pub const STEP: usize = 1;
pub const RUNMAN: usize = 2;
pub const ARMSUP: usize = 3;
pub const SQUAT: usize = 4;
pub const KICK: usize = 5;
pub const SPIN: usize = 6;
pub const JUMP: usize = 7;
pub const WAVE: usize = 8;
pub const POP: usize = 9;
pub const ROLL: usize = 10;
pub const CLAP: usize = 11;
pub const CART: usize = 12;
pub const HAND: usize = 13;
pub const LEAP: usize = 14;
pub const WALK: usize = 15;
pub const FLY: usize = 16;
pub const IDLE: usize = 17;
pub const MOVES: usize = 18;

/// How lively each move is, 0 calm to 1 wild.
pub const LIVELY: [f32; MOVES] = [0.3, 0.35, 0.8, 0.6, 0.55, 0.75, 0.7, 0.95, 0.4, 0.5, 0.35, 0.45, 1.0, 0.9, 1.0, 0.3, 0.5, 0.05];
/// Moves that stay on a small pedestal.
pub const IN_PLACE: [usize; 13] = [GROOVE, STEP, RUNMAN, ARMSUP, SQUAT, KICK, SPIN, JUMP, WAVE, POP, ROLL, CLAP, IDLE];
/// Moves that need open floor.
pub const ACRO: [usize; 3] = [CART, HAND, LEAP];
/// Metres a walking step covers (the world scrolls past at this many per beat).
pub const STRIDE: f32 = 0.62;

/// Each dancer's own way of moving.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub arms: f32,
    pub bounce: f32,
    pub lean: f32,
    pub var: u32,
}

fn pulse(b: f32) -> f32 {
    let c = 0.5 + 0.5 * (TAU * b).cos();
    c * c
}
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
fn seg(u: f32, a: f32, b: f32) -> f32 {
    ((u - a) / (b - a)).clamp(0.0, 1.0)
}
fn arc(t: f32) -> f32 {
    (PI * t.clamp(0.0, 1.0)).sin()
}
/// A point on side s, x measured outward.
fn hs(s: usize, x: f32, y: f32, z: f32) -> V3 {
    v3(x * sx(s), y, z)
}
fn hash(a: u32, b: u32) -> u32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h
}

/// The pose of move `m` at beat `b`, `a` how big (0.3 calm .. 1.4 wild).
pub fn pose(m: usize, b: f32, a: f32, st: &Style, seed: u32) -> Tgt {
    let mut t = match m {
        GROOVE => groove(b, a, st),
        STEP => step(b, a, st),
        RUNMAN => runman(b, a, st),
        ARMSUP => armsup(b, a, st),
        SQUAT => squat(b, a, st),
        KICK => kick(b, a, st),
        SPIN => spin(b, a, st),
        JUMP => jump(b, a, st),
        WAVE => wave(b, a, st),
        POP => pop(b, a, st, seed),
        ROLL => roll(b, a, st),
        CLAP => clap(b, a, st),
        CART => cart(b, a, st),
        HAND => handstand(b, a, st),
        LEAP => leap(b, a, st),
        WALK => walk(b, a, st),
        FLY => fly(b, a, st),
        _ => idle(b, a, st),
    };
    t.hip.x += st.lean * 0.05;
    t
}

/// Legs planted a little apart, knees easy, bouncing down on every beat.
fn legs(t: &mut Tgt, w: f32, out: f32) {
    for s in 0..2 {
        t.foot[s] = hs(s, w, ANKLE, 0.0);
        t.knee[s] = hs(s, 0.25 + out, 0.0, 1.0);
        t.fang[s] = v3(0.0, (0.15 + out * 0.6) * sx(s), 0.0);
    }
}

fn groove(b: f32, a: f32, st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let p = pulse(b);
    let sw = (PI * b).sin();
    let dip = (0.03 + 0.04 * st.bounce) * a;
    legs(&mut t, 0.13, 0.0);
    t.root = v3(0.04 * a * sw, 0.93 - dip * p, 0.0);
    t.hip = v3(0.05, 0.12 * sw * a, 0.07 * sw * a);
    t.spine = v3(0.04 + 0.03 * p, -0.05 * sw * a, -0.04 * sw * a);
    t.chest = v3(0.03 + 0.06 * p * a, -0.1 * sw * a, -0.03 * sw * a);
    t.head = v3(-0.05 + 0.14 * pulse(b - 0.12) * a, 0.1 * sw, -0.05 * sw);
    for s in 0..2 {
        let sw2 = (PI * b + if s == 0 { 0.0 } else { PI }).sin();
        t.hand[s] = hs(s, 0.1, -0.33 + 0.05 * p, 0.17 + 0.11 * sw2 * a * st.arms);
        t.elbow[s] = hs(s, 0.5, -0.4, -1.0);
        t.wrist[s] = v3(0.3, 0.0, 0.0);
    }
    t
}

fn idle(b: f32, a: f32, _st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let sw = (PI * b * 0.25).sin();
    legs(&mut t, 0.12, 0.0);
    t.root = v3(0.04 * sw, 0.94 - 0.012 * pulse(b) * a, 0.0);
    t.hip = v3(0.02, 0.05 * sw, 0.06 * sw);
    t.spine.z = -0.04 * sw;
    t.chest.z = -0.02 * sw;
    t.head = v3(0.06 * pulse(b - 0.1) * a, 0.15 * (PI * b * 0.125).sin(), 0.0);
    for s in 0..2 {
        t.hand[s] = hs(s, 0.07, -0.5, 0.06);
        t.wrist[s] = v3(0.25, 0.0, 0.0);
    }
    t
}

/// Step out to one side, close the other foot to it, and back.
fn step(b: f32, a: f32, st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let u = b.rem_euclid(4.0);
    let out = 0.34 * a.min(1.2);
    // the right foot steps out on 1, the left closes on 2, steps back on 3, the right closes on 4
    let r_out = smooth(seg(u, 0.0, 0.45)) - smooth(seg(u, 3.0, 3.45));
    let l_in = smooth(seg(u, 1.0, 1.45)) - smooth(seg(u, 2.0, 2.45));
    let rx = -0.12 - out * r_out;
    let lx = 0.12 - out * l_in;
    let r_lift = arc(seg(u, 0.0, 0.45)) + arc(seg(u, 3.0, 3.45));
    let l_lift = arc(seg(u, 1.0, 1.45)) + arc(seg(u, 2.0, 2.45));
    t.foot[1] = v3(rx, ANKLE + 0.08 * r_lift, 0.0);
    t.foot[0] = v3(lx, ANKLE + 0.08 * l_lift, 0.0);
    for s in 0..2 {
        t.knee[s] = hs(s, 0.25, 0.0, 1.0);
        t.fang[s] = v3(0.0, 0.15 * sx(s), 0.0);
    }
    let cx = (rx + lx) * 0.5;
    let p = pulse(b);
    t.root = v3(cx, 0.92 - (0.03 + 0.03 * st.bounce) * a * p, 0.0);
    let lean = ((rx + lx) * 0.5 + 0.0) * 1.2;
    t.hip = v3(0.05, 0.0, -lean * 0.4);
    t.chest = v3(0.05 + 0.04 * p, 0.0, lean * 0.3);
    t.head = v3(0.1 * pulse(b - 0.1), 0.0, 0.0);
    // arms swing across toward the step, or clap on the close
    let toward = (r_out - l_in) * 2.0 - 1.0;
    for s in 0..2 {
        if st.var % 2 == 0 {
            let k = smooth(pulse((b - 1.0) * 0.5));
            t.hand[s] = hs(s, 0.12 - 0.28 * k, -0.25 + 0.06 * k, 0.25 + 0.05 * k);
            t.elbow[s] = hs(s, 1.0, -0.5, -0.3);
        } else {
            t.hand[s] = v3(0.1 * sx(s) + 0.22 * toward * -1.0, -0.3, 0.18);
            t.elbow[s] = hs(s, 0.6, -0.5, -1.0);
        }
        t.wrist[s] = v3(0.2, 0.0, 0.0);
    }
    t
}

fn runman(b: f32, a: f32, st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    t.hip.x = 0.12;
    t.spine.x = 0.05;
    t.chest.x = 0.04;
    t.root = v3(0.0, 0.9 - 0.035 * pulse(b) * a, 0.0);
    for s in 0..2 {
        let ph = (b + s as f32).rem_euclid(2.0);
        let (fz, fy, pitch);
        if ph < 1.0 {
            let k = smooth(seg(ph, 0.1, 0.95));
            fz = 0.15 - 0.36 * k;
            fy = ANKLE;
            pitch = 0.0;
        } else {
            let u = ph - 1.0;
            fz = -0.21 + 0.36 * smooth(u);
            fy = ANKLE + 0.3 * a.min(1.2) * arc(u).powf(0.8);
            pitch = 0.6 * arc(u);
        }
        t.foot[s] = hs(s, 0.11, fy, fz);
        t.fang[s] = v3(pitch, 0.1 * sx(s), 0.0);
        t.knee[s] = hs(s, 0.15, 0.0, 1.0);
        let sw = (PI * b + if s == 0 { PI } else { 0.0 }).sin();
        t.hand[s] = hs(s, 0.06, -0.27 + 0.06 * sw, 0.12 + 0.17 * sw * st.arms);
        t.elbow[s] = hs(s, 0.25, -0.5, -1.0);
        t.wrist[s] = v3(0.45, 0.0, 0.0);
    }
    t.head = v3(0.1 * pulse(b), 0.0, 0.0);
    t
}

fn armsup(b: f32, a: f32, st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let p = pulse(b);
    let sw = (PI * b * 0.5).sin();
    legs(&mut t, 0.15, 0.05);
    t.root = v3(0.05 * sw * a, 0.92 - (0.03 + 0.03 * st.bounce) * a * p, 0.0);
    t.hip = v3(0.0, 0.08 * sw, 0.09 * sw * a);
    t.spine = v3(-0.03, 0.0, -0.06 * sw * a);
    t.chest = v3(-0.08, 0.0, -0.05 * sw * a);
    t.head = v3(-0.18 + 0.1 * p, 0.0, -0.08 * sw);
    t.shrug = [0.32, 0.32];
    for s in 0..2 {
        match st.var % 3 {
            0 => {
                // hands meeting over the head
                t.hand[s] = hs(s, -0.12, 0.43 + 0.03 * p, 0.07);
                t.elbow[s] = hs(s, 1.0, 0.25, 0.1);
                t.wrist[s] = v3(0.5, 0.0, 0.0);
            }
            1 => {
                let w = (PI * b + if s == 0 { 0.0 } else { PI * 0.5 }).sin();
                t.hand[s] = hs(s, 0.14 + 0.1 * w, 0.46, 0.06 + 0.04 * w);
                t.elbow[s] = hs(s, 1.0, 0.0, 0.0);
                t.wrist[s] = v3(0.2 * w, 0.0, 0.0);
            }
            _ => {
                // one fist pumping on the beat, the other hand on the hip
                if s == (st.var as usize / 3) % 2 {
                    t.hand[s] = hs(s, 0.06, 0.22 + 0.28 * p, 0.1);
                    t.elbow[s] = hs(s, 1.0, -0.3, 0.0);
                    t.wrist[s] = v3(0.5, 0.0, 0.0);
                } else {
                    t.hand[s] = hs(s, 0.05, -0.33, -0.04);
                    t.elbow[s] = hs(s, 1.0, 0.0, -0.4);
                }
            }
        }
    }
    t
}

fn squat(b: f32, a: f32, _st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let p = pulse(b);
    for s in 0..2 {
        t.foot[s] = hs(s, 0.29, ANKLE, 0.0);
        t.knee[s] = hs(s, 0.75, 0.0, 0.7);
        t.fang[s] = v3(0.0, 0.55 * sx(s), 0.0);
    }
    t.root = v3(0.0, 0.79 - 0.05 * p * a, -0.03);
    t.hip = v3(0.28, 0.0, 0.0);
    t.spine = v3(-0.05, 0.0, 0.0);
    t.chest = v3(-0.08 + 0.05 * p, 0.0, 0.0);
    t.head = v3(-0.12 + 0.1 * pulse(b - 0.1), 0.0, 0.0);
    let u = b.rem_euclid(4.0);
    let k = smooth(seg(u, 1.85, 2.05)) - smooth(seg(u, 3.85, 4.0));
    for s in 0..2 {
        let up = hs(s, 0.31, 0.2, 0.05);
        let push = hs(s, 0.08, 0.04, 0.44);
        t.hand[s] = up.lerp(push, k);
        t.elbow[s] = hs(s, 0.4, -1.0, -0.2).lerp(hs(s, 0.7, -1.0, 0.0), k);
        t.wrist[s] = v3(-0.7, 0.0, 0.0);
    }
    t.shrug = [0.12, 0.12];
    t
}

fn kick(b: f32, a: f32, _st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let side = ((b / 2.0).floor() as i32).rem_euclid(2) as usize;
    let o = 1 - side;
    let u = b.rem_euclid(2.0);
    let k = arc(seg(u, 0.75, 1.55));
    let p = pulse(b);
    legs(&mut t, 0.11, 0.0);
    t.foot[side] = hs(side, 0.12, ANKLE + 0.6 * k * a.min(1.2), 0.03 + 0.5 * k);
    t.fang[side] = v3(0.9 * k, 0.1 * sx(side), 0.0);
    t.knee[side] = hs(side, 0.1, 0.4 * k, 1.0);
    t.root = v3(0.03 * sx(o) * k, 0.93 - 0.04 * p * (1.0 - k), -0.04 * k);
    t.hip = v3(-0.12 * k, 0.1 * sx(side) * k, 0.0);
    t.chest = v3(0.05 - 0.05 * k, -0.15 * sx(side) * k, 0.0);
    t.head = v3(0.08 * p, 0.0, 0.0);
    t.hand[o] = hs(o, 0.05, -0.2 + 0.1 * k, 0.15 + 0.2 * k);
    t.hand[side] = hs(side, 0.25 + 0.1 * k, -0.25, -0.05 - 0.12 * k);
    for s in 0..2 {
        t.elbow[s] = hs(s, 0.6, -0.5, -1.0);
        t.wrist[s] = v3(0.3, 0.0, 0.0);
    }
    t
}

fn spin(b: f32, a: f32, st: &Style) -> Tgt {
    let mut t = groove(b, a * 0.6, st);
    let u = b.rem_euclid(4.0);
    let dir = if st.var % 2 == 0 { 1.0 } else { -1.0 };
    let wind = arc(seg(u, 0.2, 1.0));
    let sp = seg(u, 1.0, 2.2);
    let k = smooth(seg(u, 0.85, 1.05)) - smooth(seg(u, 2.15, 2.4));
    t.hip.y += -0.35 * dir * wind;
    t.chest.y += -0.25 * dir * wind;
    t.root.y -= 0.06 * wind;
    if k > 0.0 {
        // up on the ball of the left foot, the right foot by the left knee, arms in
        let tk = t;
        let mut s2 = tk;
        s2.root = v3(0.07, 0.95, 0.0);
        s2.foot[0] = v3(0.1, ANKLE + 0.05, 0.0);
        s2.fang[0] = v3(0.55, 0.1, 0.0);
        s2.toe[0] = 0.5;
        s2.foot[1] = v3(0.04, 0.45, 0.08);
        s2.knee[1] = v3(-1.0, 0.0, 0.4);
        s2.fang[1] = v3(0.8, -0.3, 0.0);
        for s in 0..2 {
            s2.hand[s] = hs(s, -0.1, -0.16, 0.27);
            s2.elbow[s] = hs(s, 1.0, -0.2, 0.0);
        }
        s2.hip = v3(0.0, 0.0, 0.0);
        s2.chest = v3(0.0, 0.0, 0.0);
        s2.head = v3(0.0, 0.0, 0.0);
        t = tk.lerp(&s2, k);
        // a whole turn is no turn: back to zero at the end, so blends never unwind it
        t.flip = if sp > 0.0 && sp < 1.0 { v3(0.0, TAU * smooth(sp) * dir, 0.0) } else { V3::default() };
        t.pivot = v3(0.1, 0.0, 0.0);
    }
    t
}

fn jump(b: f32, a: f32, st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let u = b.rem_euclid(2.0);
    let a = a.clamp(0.4, 1.3);
    legs(&mut t, 0.13, 0.05);
    let crouch = arc(seg(u, 0.1, 0.75)) * 0.17 + arc(seg(u, 1.35, 1.95)) * 0.14;
    let air = seg(u, 0.7, 1.4);
    let h = 4.0 * air * (1.0 - air) * 0.36 * a;
    t.root = v3(0.0, 0.93 - crouch + h, 0.0);
    t.hip.x = 0.1 + crouch * 1.4;
    t.chest.x = -0.05 * air.min(1.0);
    let star = st.var % 2 == 1;
    let up = if air > 0.0 && air < 1.0 { 1.0 } else { 0.0 };
    for s in 0..2 {
        let tuck = arc(air) * up;
        if star {
            t.foot[s] = hs(s, 0.13 + 0.25 * tuck, ANKLE + h + 0.05 * tuck, 0.0);
        } else {
            t.foot[s] = hs(s, 0.13, ANKLE + h + 0.28 * tuck, -0.05 * tuck);
        }
        t.fang[s] = v3(0.7 * tuck, 0.15 * sx(s), 0.0);
        // arms swing back into the crouch and up into the air
        let back = arc(seg(u, 0.1, 0.75));
        let rise = arc(seg(u, 0.6, 1.5));
        let hand = hs(s, 0.1, -0.42, -0.12 * back);
        let upv = if star { hs(s, 0.36, 0.38, 0.0) } else { hs(s, 0.08, 0.5, 0.1) };
        t.hand[s] = hand.lerp(upv, rise);
        t.elbow[s] = hs(s, 0.6, 0.0, -1.0).lerp(hs(s, 1.0, 0.0, 0.0), rise);
    }
    t.head = v3(0.12 * crouch * 5.0 - 0.1 * air.min(1.0), 0.0, 0.0);
    t
}

fn wave(b: f32, a: f32, st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let p = pulse(b);
    legs(&mut t, 0.13, 0.0);
    t.root = v3(0.0, 0.93 - 0.03 * p * a * st.bounce.max(0.5), 0.0);
    let w = (PI * b * 0.5).sin() * 1.25;
    let bump = |x: f32| (-((x - w) / 0.35).powi(2)).exp();
    for s in 0..2 {
        let k = sx(s);
        let bh = bump(k);
        let be = bump(k * 0.55);
        let bs = bump(k * 0.2);
        t.hand[s] = hs(s, 0.43, -0.03 + 0.17 * bh + 0.08 * be, 0.02);
        t.elbow[s] = hs(s, 0.0, -1.0, -0.3).lerp(hs(s, 0.0, 1.0, -0.2), be);
        t.wrist[s] = v3(-0.7 * bh + 0.4 * be, 0.0, 0.0);
        t.shrug[s] = 0.28 * bs;
    }
    t.chest = v3(0.03, 0.0, -0.08 * w);
    t.spine.z = -0.04 * w;
    t.hip.z = 0.05 * w;
    t.head = v3(0.05 * p, 0.0, -0.1 * w);
    t
}

/// Popping: sharp hits into a new angular pose on every beat.
fn pop(b: f32, a: f32, _st: &Style, seed: u32) -> Tgt {
    const LIB: [(V3, V3, f32); 10] = [
        (v3(0.3, 0.24, 0.0), v3(0.3, -1.0, 0.0), 0.0),
        (v3(0.3, -0.26, 0.03), v3(0.3, 1.0, 0.0), 0.3),
        (v3(0.5, 0.02, 0.06), v3(0.0, -1.0, -0.3), -0.4),
        (v3(-0.12, -0.12, 0.3), v3(1.0, -0.4, 0.0), 0.0),
        (v3(0.06, -0.33, -0.05), v3(1.0, 0.0, -0.4), 0.2),
        (v3(0.08, 0.52, 0.04), v3(1.0, 0.0, 0.0), -0.3),
        (v3(0.0, -0.06, 0.5), v3(0.3, -1.0, 0.0), -0.6),
        (v3(-0.06, 0.25, 0.12), v3(1.0, 0.2, 0.0), 0.4),
        (v3(0.25, 0.02, 0.3), v3(0.6, -1.0, 0.0), -0.2),
        (v3(0.08, -0.51, 0.02), v3(0.4, 0.0, -1.0), 0.2),
    ];
    let mut t = Tgt::stand();
    let n = b.floor() as i32;
    let u = b - n as f32;
    let k = smooth(seg(u, 0.0, 0.16));
    let hit = (-u * 10.0).exp();
    let pick = |s: usize, n: i32| LIB[(hash(seed, (n * 2 + s as i32) as u32) % LIB.len() as u32) as usize];
    for s in 0..2 {
        let (h0, e0, w0) = pick(s, n - 1);
        let (h1, e1, w1) = pick(s, n);
        t.hand[s] = hs(s, h0.x, h0.y, h0.z).lerp(hs(s, h1.x, h1.y, h1.z), k);
        t.elbow[s] = hs(s, e0.x, e0.y, e0.z).lerp(hs(s, e1.x, e1.y, e1.z), k);
        t.wrist[s] = v3(w0 + (w1 - w0) * k, 0.0, 0.0);
    }
    let side = |n: i32| if hash(seed ^ 77, (n / 2) as u32) % 2 == 0 { 1.0 } else { -1.0 };
    let wx = side(n - 1) + (side(n) - side(n - 1)) * k;
    legs(&mut t, 0.14, 0.05);
    let yaw = |n: i32| ((hash(seed ^ 13, n as u32) % 100) as f32 / 100.0 - 0.5) * 0.6;
    let hy = |n: i32| ((hash(seed ^ 29, n as u32) % 100) as f32 / 100.0 - 0.5) * 0.9;
    t.root = v3(0.05 * wx, 0.9 - 0.045 * hit * a, 0.0);
    t.hip = v3(0.04, yaw(n - 1) + (yaw(n) - yaw(n - 1)) * k, 0.06 * wx);
    t.chest = v3(0.05 + 0.08 * hit * a, 0.0, -0.05 * wx);
    t.head = v3(0.04 * hit, hy(n - 1) + (hy(n) - hy(n - 1)) * k, 0.0);
    t
}

fn roll(b: f32, a: f32, st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let f = PI * b;
    let a = a.min(1.2);
    legs(&mut t, 0.17, 0.1);
    t.root = v3(0.03 * (f * 0.5).sin(), 0.88 - 0.03 * (1.0 - f.cos()) * 0.5, 0.05 * f.sin() * a);
    t.hip = v3(-0.16 * f.sin() * a, 0.0, 0.0);
    t.spine = v3(0.14 * (f - 0.8).sin() * a, 0.0, 0.0);
    t.chest = v3(0.16 * (f - 1.6).sin() * a, 0.0, 0.0);
    t.head = v3(0.2 * (f - 2.4).sin() * a, 0.0, 0.0);
    let one = (st.var % 2) as usize;
    t.hand[one] = hs(one, -0.11, -0.22, 0.17);
    t.elbow[one] = hs(one, 1.0, -0.5, -0.2);
    let o = 1 - one;
    t.hand[o] = hs(o, 0.22, -0.28 + 0.08 * (f - 1.6).sin(), 0.16);
    t.elbow[o] = hs(o, 0.7, -0.6, -0.6);
    t.wrist = [v3(0.3, 0.0, 0.0); 2];
    t
}

fn clap(b: f32, a: f32, st: &Style) -> Tgt {
    let mut t = groove(b, a * 0.8, st);
    let c = pulse((b - 1.0) * 0.5).powf(3.0);
    let hi = if st.var % 2 == 0 { 0.0 } else { 0.38 };
    for s in 0..2 {
        let open = hs(s, 0.13, -0.18 + hi, 0.25);
        let shut = hs(s, -0.155, -0.12 + hi, 0.31);
        t.hand[s] = open.lerp(shut, c);
        t.elbow[s] = hs(s, 1.0, -0.6, -0.3);
        t.wrist[s] = v3(-0.2, 0.0, 1.2);
    }
    t
}

/// A cartwheel to the left over two beats, and back.
fn cart(b: f32, a: f32, _st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let u = b.rem_euclid(4.0);
    let (tau, dir, x0) = if u < 2.0 { (seg(u, 0.15, 1.85), 1.0, 0.0) } else { (seg(u, 2.15, 3.85), -1.0, 1.3) };
    let e = smooth(tau);
    let x = x0 + 1.3 * dir * e;
    let th = if tau >= 1.0 { 0.0 } else { -TAU * dir * e };
    let star = arc(tau).min(1.0).max(smooth(seg(tau, 0.0, 0.15)) * (1.0 - smooth(seg(tau, 0.85, 1.0))));
    let base = 0.93;
    t.root = v3(x, base, 0.0);
    for s in 0..2 {
        t.foot[s] = hs(s, 0.13 + 0.22 * star, ANKLE, 0.0) + v3(x, 0.0, 0.0);
        t.knee[s] = hs(s, 0.3, 0.0, 1.0);
        t.fang[s] = v3(0.4 * star, 0.0, 0.0);
        t.hand[s] = hs(s, 0.07, -0.5, 0.05).lerp(hs(s, 0.27, 0.46, 0.0), star);
        t.elbow[s] = hs(s, 0.4, 0.0, -1.0).lerp(hs(s, 1.0, 0.0, 0.0), star);
    }
    t.flip = v3(0.0, 0.0, th);
    t.pivot = v3(x, 0.945 - 0.48 * th.sin().abs() * a.min(1.0).max(0.6), 0.0);
    t
}

fn handstand(b: f32, _a: f32, _st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let u = b.rem_euclid(4.0);
    let up = smooth(seg(u, 0.5, 1.2)) - smooth(seg(u, 3.0, 3.6));
    let reach = smooth(seg(u, 0.1, 0.6)).max(up) * (1.0 - smooth(seg(u, 3.5, 3.9)));
    let hold = smooth(seg(u, 1.1, 1.5)) * (1.0 - smooth(seg(u, 2.9, 3.2)));
    legs(&mut t, 0.12, 0.0);
    for s in 0..2 {
        t.hand[s] = hs(s, 0.07, -0.5, 0.05).lerp(hs(s, 0.02, 0.535, 0.0), reach);
        t.elbow[s] = hs(s, 0.4, 0.0, -1.0).lerp(hs(s, 1.0, 0.0, 0.0), reach);
        t.wrist[s] = v3(-1.2 * up, 0.0, 0.0);
    }
    t.shrug = [0.3 * reach, 0.3 * reach];
    let sway = 0.05 * (PI * u).sin() * hold;
    t.foot[0] = v3(0.1, ANKLE, 0.0).lerp(v3(0.1, 0.25, 0.42), hold);
    t.foot[1] = v3(-0.1, ANKLE, 0.0).lerp(v3(-0.1, 0.25, -0.42), hold);
    t.fang[0] = v3(0.8 * hold, 0.0, 0.0);
    t.fang[1] = v3(0.8 * hold, 0.0, 0.0);
    t.head = v3(-0.4 * up, 0.0, 0.0);
    t.root = v3(0.0, 0.93, 0.0);
    t.flip = v3((PI + sway) * up, 0.0, 0.0);
    t.pivot = v3(0.0, 0.985, 0.0);
    t
}

/// A split leap forward, then walking back to the start.
fn leap(b: f32, a: f32, _st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let u = b.rem_euclid(4.0);
    let a = a.clamp(0.5, 1.3);
    let dist = 1.4;
    let air = seg(u, 0.55, 1.45);
    let inair = air > 0.0 && air < 1.0;
    let fly = if inair { 1.0 } else { 0.0 };
    // the walk back: four steps of a quarter each
    let back = seg(u, 2.0, 3.9);
    let z = if u < 2.0 { dist * smooth(seg(u, 0.5, 1.6)) } else { dist * (1.0 - back) };
    let prep = arc(seg(u, 0.1, 0.6));
    let land = arc(seg(u, 1.4, 1.9));
    let h = 4.0 * air * (1.0 - air) * 0.42 * a;
    t.root = v3(0.0, 0.93 - 0.12 * prep - 0.12 * land + h, z);
    t.hip.x = 0.15 * prep + 0.1 * fly + 0.12 * land;
    t.chest.x = -0.06 * fly;
    let sp = arc(air) * fly;
    if u < 2.0 {
        t.foot[0] = v3(0.1, (ANKLE + h - 0.25 * sp).max(ANKLE), z + 0.62 * sp);
        t.foot[1] = v3(-0.1, (ANKLE + h + 0.12 * sp).max(ANKLE), z - 0.6 * sp);
        t.fang = [v3(0.9 * sp, 0.0, 0.0), v3(0.9 * sp, 0.0, 0.0)];
        t.knee = [v3(0.1, 0.0, 1.0), v3(-0.1, -0.4 * sp, 1.0)];
    } else {
        // five steps back: the feet take turns, each landing under the hips
        let mut fz = [0.0f32; 2];
        let mut fy = [ANKLE; 2];
        for s in 0..2 {
            let mut cur = dist;
            let mut y = ANKLE;
            for i in 0..5 {
                if i % 2 != s {
                    continue;
                }
                let to = (dist * (1.0 - (i as f32 + 1.0) * 0.25)).max(0.0);
                let k = seg(back, i as f32 * 0.2, i as f32 * 0.2 + 0.18);
                if k <= 0.0 {
                    break;
                }
                if k < 1.0 {
                    cur += (to - cur) * smooth(k);
                    y = ANKLE + 0.07 * arc(k);
                    break;
                }
                cur = to;
            }
            fz[s] = cur;
            fy[s] = y;
        }
        t.foot[0] = v3(0.11, fy[0], fz[0]);
        t.foot[1] = v3(-0.11, fy[1], fz[1]);
    }
    for s in 0..2 {
        let fwd = if s == 1 { 1.0 } else { 0.0 };
        t.hand[s] = hs(s, 0.08, -0.45, 0.05).lerp(hs(s, 0.3, 0.32, 0.25 * fwd - 0.1), sp + prep * 0.3);
        t.elbow[s] = hs(s, 0.4, 0.0, -1.0).lerp(hs(s, 1.0, 0.0, 0.0), sp);
    }
    t
}

/// Walking in place on the beat, the floor (the world) sliding back underfoot.
fn walk(b: f32, a: f32, st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let half = STRIDE * 0.5;
    for s in 0..2 {
        let ph = (b + s as f32).rem_euclid(2.0);
        let (fz, fy, pitch, toe);
        if ph < 1.0 {
            fz = half - STRIDE * ph;
            fy = ANKLE + 0.04 * smooth(seg(ph, 0.6, 1.0));
            pitch = 0.35 * smooth(seg(ph, 0.55, 1.0));
            toe = 0.6 * smooth(seg(ph, 0.55, 1.0));
        } else {
            let u = ph - 1.0;
            fz = -half + STRIDE * smooth(u);
            fy = ANKLE + 0.04 + 0.1 * arc(u);
            pitch = 0.35 * (1.0 - smooth(seg(u, 0.0, 0.5))) - 0.2 * arc(seg(u, 0.5, 1.0));
            toe = 0.0;
        }
        t.foot[s] = hs(s, 0.1, fy, fz);
        t.fang[s] = v3(pitch, 0.08 * sx(s), 0.0);
        t.toe[s] = toe;
        t.knee[s] = hs(s, 0.1, 0.0, 1.0);
        let sw = (PI * b + if s == 0 { 0.0 } else { PI }).sin();
        t.hand[s] = hs(s, 0.07, -0.47, 0.04 - 0.2 * sw * st.arms.min(1.0) * a.min(1.0));
        t.elbow[s] = hs(s, 0.3, 0.0, -1.0);
        t.wrist[s] = v3(0.25, 0.0, 0.0);
    }
    let sw = (PI * b).sin();
    t.root = v3(0.025 * sw, 0.925 + 0.02 * (TAU * b).cos(), 0.0);
    t.hip = v3(0.03, -0.14 * sw, 0.05 * sw);
    t.chest = v3(0.0, 0.18 * sw, -0.03 * sw);
    t.head = v3(0.0, -0.05 * sw, 0.0);
    t
}

/// Falling face down with arms and legs spread, as a skydiver.
fn fly(b: f32, _a: f32, _st: &Style) -> Tgt {
    let mut t = Tgt::stand();
    let w = (PI * b * 0.25).sin();
    let w2 = (PI * b * 0.25 + 1.3).sin();
    for s in 0..2 {
        t.hand[s] = hs(s, 0.42, 0.18 + 0.06 * w * sx(s), -0.12 - 0.04 * w2);
        t.elbow[s] = hs(s, 0.0, -0.3, -1.0);
        t.wrist[s] = v3(-0.3, 0.0, 0.0);
        t.foot[s] = hs(s, 0.24 + 0.03 * w2, 0.3, -0.28 + 0.04 * w * sx(s));
        t.knee[s] = hs(s, 0.4, 0.0, 1.0);
        t.fang[s] = v3(0.9, 0.0, 0.0);
    }
    t.root = v3(0.0, 0.93, 0.0);
    t.chest = v3(-0.15, 0.0, 0.05 * w);
    t.head = v3(-0.5, 0.0, 0.0);
    t.flip = v3(PI * 0.5, 0.0, 0.0);
    t.pivot = v3(0.0, 1.0, 0.0);
    t
}
