// The brightness and volume read-out: a small glass pill under the menu bar, at the right of
// the display with the pointer, where the Mac shows it. It comes when a key or the assistant
// changes something, stays a moment after the last change and never takes the focus or a
// click. The symbol follows the value: the sun's rays grow, the speaker's waves light up one
// after the other, a line strikes it through when there is no sound.
use super::*;
use crate::app::State;
use crate::gfx::{Align, Glass};
use crate::util::{approach, lerp, smooth};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Brightness,
    /// this display does not let itself be dimmed from the PC
    Fixed,
    Volume,
    Muted,
}
impl Kind {
    fn sun(self) -> bool {
        matches!(self, Kind::Brightness | Kind::Fixed)
    }
    fn struck(self) -> bool {
        matches!(self, Kind::Fixed | Kind::Muted)
    }
}

const PILL: (f32, f32) = (236.0, 44.0);
/// Room around it for the shadow and for its little movements.
const PAD: f32 = 26.0;
/// From the edge of the display and from the menu bar.
const EDGE: f32 = 10.0;
const STAY: f64 = 1.3;
const COME: f64 = 0.30;
const GO: f64 = 0.24;

/// Everything that moves.
#[derive(Clone, Copy)]
struct Look {
    kind: Kind,
    /// the bar, 0 to 1
    v: f32,
    /// what it goes to, and what the number says
    to: f32,
    /// 1: a sun, 0: a speaker
    sun: f32,
    struck: f32,
    /// the pill gives way when a key is pressed at the end of the bar
    push: f32,
    /// 0: not there, 1: there
    up: f32,
}

pub struct Hud {
    /// made when it is needed for the first time
    win: Option<Win>,
    l: Look,
    speed: f32,
    born: f64,
    until: f64,
    gone: Option<f64>,
    last: f64,
}

impl Hud {
    pub fn new() -> Hud {
        Hud { win: None, l: Look { kind: Kind::Volume, v: 0.0, to: 0.0, sun: 0.0, struck: 0.0, push: 0.0, up: 0.0 }, speed: 0.0, born: 0.0, until: 0.0, gone: None, last: 0.0 }
    }

    /// `value` 0 to 1. Call it for every key press, also when nothing could change any more.
    pub fn show(&mut self, gpu: &Gpu, kind: Kind, value: f32, m: &Mon, t: f64) {
        let win = self.win.get_or_insert_with(|| {
            let mut w = Win::new(gpu, Style::Bar, "Read-out");
            w.set_through(true);
            w
        });
        let (w, h) = (PILL.0 + PAD * 2.0, PILL.1 + PAD * 2.0);
        let x = m.rc.right - ((w - PAD + EDGE) * m.scale).round() as i32;
        let y = m.rc.top + ((menubar::H + EDGE - PAD) * m.scale).round() as i32;
        win.place(gpu, x, y, w, h, m.scale);
        let up = win.shown;
        if !up {
            win.show(true);
        }
        // above a full-screen program that keeps itself on top
        win.raise();
        win.dirty = true;
        self.set(kind, value, up, t);
    }

    fn set(&mut self, kind: Kind, value: f32, up: bool, t: f64) {
        let value = value.clamp(0.0, 1.0);
        let l = &mut self.l;
        if !up || self.gone.is_some_and(|g| t - g >= GO) {
            // nothing to be seen: it starts where it is now
            *l = Look { kind, v: value, to: value, sun: kind.sun() as u8 as f32, struck: kind.struck() as u8 as f32, push: 0.0, up: 0.0 };
            (self.born, self.last, self.speed) = (t, t, 0.0);
        } else if let Some(g) = self.gone {
            // on its way out: back from where it is
            self.born = t - COME * (1.0 - ((t - g) / GO).clamp(0.0, 1.0));
        }
        if up && l.kind == kind && value == l.to && !kind.struck() {
            // one more press at the end of the bar
            self.speed += if value >= 1.0 { 260.0 } else if value <= 0.0 { -260.0 } else { 0.0 };
        }
        if l.kind.sun() != kind.sun() {
            // the other bar: it does not slide over from the first one's value
            l.v = value;
        }
        (l.kind, l.to) = (kind, value);
        self.gone = None;
        self.until = t + STAY;
    }

    pub fn window(&self) -> Option<HWND> {
        self.win.as_ref().map(|w| w.hwnd)
    }

    pub fn hide(&mut self) {
        self.gone = None;
        self.l.up = 0.0;
        if let Some(w) = &mut self.win {
            w.show(false);
        }
    }

    /// Something moves: call `tick` and `paint` for every frame. In between, `tick` ten times
    /// a second is enough.
    pub fn animating(&self) -> bool {
        self.win.as_ref().is_some_and(|w| w.shown) && self.moving()
    }
    fn moving(&self) -> bool {
        let l = &self.l;
        self.gone.is_some() || l.up < 1.0 || (l.v - bar(l)).abs() > 0.0005 || (l.sun - l.kind.sun() as u8 as f32).abs() > 0.004 || (l.struck - l.kind.struck() as u8 as f32).abs() > 0.004 || l.push.abs() > 0.05 || self.speed.abs() > 1.0
    }

    pub fn tick(&mut self, t: f64) {
        let Some(shown) = self.win.as_ref().map(|w| w.shown) else { return };
        if !shown {
            return;
        }
        let moved = self.step(t);
        if let Some(w) = &mut self.win {
            w.dirty |= moved;
            if self.gone.is_some_and(|g| t - g >= GO) {
                self.gone = None;
                w.show(false);
            }
        }
    }

    /// One step in time. False: nothing looks different.
    fn step(&mut self, t: f64) -> bool {
        if self.gone.is_none() && t >= self.until {
            self.gone = Some(t);
        }
        if !self.moving() {
            self.last = t;
            return false;
        }
        let dt = (t - self.last).clamp(0.0, 0.05) as f32;
        self.last = t;
        let l = &mut self.l;
        let to = bar(l);
        l.v = approach(l.v, to, 16.0, dt);
        if (l.v - to).abs() < 0.0005 {
            l.v = to;
        }
        l.sun = approach(l.sun, l.kind.sun() as u8 as f32, 18.0, dt);
        l.struck = approach(l.struck, l.kind.struck() as u8 as f32, 14.0, dt);
        // a stiff spring in small steps
        for _ in 0..8 {
            let h = dt / 8.0;
            self.speed += (-900.0 * l.push - 38.0 * self.speed) * h;
            l.push += self.speed * h;
        }
        l.up = match self.gone {
            Some(g) => 1.0 - ((t - g) / GO).clamp(0.0, 1.0) as f32,
            None => ((t - self.born) / COME).clamp(0.0, 1.0) as f32,
        };
        true
    }

    /// True when it drew something.
    pub fn paint(&mut self, gpu: &Gpu, st: &State) -> bool {
        self.draw(gpu, st.dark, st.liquid_glass)
    }
    fn draw(&mut self, gpu: &Gpu, dark: bool, liquid: bool) -> bool {
        let l = self.l;
        let Some(w) = self.win.as_mut().filter(|w| w.shown && w.dirty) else { return false };
        w.draw(gpu, dark, &mut |p| pill(p, PAD, PAD, &l, liquid));
        true
    }
}

/// Where the bar goes: a muted speaker plays nothing.
fn bar(l: &Look) -> f32 {
    if l.kind == Kind::Muted { 0.0 } else { l.to }
}

// ------------------------------------------------------------------ drawing
const SPEAKER: &str = r#"<svg viewBox="0 0 24 24"><path fill="currentColor" d="M1.8 9.7c0-.7.5-1.2 1.2-1.2h2.3c.35 0 .68-.12.95-.35l3.5-3.1c.75-.66 1.95-.13 1.95.87v12.16c0 1-1.2 1.53-1.95.87l-3.5-3.1c-.27-.23-.6-.35-.95-.35H3c-.7 0-1.2-.5-1.2-1.2z"/></svg>"#;
/// The same in the middle, with a gap beside the line that strikes it through.
const SPEAKER_CUT: &str = r#"<svg viewBox="0 0 24 24"><path fill="currentColor" d="M11.3 8.26L11.45 8.15L14.95 5.05L15.19 4.89L15.44 4.79L15.7 4.76L15.96 4.78L16.21 4.86L16.43 4.99L16.62 5.17L16.77 5.38L16.87 5.63L16.9 5.92L16.9 13.86zM7 9.7L7.01 9.5L7.06 9.31L7.13 9.13L7.22 8.98L7.34 8.84L7.48 8.72L7.63 8.63L7.81 8.56L8 8.51L8.2 8.5L9.35 8.5L16.9 16.05L16.9 18.08L16.87 18.37L16.77 18.62L16.62 18.83L16.43 19.01L16.21 19.14L15.96 19.22L15.7 19.24L15.44 19.21L15.19 19.11L14.95 18.95L11.45 15.85L11.28 15.73L11.1 15.63L10.91 15.56L10.71 15.51L10.5 15.5L8.2 15.5L8 15.49L7.81 15.44L7.63 15.37L7.48 15.28L7.34 15.16L7.22 15.02L7.13 14.87L7.06 14.69L7.01 14.5L7 14.3z"/></svg>"#;
const SUN_CUT: &str = r#"<svg viewBox="0 0 24 24"><path fill="currentColor" d="M10.64 7.6A4.6 4.6 0 0 1 16.4 13.36zM9.2 8.35A4.6 4.6 0 1 0 15.65 14.8z"/></svg>"#;

/// The symbol in a box of `size`, its middle at (cx, cy).
fn symbol(p: &mut Paint, cx: f32, cy: f32, size: f32, l: &Look, fg: C) {
    let k = size / 24.0;
    let at = |x: f32, y: f32| (cx + (x - 12.0) * k, cy + (y - 12.0) * k);
    let r = R::new(cx - size / 2.0, cy - size / 2.0, size, size);
    let whole = 1.0 - smooth((l.struck * 2.0).min(1.0));
    let cut = smooth((l.struck * 2.0 - 1.0).max(0.0));
    let sound = 1.0 - l.sun;
    if sound > 0.01 {
        let c = fg.alpha(sound);
        // it moves to the middle when its waves leave
        p.svg(SPEAKER, r.off(5.2 * k * l.struck, 0.0), c.alpha(1.0 - cut));
        p.svg(SPEAKER_CUT, r, c.alpha(cut));
        let (wx, wy) = at(9.9, 12.0);
        for (i, (rad, half)) in [(5.0f32, 0.66f32), (8.4, 0.73), (11.8, 0.76)].into_iter().enumerate() {
            let from = [0.004, 0.34, 0.67][i];
            let lit = smooth(((l.v - from) / 0.06).clamp(0.0, 1.0));
            let a = whole * (0.26 + 0.74 * lit);
            if a > 0.004 {
                let q = std::f32::consts::FRAC_PI_2;
                p.arc(wx, wy, rad * k, q - half, q + half, 1.9 * k, c.alpha(a));
            }
        }
    }
    if l.sun > 0.01 {
        let c = fg.alpha(l.sun);
        let full = 1.0 - cut;
        if full > 0.01 {
            p.circle(cx, cy, 4.6 * k, c.alpha(full));
        }
        p.svg(SUN_CUT, r, c.alpha(cut));
        // from dots to rays
        let long = 0.15 + 3.0 * l.v.clamp(0.0, 1.0);
        for i in 0..8 {
            let a = i as f32 * std::f32::consts::FRAC_PI_4;
            // two of them lie under the line that strikes it through
            let c = c.alpha(if i == 3 || i == 7 { whole } else { 1.0 });
            let (s, o) = a.sin_cos();
            let (r0, r1) = (7.3 * k, (7.3 + long) * k);
            p.line(cx + s * r0, cy - o * r0, cx + s * r1, cy - o * r1, 1.9 * k, c);
        }
    }
    if l.struck > 0.01 {
        let g = smooth((l.struck * 1.25).min(1.0));
        let ((x0, y0), (x1, y1)) = (at(4.3, 4.3), at(19.7, 19.7));
        p.line(x0, y0, lerp(x0, x1, g), lerp(y0, y1, g), 1.9 * k, fg.alpha(smooth((l.struck * 4.0).min(1.0))));
    }
}

/// The number in cells of the same width, so that it stands still while it counts.
fn number(p: &mut Paint, right: f32, cy: f32, v: f32, c: C) {
    let (size, weight) = (12.5, 600);
    let cell = p.gpu.measure("0", size, weight).0 + 0.4;
    let sign = p.gpu.measure("%", size, weight).0;
    p.text_in("%", R::new(right - sign - 1.0, cy - 9.0, sign + 2.0, 18.0), size, weight, c, Align::Right);
    let mut x = right - sign + 0.5;
    for ch in ((v * 100.0).round() as u32).to_string().chars().rev() {
        x -= cell;
        p.text_in(ch.encode_utf8(&mut [0; 4]), R::new(x - 2.0, cy - 9.0, cell + 4.0, 18.0), size, weight, c, Align::Center);
    }
}

fn pill(p: &mut Paint, x: f32, y: f32, l: &Look, liquid: bool) {
    let dark = p.dark;
    let th = Theme { dark };
    // it grows out of the menu bar's corner
    let e = 1.0 - (1.0 - l.up).powi(3);
    let k = 0.86 + 0.14 * e;
    let r = R::new(x + PILL.0 * (1.0 - k) + l.push, y - 9.0 * (1.0 - e), PILL.0 * k, PILL.1 * k);
    p.alpha = smooth((l.up * 1.6).min(1.0));
    let round = r.h / 2.0;
    p.glass(r, &Glass { radius: round, band: 11.0, disp: if liquid { 20.0 } else { 0.0 }, frost: if liquid { 0.6 } else { 0.9 }, tint: th.menu_tint(), rim: 1.0, shadow: 0.26, shadow_blur: 14.0, shadow_y: 5.0, opacity: 1.0, pointer: None });
    p.rrect_stroke(r.inset(0.25), round, 0.5, if dark { C::white(0.18) } else { C::black(0.12) });
    let fg = if dark { C::white(0.96) } else { C::black(0.82) };
    let cy = r.cy();
    symbol(p, r.x + 26.0 * k, cy, 23.0 * k, l, fg);
    let (left, right) = (r.x + 48.0 * k, r.r() - 16.0 * k);
    // without a bar when there is nothing to set
    let words = l.sun * l.struck;
    if words > 0.01 {
        p.text_in("Use the display\u{2019}s buttons", R::new(left, cy - 10.0, right - left, 20.0), 12.5 * k, 500, th.text().alpha(words), Align::Left);
    }
    let a = 1.0 - words;
    if a > 0.01 {
        let bar = R::new(left, cy - 3.0, right - left - 47.0 * k, 6.0);
        p.rrect(bar, 3.0, (if dark { C::white(0.2) } else { C::black(0.13) }).alpha(a));
        // round at both ends, and gone only at zero
        let w = bar.w * l.v.clamp(0.0, 1.0);
        if w > 0.3 {
            p.rrect(R::new(bar.x, bar.y, w.max(6.0), 6.0), 3.0, fg.alpha(a * (w / 4.0).min(1.0)));
        }
        let still = th.text2();
        // one leaves before the other comes
        let quiet = l.struck * (1.0 - l.sun) * 2.0 - 1.0;
        if quiet > 0.0 {
            p.text_in("Muted", R::new(right - 44.0, cy - 9.0, 44.0, 18.0), 12.0, 600, still.alpha(a * quiet), Align::Right);
        }
        if quiet < 0.0 {
            number(p, right, cy, l.to, still.alpha(a * -quiet));
        }
    }
    p.alpha = 1.0;
}

// ------------------------------------------------------------------ previews
/// A made-up wallpaper for test pictures: BGRA.
pub fn test_wallpaper(w: u32, h: u32, night: bool) -> Vec<u8> {
    let spots: [([f32; 2], f32, [f32; 3]); 5] = if night { [([0.15, 0.2], 0.55, [0.10, 0.16, 0.55]), ([0.85, 0.15], 0.5, [0.55, 0.12, 0.50]), ([0.6, 0.75], 0.55, [0.95, 0.36, 0.22]), ([0.2, 0.9], 0.45, [0.04, 0.36, 0.50]), ([0.95, 0.8], 0.4, [0.24, 0.08, 0.36])] } else { [([0.1, 0.15], 0.55, [0.55, 0.80, 1.0]), ([0.85, 0.1], 0.5, [1.0, 0.86, 0.72]), ([0.55, 0.7], 0.55, [0.98, 0.62, 0.62]), ([0.15, 0.95], 0.45, [0.45, 0.82, 0.78]), ([0.95, 0.85], 0.4, [0.72, 0.66, 1.0])] };
    let base = if night { [0.03, 0.04, 0.12] } else { [0.86, 0.90, 0.96] };
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for j in 0..h {
        for i in 0..w {
            let (x, y) = (i as f32 / w as f32, j as f32 / h as f32);
            // soft folds, so that the glass has something to bend
            let f = 0.5 + 0.5 * ((x * 9.0 + (y * 6.0 + x * 3.0).sin() * 1.6).sin() * (y * 5.0 - x * 2.0).cos());
            let mut c = base;
            for (at, size, col) in spots {
                let d = ((x - at[0]).powi(2) * 1.8 + (y - at[1]).powi(2)).sqrt() / size;
                let a = (-(d * d) * 2.2).exp() * (0.75 + 0.35 * f);
                for k in 0..3 {
                    c[k] += (col[k] - c[k]) * a.min(1.0);
                }
            }
            out.extend([c[2], c[1], c[0]].map(|v| (v * 255.0).clamp(0.0, 255.0) as u8));
            out.push(255);
        }
    }
    out
}

/// A sheet over the test wallpaper, saved as a PNG: `f` draws in DIPs.
pub fn sheet(gpu: &Gpu, path: &std::path::Path, w: f32, h: f32, scale: f32, dark: bool, f: &mut dyn FnMut(&mut Paint)) -> Result<()> {
    let (pw, ph) = ((w * scale) as u32, (h * scale) as u32);
    let (bw, bh) = (512u32, (512.0 * h / w) as u32);
    let back = test_wallpaper(bw, bh, dark);
    gpu.set_backdrop(bw, bh, &back, (0.0, 0.0), (pw as f32, ph as f32));
    let img = gpu.image_from_pixels(bw, bh, &back);
    let off = gpu.offscreen(pw, ph)?;
    gpu.paint(&off.rt, pw, ph, (0.0, 0.0), scale, dark, &mut |p| {
        if let Some(i) = &img {
            p.image(i, R::new(0.0, 0.0, w, h), 1.0);
        }
        f(p);
    });
    crate::gfx::save_png(&gpu.wic, path, pw, ph, &off.read(gpu), true)
}

/// `--hud-preview <dir>`: every state, light and dark, and its way in and out.
pub fn cli(args: &[String]) -> bool {
    let Some(i) = args.iter().position(|a| a == "--hud-preview") else { return false };
    let dir = std::path::PathBuf::from(args.get(i + 1).map(String::as_str).unwrap_or("."));
    let _ = std::fs::create_dir_all(&dir);
    if let Err(e) = Gpu::new().and_then(|g| preview(&g, &dir)) {
        println!("preview: {e}");
    }
    true
}

fn preview(gpu: &Gpu, dir: &std::path::Path) -> Result<()> {
    let still = |kind: Kind, v: f32| Look { kind, v: if kind == Kind::Muted { 0.0 } else { v }, to: v, sun: kind.sun() as u8 as f32, struck: kind.struck() as u8 as f32, push: 0.0, up: 1.0 };
    let states = [still(Kind::Brightness, 0.0), still(Kind::Brightness, 0.0625), still(Kind::Brightness, 0.5), still(Kind::Brightness, 1.0), still(Kind::Fixed, 0.5), still(Kind::Volume, 0.0), still(Kind::Volume, 0.19), still(Kind::Volume, 0.5), still(Kind::Volume, 1.0), still(Kind::Muted, 0.5)];
    for dark in [false, true] {
        let name = if dark { "dark" } else { "light" };
        sheet(gpu, &dir.join(format!("hud-states-{name}.png")), 560.0, 340.0, 2.0, dark, &mut |p| {
            for (i, l) in states.iter().enumerate() {
                pill(p, 30.0 + (i / 5) as f32 * 266.0, 26.0 + (i % 5) as f32 * 60.0, l, true);
            }
        })?;
        // from the first key press to the end: up twice, mute, sound on again, out
        let mut h = Hud::new();
        let keys = [(0.0, Kind::Volume, 0.5), (0.35, Kind::Volume, 0.5625), (0.45, Kind::Volume, 0.625), (0.8, Kind::Muted, 0.625), (1.3, Kind::Volume, 0.625), (1.8, Kind::Brightness, 0.4)];
        let (mut n, mut t, mut shots) = (0, 0.0f64, vec![]);
        while shots.len() < 24 {
            while n < keys.len() && t >= keys[n].0 {
                h.set(keys[n].1, keys[n].2, n > 0, t);
                n += 1;
            }
            h.step(t);
            if (t * 60.0).round() as i64 % 9 == 0 {
                shots.push(h.l);
            }
            t += 1.0 / 60.0;
        }
        sheet(gpu, &dir.join(format!("hud-motion-{name}.png")), 820.0, 500.0, 1.5, dark, &mut |p| {
            for (i, l) in shots.iter().enumerate() {
                pill(p, 24.0 + (i / 8) as f32 * 266.0, 20.0 + (i % 8) as f32 * 59.0, l, true);
            }
        })?;
    }
    println!("written to {}", dir.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `h` at 60 frames a second up to `to`; how many of them had to be drawn?
    fn run(h: &mut Hud, from: f64, to: f64) -> usize {
        let n = ((to - from) * 60.0).round() as usize;
        (1..=n).filter(|i| h.step(from + *i as f64 / 60.0)).count()
    }

    #[test]
    fn stays_after_the_last_change() {
        let mut h = Hud::new();
        h.set(Kind::Volume, 0.5, false, 10.0);
        assert_eq!((h.l.v, h.l.up), (0.5, 0.0), "the bar starts where it is");
        assert!(run(&mut h, 10.0, 11.2) < 25, "while it only stands there nothing is drawn");
        assert!(h.gone.is_none() && !h.moving() && h.l.up == 1.0);
        // one more key press: another 1.3 seconds from now
        h.set(Kind::Volume, 0.5625, true, 11.2);
        run(&mut h, 11.2, 11.3);
        assert!(h.l.v > 0.52 && h.l.v < 0.5625, "it glides: {}", h.l.v);
        run(&mut h, 11.3, 12.45);
        assert_eq!((h.gone, h.l.v), (None, 0.5625));
        run(&mut h, 12.45, 12.6);
        assert!(h.gone.is_some() && h.l.up < 1.0);
        // called back on its way out: it turns round where it is
        let up = h.l.up;
        h.set(Kind::Volume, 0.625, true, 12.6);
        h.step(12.6);
        assert!(h.gone.is_none() && (h.l.up - up).abs() < 0.12, "{} after {up}", h.l.up);
        run(&mut h, 12.6, 14.3);
        assert_eq!(h.l.up, 0.0);
    }

    /// The real window, on a desktop nobody sees: it takes neither the focus nor a click.
    #[test]
    fn the_window() {
        use windows::Win32::System::StationsAndDesktops::*;
        unsafe {
            let desk = CreateDesktopW(w!("MacDesktopHudTest"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None).unwrap();
            SetThreadDesktop(desk).unwrap();
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
            register_class();
            let gpu = Gpu::new().unwrap();
            // somebody else's window under it, with the focus
            let plain = CreateWindowExW(WINDOW_EX_STYLE(0), w!("MacDesktopUI"), w!("under"), WS_POPUP, 0, 0, 2560, 1440, None, None, None, None).unwrap();
            let _ = ShowWindow(plain, SW_SHOW);
            let _ = SetActiveWindow(plain);
            let _ = SetFocus(Some(plain));
            assert_eq!(GetFocus(), plain);
            let rc = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
            let m = Mon { rc, work: rc, primary: true, scale: 1.25 };
            let mut h = Hud::new();
            assert!(!h.animating() && !h.draw(&gpu, true, true));
            h.show(&gpu, Kind::Brightness, 0.5, &m, 10.0);
            let hwnd = h.win.as_ref().unwrap().hwnd;
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            for bit in [WS_EX_NOACTIVATE, WS_EX_TOPMOST, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_EX_LAYERED] {
                assert!(ex & bit.0 != 0, "{ex:x}");
            }
            let mut r = RECT::default();
            GetWindowRect(hwnd, &mut r).unwrap();
            // the pill: 10 from the right edge, 10 under the menu bar
            let (right, top) = (r.right as f32 / 1.25 - PAD, r.top as f32 / 1.25 + PAD);
            assert!((right - (2048.0 - EDGE)).abs() < 1.0 && (top - menubar::H - EDGE).abs() < 1.0, "{right} {top}");
            assert_eq!(WindowFromPoint(POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 }), plain);
            // a key held down for half a second, then it stands there, then it goes
            let (mut t, mut drawn, mut longest) = (10.0, 0, 0.0f64);
            while t < 12.5 {
                t += 1.0 / 60.0;
                if t < 10.5 && drawn % 3 == 0 {
                    h.show(&gpu, Kind::Brightness, 0.5 + (t as f32 - 10.0), &m, t);
                }
                h.tick(t);
                let t0 = std::time::Instant::now();
                if h.draw(&gpu, true, true) {
                    drawn += 1;
                    if drawn > 1 {
                        longest = longest.max(t0.elapsed().as_secs_f64() * 1000.0);
                    }
                }
            }
            assert!(!IsWindowVisible(hwnd).as_bool() && !h.animating() && GetFocus() == plain);
            assert!((30..90).contains(&drawn), "{drawn} pictures");
            println!("{drawn} pictures in 2.5 s, the longest {longest:.1} ms");
            let _ = DestroyWindow(hwnd);
            let _ = DestroyWindow(plain);
        }
    }

    #[test]
    fn muted_and_the_ends_of_the_bar() {
        let mut h = Hud::new();
        h.set(Kind::Volume, 1.0, false, 0.0);
        run(&mut h, 0.0, 0.5);
        assert!(!h.moving());
        // louder than loud: the pill gives way to the right and comes back
        h.set(Kind::Volume, 1.0, true, 0.5);
        let most = (1..60).map(|i| { h.step(0.5 + i as f64 / 60.0); h.l.push }).fold(0.0, f32::max);
        assert!(most > 1.5 && most < 6.0, "{most}");
        assert!(h.l.push.abs() < 0.1);
        h.set(Kind::Muted, 1.0, true, 1.5);
        run(&mut h, 1.5, 2.4);
        assert_eq!(h.l.v, 0.0);
        assert!(h.l.struck > 0.99 && h.l.push.abs() < 0.1, "no push while it is muted");
        // brightness now: its own bar, not a slide from the other one's value
        h.set(Kind::Brightness, 0.75, true, 2.4);
        h.step(2.41);
        assert_eq!(h.l.v, 0.75);
        // quieter than silent: to the left
        h.set(Kind::Volume, 0.0, true, 3.0);
        run(&mut h, 3.0, 3.6);
        h.set(Kind::Volume, 0.0, true, 3.6);
        h.step(3.63);
        assert!(h.l.push < -0.5);
    }
}
