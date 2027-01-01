// The card that comes up when headphones are near or connect, like the one of the iPhone: a
// sheet of glass that slides in from the bottom of the main display with the real thing in it.
// The case opens, the buds rise out of it and stand beside it, each over its own battery; one
// click connects them. It leaves after eight seconds, stays under the pointer, follows what
// the headphones say about themselves, and never takes the focus.
//
// The model is a distance field, marched by a pixel shader while the card is up; everything
// is given back when it has gone. Its first compilation takes two seconds: `warm` does it on a
// quiet thread, a flat drawing stands in until then.
use super::*;
use crate::app::State;
use crate::gfx::{Align, Effect, Glass, ACCENT};
pub use crate::sys::airpods::Pods as PodsInfo;
use crate::sys::airpods::{about, Cell, Shape};
use crate::util::{approach, lerp, smooth};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CardAct {
    /// "Connect" was clicked: for `Airpods::connect(id, true)`
    Connect(GUID),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Button,
    Close,
}

/// What the button says.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Link {
    Offer,
    Busy,
    Done,
    Failed,
}

const WIDTH: f32 = 348.0;
/// The name on top, the model, a line of batteries, the button.
const HEAD: f32 = 46.0;
const VIEW: (f32, f32) = (320.0, 176.0);
const LINE: f32 = 44.0;
const EDGE: f32 = 16.0;
const BUTTON: f32 = 36.0;
/// The button's round ends and the card's corners have the same middle.
const RADIUS: f32 = EDGE + BUTTON / 2.0;
/// Room around it for the shadow.
const PAD: f32 = 30.0;
/// Over the Dock, or over the edge of the display.
const GAP: f32 = 14.0;

const STAY: f64 = 8.0;
/// Once connected there is nothing more to do.
const AFTER: f64 = 3.0;
/// After the pointer has left it.
const LINGER: f64 = 2.0;
/// A pointer that rests on it for so long was forgotten there.
const FORGOTTEN: f64 = 60.0;
/// Nobody answered the click.
const PATIENCE: f64 = 15.0;
/// The graphics driver translates a new shader in threads of its own, and whoever draws with
/// it before that is done waits: measured at up to 0.2 s, with 0.3 s of patience at 2 ms.
const SETTLES: f64 = 0.5;
const OPENS_AT: f64 = 0.30;
const OPENING: f32 = 1.6;
const CLOSING: f32 = 1.0;

// ------------------------------------------------------------------ the scene
fn part(x: f32, from: f32, to: f32) -> f32 {
    smooth(((x - from) / (to - from)).clamp(0.0, 1.0))
}
fn over_ear(s: Shape) -> bool {
    matches!(s, Shape::Max | Shape::Headphones)
}
fn source(over: bool) -> String {
    format!("{STUDIO}{}", if over { OVER } else { PODS })
}

/// The shell's colour and that of the ear tips or cushions, as light and not as screen values.
/// The numbers are Apple's; they are the same for Beats. Other brands say nothing: black.
fn tone(p: &PodsInfo) -> ([f32; 3], [f32; 3]) {
    let c = match p.shape {
        Shape::Long | Shape::Short | Shape::Tips => 0,
        // the silver one is the one everybody knows
        Shape::Max if matches!(p.colour, 0 | 13..) => 6,
        _ if p.model == 0 => 1,
        _ => p.colour,
    };
    let shell = match c {
        0 => [0.93, 0.93, 0.935],
        2 => [0.62, 0.030, 0.035],
        3 => [0.045, 0.16, 0.50],
        4 => [0.88, 0.48, 0.50],
        5 => [0.22, 0.225, 0.235],
        6 => [0.80, 0.81, 0.83],
        7 => [0.80, 0.62, 0.42],
        8 => [0.80, 0.50, 0.44],
        9 => [0.11, 0.115, 0.125],
        10 => [0.020, 0.045, 0.13],
        11 => [0.42, 0.60, 0.78],
        12 => [0.90, 0.68, 0.12],
        _ => [0.018, 0.018, 0.020],
    };
    let second = match c {
        0 => [0.76, 0.77, 0.79],
        1 | 13.. => [0.036, 0.036, 0.040],
        _ => shell.map(|v| v * 0.78),
    };
    (shell, second)
}

/// The shader's parameters `t` seconds after the card came, with the lid and the buds `stage`
/// (0 to 1) on their way out; `seen`: how much of each bud is here.
fn scene(p: &PodsInfo, t: f32, stage: f32, seen: [f32; 2]) -> [[f32; 4]; 10] {
    let (shell, second) = tone(p);
    let col = |c: [f32; 3]| [c[0], c[1], c[2], 0.0];
    if over_ear(p.shape) {
        let max = p.shape == Shape::Max;
        // a quick turn as they come in, then slowly on
        let yaw = lerp(-2.2, -0.55, part(t, 0.0, 1.2)) + (t - 0.4).max(0.0) * 0.42;
        return [
            [3.55, 9.2, 0.20, t],
            [0.0; 4],
            [0.0; 4],
            [0.0, 0.12 + 0.10 * (t * 1.3).sin(), 0.0, yaw],
            if max { [1.50, 1.80, 0.50, 1.32] } else { [1.36, 1.62, 0.48, 1.30] },
            [0.0; 4],
            [if max { 0.0 } else { 1.0 }, 0.0, 0.0, 1.0],
            [1.0, 1.0, 1.0, if max { 0.3 } else { 0.2 }],
            col(shell),
            col(second),
        ];
    }
    // up, then out to the side, then down: they do not touch the case on their way
    let (lid, rise, glide, down) = (part(stage, 0.0, 0.42), part(stage, 0.25, 0.66), part(stage, 0.52, 0.94), part(stage, 0.60, 1.0));
    // the case's half width, height, depth and corner; its seam; the stem's end and radius
    let long = p.shape == Shape::Long;
    let (c, seam, stem) = match p.shape {
        Shape::Long => ([2.21f32, 2.67, 1.06, 1.95], 1.25f32, [-2.45f32, 0.27]),
        Shape::Short => ([2.62, 2.32, 1.07, 2.05], 0.78, [-1.45, 0.29]),
        Shape::Tips => ([3.03, 2.26, 1.085, 2.05], 0.72, [-1.44, 0.29]),
        _ => ([2.85, 2.10, 1.15, 1.95], 0.62, [0.5, 0.0]),
    };
    // how much the picture shows (centimetres from top to bottom), and what is in its middle
    let (mid, tall) = if long { (2.80, 7.9) } else { (2.45, 7.2) };
    let k = 0.90;
    // they grow a little while they come nearer
    let bk = lerp(if long { 0.78 } else { 0.88 }, 1.06, glide);
    let yaw = lerp(-1.5, 0.30 * (t * 0.7).sin() - 0.18, part(t, 0.0, 1.1));
    let rim = (c[1] + seam) * k;
    let low = stem[0].min(-0.4) * bk;
    // in the case, over it, and beside it
    let y0 = rim - if long { 0.62 } else { 0.95 } * bk;
    let y1 = rim + if long { -0.05 } else { 0.20 } - low;
    let y2 = if long { 0.80 } else { 1.05 } - stem[0].min(-1.2) * bk + 0.09 * (t * 1.3).sin();
    // both turn their ear tips to the eye first, then slowly around
    let turn = 0.50 + 0.48 * (t - 1.9).max(0.0);
    let bud = |side: f32| {
        let (s, o) = yaw.sin_cos();
        let x = side * c[0] * if long { 0.44 } else { 0.46 } * k;
        // beside the case each stands over its battery: in the first and the last third
        let beside = side * tall * VIEW.0 / VIEW.1 / 3.0;
        [lerp(x * o, beside, glide), lerp(lerp(y0, y1, rise), y2, down), lerp(-x * s, 0.0, glide), lerp(yaw, side * turn, glide)]
    };
    // the long ones need more room on their way
    let wide = if long { rise * (1.0 - down) } else { 0.0 };
    let lamp = if p.case.charging || p.case.pct.is_some_and(|v| v <= 20) { 2.0 } else { 1.0 };
    [
        [mid + 0.45 * wide, tall + 1.5 * wide, 0.23, t],
        bud(-1.0),
        bud(1.0),
        [0.0, 0.0, 0.0, yaw],
        c,
        [lid * 1.75, seam, lamp, k],
        [stem[0], stem[1], (p.shape == Shape::Tips || p.shape == Shape::Buds) as u8 as f32, bk],
        [seen[0], seen[1], 1.0, 0.10],
        col(shell),
        col(second),
    ]
}

// ------------------------------------------------------------------ the card without its window
/// What it shows and how far everything has moved.
struct Card {
    pods: PodsInfo,
    link: Link,
    was: Link,
    /// from the old words on the button (0) to the new ones (1)
    words: f32,
    /// DIPs below its place, and how fast
    off: f32,
    speed: f32,
    /// this far down it cannot be seen
    travel: f32,
    /// a display lies below this one: it fades instead of sliding across that one
    fade: bool,
    /// lid and buds: 0 shut, 1 standing beside the case
    stage: f32,
    out: bool,
    seen: [f32; 2],
    /// 0 the flat drawing, 1 the model
    solid: f32,
    model: bool,
    /// the pointer is on the button, on the cross; the button is held down
    glow: [f32; 3],
    over: bool,
    hover: Option<Hit>,
    down: Option<Hit>,
    born: f64,
    until: f64,
    gone: Option<f64>,
    last: f64,
    drawn: f64,
    moved: f64,
    asked: f64,
}

fn link_of(p: &PodsInfo) -> Link {
    if p.connected { Link::Done } else { Link::Offer }
}
/// A bud nobody has heard of lies somewhere else.
fn here(p: &PodsInfo) -> [f32; 2] {
    let known = |c: Cell, more: bool| c.pct.is_some() || more;
    let (l, r) = (known(p.left, p.worn.left || p.cased.left), known(p.right, p.worn.right || p.cased.right));
    // nothing known at all: another brand, which does not say
    [if l || !r { 1.0 } else { 0.22 }, if r || !l { 1.0 } else { 0.22 }]
}
/// Is there anything to say about batteries?
fn has_line(p: &PodsInfo) -> bool {
    [p.left, p.right, p.case, p.one].iter().any(|c| c.pct.is_some())
}
/// The top of the card: the name, and under it which generation they are.
fn head(p: &PodsInfo) -> f32 {
    if about(p).model.is_empty() { HEAD } else { HEAD + 17.0 }
}
/// How noise cancellation and transparency are switched, for the headphones that have both.
fn hint(p: &PodsInfo) -> String {
    let a = about(p);
    if a.switch.is_empty() { String::new() } else { format!("{}: noise cancellation or transparency", a.switch.split(" until").next().unwrap_or("")) }
}
fn height(p: &PodsInfo) -> f32 {
    head(p) + VIEW.1 + if has_line(p) { LINE } else { 6.0 } + if hint(p).is_empty() { 0.0 } else { 20.0 } + 18.0 + BUTTON + EDGE
}

impl Card {
    fn new(p: PodsInfo, travel: f32, fade: bool, t: f64) -> Card {
        let link = link_of(&p);
        let (seen, out) = (here(&p), p.lid != Some(false));
        Card { pods: p, link, was: link, words: 1.0, off: travel, speed: 0.0, travel, fade, stage: 0.0, out, seen, solid: 0.0, model: false, glow: [0.0; 3], over: false, hover: None, down: None, born: t, until: t + STAY, gone: None, last: t, drawn: 0.0, moved: t, asked: 0.0 }
    }

    fn turn(&mut self, to: Link) {
        if to != self.link {
            (self.was, self.link, self.words) = (self.link, to, 0.0);
        }
    }

    fn update(&mut self, p: PodsInfo, t: f64) {
        if p.connected && self.link != Link::Done {
            self.turn(Link::Done);
            self.until = t + AFTER;
        } else if !p.connected && self.link == Link::Done {
            self.turn(Link::Offer);
        }
        match p.lid {
            // shut again: the buds go back in, and the card with them
            Some(false) if self.out => {
                self.out = false;
                self.until = t + CLOSING as f64 + 0.35;
            }
            Some(true) if !self.out => {
                self.out = true;
                self.until = t + STAY;
                self.gone = None;
            }
            // (None: no bud in the case, or none that speaks)
            _ => {}
        }
        self.pods = p;
    }

    fn failed(&mut self, t: f64) {
        if self.link == Link::Busy {
            self.turn(Link::Failed);
            self.until = t + STAY;
        }
    }

    fn event(&mut self, ev: &Ev, card: R, hits: &Hits<Hit>, t: f64) -> Option<CardAct> {
        match *ev {
            Ev::Move(_, x, y) => {
                self.over = card.has(x, y);
                self.hover = hits.at(x, y);
                self.moved = t;
            }
            Ev::Leave(_) => (self.over, self.hover, self.down) = (false, None, None),
            Ev::Down(_, x, y, 0) => self.down = hits.at(x, y),
            Ev::Up(_, x, y, 0) => {
                let hit = self.down.take().filter(|&h| hits.at(x, y) == Some(h));
                match hit {
                    Some(Hit::Close) => {
                        self.gone.get_or_insert(t);
                    }
                    Some(Hit::Button) if self.gone.is_none() && matches!(self.link, Link::Offer | Link::Failed) => {
                        self.turn(Link::Busy);
                        self.asked = t;
                        self.until = t + PATIENCE + 1.0;
                        return Some(CardAct::Connect(self.pods.id));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        None
    }

    fn sliding(&self) -> bool {
        self.gone.is_some() || self.off.abs() > 0.05 || self.speed.abs() > 1.0
    }
    fn away(&self) -> bool {
        self.gone.is_some() && self.off >= self.travel
    }

    /// One step in time. True: it is time for a new picture.
    fn step(&mut self, t: f64) -> bool {
        let dt = (t - self.last).clamp(0.0, 0.05) as f32;
        self.last = t;
        if self.gone.is_none() {
            if self.over && t - self.moved < FORGOTTEN {
                self.until = self.until.max(t + LINGER);
            }
            if self.link == Link::Busy && t - self.asked > PATIENCE {
                self.failed(t);
            }
            if t >= self.until {
                self.gone = Some(t);
            }
        }
        let n = 6;
        for _ in 0..n {
            let h = dt / n as f32;
            // in on a spring, out as if it fell
            self.speed += h * if self.gone.is_some() { 7000.0 } else { -170.0 * self.off - 22.0 * self.speed };
            self.off += self.speed * h;
        }
        self.off = self.off.min(self.travel);
        if !self.sliding() {
            (self.off, self.speed) = (0.0, 0.0);
        }
        if t - self.born > OPENS_AT || !self.out {
            let by = if self.out { dt / OPENING } else { -dt / CLOSING };
            self.stage = (self.stage + by).clamp(0.0, 1.0);
        }
        for (s, to) in self.seen.iter_mut().zip(here(&self.pods)) {
            *s = approach(*s, to, 6.0, dt);
        }
        self.words = (self.words + dt / 0.28).min(1.0);
        self.solid = (self.solid + if self.model { dt / 0.35 } else { 0.0 }).min(1.0);
        let on = |h: Hit, v: Option<Hit>| (v == Some(h)) as u8 as f32;
        for (g, to) in self.glow.iter_mut().zip([on(Hit::Button, self.hover), on(Hit::Close, self.hover), on(Hit::Button, self.down)]) {
            *g = approach(*g, to, 22.0, dt);
        }
        // everything that slides moves with the display, the model at 60 pictures a second
        if !self.sliding() && t - self.drawn < 1.0 / 64.0 {
            return false;
        }
        self.drawn = t;
        true
    }
}

// ------------------------------------------------------------------ the window
pub struct PodsCard {
    /// made when it is needed for the first time
    win: Option<Win>,
    card: Option<Card>,
    hits: Hits<Hit>,
    fx: Option<Model>,
    /// a thread compiles the shader; true when it has finished
    baking: Option<Arc<AtomicBool>>,
    /// the driver has met these shaders before (buds, headsets)
    known: [bool; 2],
    mon: Option<Mon>,
    /// the line it stands on, in pixels: where it is, where it goes
    floor: (f32, f32),
}

struct Model {
    fx: Effect,
    over: bool,
    /// made at
    at: f64,
}
/// `warm` has put both shaders on the disk.
static WARM: AtomicBool = AtomicBool::new(false);

impl Default for PodsCard {
    fn default() -> Self {
        PodsCard::new()
    }
}

impl PodsCard {
    pub fn new() -> PodsCard {
        PodsCard { win: None, card: None, hits: Hits::default(), fx: None, baking: None, known: [false; 2], mon: None, floor: (0.0, 0.0) }
    }

    /// Bring it up at the bottom of display `m`, above `m.work.bottom`. For a pair that is on
    /// the card already this is an update that starts its time again.
    pub fn show(&mut self, gpu: &Gpu, m: &Mon, p: PodsInfo, t: f64) {
        if p.shape == Shape::Speaker {
            return;
        }
        let win = self.win.get_or_insert_with(|| Win::new(gpu, Style::Bar, "Headphones"));
        let old = self.card.take().filter(|_| win.shown);
        let card = match old {
            Some(mut c) if c.pods.id == p.id => {
                c.update(p, t);
                (c.until, c.gone) = (c.until.max(t + STAY), None);
                c
            }
            old => {
                let travel = height(&p) + GAP + PAD + (m.rc.bottom - m.work.bottom).max(0) as f32 / m.scale;
                let below = POINT { x: (m.rc.left + m.rc.right) / 2, y: m.rc.bottom + 8 };
                let fade = unsafe { !MonitorFromPoint(below, MONITOR_DEFAULTTONULL).is_invalid() };
                let mut c = Card::new(p, if fade { 56.0 } else { travel }, fade, t);
                if let Some(o) = old {
                    // another pair: the sheet stays where it is
                    (c.off, c.speed) = (o.off.min(c.travel), if o.gone.is_some() { 0.0 } else { o.speed });
                }
                c
            }
        };
        self.card = Some(card);
        self.mon = Some(*m);
        self.floor = (m.work.bottom as f32, m.work.bottom as f32);
        self.place(gpu);
        if let Some(w) = &mut self.win {
            w.dirty = true;
            if !w.shown {
                w.show(true);
            }
            w.raise();
        }
    }

    /// The Dock came up or went away under the card: it stands on this line (pixels) now.
    pub fn stand_on(&mut self, y: i32) {
        self.floor.1 = y as f32;
    }

    /// News of a pair. Of no use while another one is on the card, or none.
    pub fn update(&mut self, p: PodsInfo, t: f64) {
        if let Some(c) = self.card.as_mut().filter(|c| c.pods.id == p.id) {
            c.update(p, t);
        }
    }
    /// The click on "Connect" led nowhere.
    pub fn failed(&mut self, id: GUID, t: f64) {
        if let Some(c) = self.card.as_mut().filter(|c| c.pods.id == id) {
            c.failed(t);
        }
    }

    /// At once: a game takes the display, the session is locked, the feature is switched off.
    pub fn hide(&mut self) {
        self.card = None;
        self.fx = None;
        self.baking = None;
        self.hits.clear();
        if let Some(w) = &mut self.win {
            w.show(false);
        }
        // its buffers go with the next `paint`
    }

    /// Is it up? Then call `tick` and `paint` for every frame.
    pub fn animating(&self) -> bool {
        self.card.is_some()
    }
    /// The pair on the card.
    pub fn shows(&self) -> Option<GUID> {
        self.card.as_ref().map(|c| c.pods.id)
    }
    pub fn is(&self, h: HWND) -> bool {
        self.win.as_ref().is_some_and(|w| w.hwnd == h)
    }

    pub fn tick(&mut self, t: f64) {
        let Some(c) = &mut self.card else { return };
        let due = c.step(t);
        if c.away() {
            self.hide();
            return;
        }
        if due {
            let d = self.floor.1 - self.floor.0;
            self.floor.0 = if d.abs() < 0.5 { self.floor.1 } else { self.floor.0 + d * 0.22 };
            if let Some(w) = &mut self.win {
                w.dirty = true;
            }
        }
    }

    pub fn event(&mut self, ev: &Ev, t: f64) -> Option<CardAct> {
        let h = match *ev {
            Ev::Move(h, ..) | Ev::Leave(h) | Ev::Down(h, ..) | Ev::Up(h, ..) => h,
            _ => return None,
        };
        if !self.is(h) {
            return None;
        }
        let c = self.card.as_mut()?;
        let r = R::new(PAD, PAD, WIDTH, height(&c.pods));
        c.event(ev, r, &self.hits, t)
    }

    fn place(&mut self, gpu: &Gpu) {
        let (Some(w), Some(c), Some(m)) = (&mut self.win, &self.card, &self.mon) else { return };
        let (wd, hd) = (WIDTH + PAD * 2.0, height(&c.pods) + PAD * 2.0);
        let x = (m.rc.left + m.rc.right) / 2 - (wd * m.scale / 2.0).round() as i32;
        let y = self.floor.0 + (c.off - GAP + PAD - hd) * m.scale;
        w.place(gpu, x, y.round() as i32, wd, hd, m.scale);
    }

    /// The model's shader: from the disk, or from a thread that compiles it.
    fn bake(&mut self, gpu: &Gpu) {
        let Some(c) = &mut self.card else { return };
        let over = over_ear(c.pods.shape);
        if self.fx.as_ref().is_some_and(|m| m.over != over) {
            self.fx = None;
        }
        if self.fx.is_none() && self.baking.as_ref().is_none_or(|b| b.load(Ordering::Acquire)) {
            let src = source(over);
            self.fx = gpu.effect_cached(&src).map(|fx| Model { fx, over, at: c.last });
            if self.fx.is_none() && self.baking.is_none() {
                let done = Arc::new(AtomicBool::new(false));
                self.baking = Some(done.clone());
                std::thread::spawn(move || {
                    quiet();
                    crate::gfx::warm_effect(&src);
                    done.store(true, Ordering::Release);
                });
            }
        }
        if let Some(m) = self.fx.as_ref().filter(|m| self.known[over as usize] || c.last - m.at > SETTLES) {
            self.known[m.over as usize] = true;
            if !c.model {
                c.model = true;
                // from the first picture on there is nothing to fade from
                if c.last - c.born < 0.05 {
                    c.solid = 1.0;
                }
            }
        }
    }

    /// Nothing is up. The window's buffers, two pictures of its size, go back; and once `warm`
    /// has done its part, the driver gets to know both shaders, one after the other.
    fn rest(&mut self, gpu: &Gpu) {
        if let Some(w) = self.win.as_mut().filter(|w| w.w > 8) {
            w.place(gpu, 0, 0, 8.0, 8.0, 1.0);
            w.dirty = false;
        }
        if let Some(m) = &self.fx {
            if crate::util::now() - m.at > SETTLES {
                self.known[m.over as usize] = true;
                self.fx = None;
            }
        } else if self.known != [true; 2] && WARM.load(Ordering::Acquire) {
            let over = self.known[0];
            self.fx = gpu.effect_cached(&source(over)).map(|fx| Model { fx, over, at: crate::util::now() });
            // nothing on the disk: no use in asking again and again
            self.known[over as usize] = self.fx.is_none();
        }
    }

    /// True when it drew something. Call it every time round, also while nothing is up: it
    /// gives the memory back.
    pub fn paint(&mut self, gpu: &Gpu, st: &State) -> bool {
        self.draw(gpu, st.dark, st.liquid_glass)
    }
    fn draw(&mut self, gpu: &Gpu, dark: bool, liquid: bool) -> bool {
        if self.card.is_none() {
            self.rest(gpu);
            return false;
        }
        if !self.win.as_ref().is_some_and(|w| w.shown && w.dirty) {
            return false;
        }
        self.bake(gpu);
        self.place(gpu);
        let (Some(w), Some(c)) = (&mut self.win, &self.card) else { return false };
        let (hits, fx) = (&mut self.hits, self.fx.as_ref().map(|m| &m.fx));
        w.draw(gpu, dark, &mut |p| {
            hits.clear();
            sheet(p, PAD, PAD, c, fx, liquid, hits);
        });
        true
    }
}

fn quiet() {
    use windows::Win32::System::Threading::*;
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
}

/// Compile both models ahead of time, on a quiet thread: about two seconds the first time after an
/// update, nothing later.
pub fn warm() {
    quiet();
    for over in [false, true] {
        crate::gfx::warm_effect(&source(over));
    }
    WARM.store(true, Ordering::Release);
}

// ------------------------------------------------------------------ drawing
/// The battery of the Mac: a green filling and a bolt while it charges, red when it is low.
pub(crate) fn battery(p: &mut Paint, x: f32, cy: f32, v: u8, charging: bool, fg: C) {
    let r = R::new(x, cy - 6.5, 25.0, 13.0);
    p.rrect_stroke(r.inset(0.5), 4.0, 1.0, fg.alpha(0.38));
    p.rrect(R::new(r.r() + 1.1, cy - 2.2, 1.5, 4.4), 0.75, fg.alpha(0.42));
    let room = r.inset(2.0);
    let col = if charging {
        C::hex(if p.dark { "#30d158" } else { "#34c759" })
    } else if v <= 20 {
        C::hex(if p.dark { "#ff453a" } else { "#ff3b30" })
    } else {
        fg
    };
    p.rrect(R::new(room.x, room.y, (room.w * v as f32 / 100.0).max(2.6), room.h), 2.3, col);
    if charging {
        // cut out of the filling, so that it can be read at any level
        let b = R::new(r.cx() - 6.0, cy - 8.0, 12.0, 16.0);
        p.svg(BOLT_EDGE, b, if p.dark { C::hex("#2c2c30") } else { C::hex("#ececef") });
        p.svg(BOLT, b, if p.dark { C::white(1.0) } else { C::hex("#1d1d1f") });
    }
}
const BOLT: &str = r#"<svg viewBox="0 0 12 16"><path fill="currentColor" d="M7.1 1.6 2.5 8.7c-.14.22.02.5.28.5h2.5l-.85 4.9c-.07.36.4.57.62.27l4.55-7c.15-.22-.01-.52-.28-.52H6.9l.82-4.95c.06-.37-.41-.59-.62-.3z"/></svg>"#;
const BOLT_EDGE: &str = r#"<svg viewBox="0 0 12 16"><path fill="currentColor" stroke="currentColor" stroke-width="2.2" stroke-linejoin="round" d="M7.1 1.6 2.5 8.7c-.14.22.02.5.28.5h2.5l-.85 4.9c-.07.36.4.57.62.27l4.55-7c.15-.22-.01-.52-.28-.52H6.9l.82-4.95c.06-.37-.41-.59-.62-.3z"/></svg>"#;

/// A level with its battery beside it, the two together centred on `cx`.
fn level(p: &mut Paint, cx: f32, cy: f32, c: Cell, size: f32, a: f32) {
    let th = Theme { dark: p.dark };
    let Some(v) = c.pct else {
        // nobody has said: no battery that looks empty
        p.text_in("\u{2013}", R::new(cx - 20.0, cy - 10.0, 40.0, 20.0), size, 600, th.text2().alpha(a), Align::Center);
        return;
    };
    let text = format!("{v}%");
    let w = p.gpu.measure(&text, size, 600).0;
    let x = cx - (w + 6.0 + 27.6) / 2.0;
    p.text_in(&text, R::new(x, cy - 10.0, w + 4.0, 20.0), size, 600, th.text().alpha(a), Align::Left);
    let old = p.alpha;
    p.alpha = old * a;
    battery(p, x + w + 6.0, cy, v, c.charging, th.text());
    p.alpha = old;
}

/// The flat stand-in while the model's shader is compiled: the same things at the same places.
fn flat(p: &mut Paint, r: R, c: &Card) {
    let art = match c.pods.shape {
        Shape::Max | Shape::Headphones => FLAT_OVER,
        Shape::Long => FLAT_LONG,
        Shape::Buds => FLAT_BUDS,
        _ => FLAT_PODS,
    };
    p.svg(art, r, Theme { dark: p.dark }.text().alpha(0.86 * (1.0 - c.solid)));
}
const FLAT_PODS: &str = r#"<svg viewBox="0 0 320 176"><g fill="currentColor"><path opacity=".55" d="M103 76c0-19 11-31 30-31h54c19 0 30 12 30 31 0 2-1 3-3 3H106c-2 0-3-1-3-3z"/><path d="M103 83h114c1.700 0 3 1.300 3 3v12c0 29-19 46-47 46h-26c-28 0-47-17-47-46V86c0-1.700 1.300-3 3-3z"/><path d="M53 45c13 0 22 9 22 21 0 3-.5 6-1.500 8v43c0 4-3 6.500-6.500 6.500s-6.500-2.500-6.500-6.500V87c-2.500.7-5 1-7.500 1-12 0-22-9-22-22s10-21 22-21z"/><path d="M267 45c-13 0-22 9-22 21 0 3 .5 6 1.500 8v43c0 4 3 6.500 6.500 6.500s6.500-2.500 6.500-6.500V87c2.500.7 5 1 7.500 1 12 0 22-9 22-22s-10-21-22-21z"/></g></svg>"#;
const FLAT_LONG: &str = r#"<svg viewBox="0 0 320 176"><g fill="currentColor"><path opacity=".55" d="M118 66c0-20 11-32 28-32h28c17 0 28 12 28 32 0 2-1 3-3 3h-78c-2 0-3-1-3-3z"/><path d="M118 73h84c1.700 0 3 1.300 3 3v24c0 28-15 44-37 44h-16c-22 0-37-16-37-44V76c0-1.700 1.300-3 3-3z"/><path d="M52 26c12 0 21 8 21 20 0 3-.5 6-1.500 8v66c0 4-2.500 6-6 6s-6-2-6-6V65c-2.500.7-5 1-7.500 1-11 0-20-8-20-20s9-20 20-20z"/><path d="M268 26c-12 0-21 8-21 20 0 3 .5 6 1.500 8v66c0 4 2.500 6 6 6s6-2 6-6V65c2.500.7 5 1 7.500 1 11 0 20-8 20-20s-9-20-20-20z"/></g></svg>"#;
const FLAT_BUDS: &str = r#"<svg viewBox="0 0 320 176"><g fill="currentColor"><path opacity=".55" d="M104 78c0-19 11-31 30-31h52c19 0 30 12 30 31 0 2-1 3-3 3H107c-2 0-3-1-3-3z"/><path d="M104 85h112c1.700 0 3 1.300 3 3v11c0 29-19 45-47 45h-24c-28 0-47-16-47-45V88c0-1.700 1.300-3 3-3z"/><path d="M57 46c13 0 22 9 22 22s-9 22-22 22c-5 0-9-1-13-4-2 2-5 3-8 3-8 0-13-8-13-18s5-18 13-18c2 0 4 .5 6 1.500 4-5 9-8.500 15-8.500z"/><path d="M263 46c-13 0-22 9-22 22s9 22 22 22c5 0 9-1 13-4 2 2 5 3 8 3 8 0 13-8 13-18s-5-18-13-18c-2 0-4 .5-6 1.500-4-5-9-8.500-15-8.500z"/></g></svg>"#;
const FLAT_OVER: &str = r#"<svg viewBox="0 0 320 176"><g fill="currentColor"><path d="M160 14c33 0 57 26 57 60v10h-9V74c0-29-20-51-48-51s-48 22-48 51v10h-9V74c0-34 24-60 57-60z"/><rect x="90" y="80" width="25" height="74" rx="12"/><rect x="205" y="80" width="25" height="74" rx="12"/><rect opacity=".5" x="118" y="84" width="15" height="66" rx="7.500"/><rect opacity=".5" x="187" y="84" width="15" height="66" rx="7.500"/></g></svg>"#;

fn words(l: Link) -> &'static str {
    match l {
        Link::Offer => "Connect",
        Link::Busy => "Connecting\u{2026}",
        Link::Done => "Connected",
        Link::Failed => "Could not connect. Try again",
    }
}

fn button(p: &mut Paint, r: R, c: &Card) {
    let th = Theme { dark: p.dark };
    let loud = |l: Link| matches!(l, Link::Offer | Link::Failed);
    let k = smooth(c.words);
    // the blue goes when there is nothing left to click
    let blue = lerp(loud(c.was) as u8 as f32, loud(c.link) as u8 as f32, k);
    let r = r.inset(0.6 * c.glow[2]);
    p.rrect(r, r.h / 2.0, if p.dark { C::white(0.11) } else { C::black(0.065) });
    if blue > 0.004 {
        let base = if p.dark { ACCENT } else { C::hex("#007aff") };
        let col = base.mix(C::white(1.0), 0.10 * c.glow[0]).mix(C::black(1.0), 0.14 * c.glow[2]);
        p.rrect(r, r.h / 2.0, col.alpha(blue));
    }
    // the old words leave before the new ones come
    for (l, a) in [(c.was, 1.0 - k * 2.0), (c.link, k * 2.0 - 1.0)] {
        if a <= 0.004 {
            continue;
        }
        let s = words(l);
        let mark = match l {
            Link::Busy => 22.0,
            Link::Done => 21.0,
            _ => 0.0,
        };
        let w = p.gpu.measure(s, 14.5, 600).0;
        let x = r.cx() - (w + mark) / 2.0;
        let col = if loud(l) { C::white(1.0) } else if l == Link::Busy { th.text2() } else { th.text() };
        p.text_in(s, R::new(x + mark, r.y, w + 6.0, r.h), 14.5, 600, col.alpha(a), Align::Left);
        let (mx, my) = (x + 7.5, r.cy());
        match l {
            Link::Busy => {
                let t = (c.last - c.asked) as f32;
                for i in 0..8 {
                    // the spoke at the front is the clearest, its tail fades
                    let age = (t * 1.1 - i as f32 / 8.0).rem_euclid(1.0);
                    let (s, o) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                    p.line(mx + s * 3.6, my - o * 3.6, mx + s * 6.7, my - o * 6.7, 1.7, th.text().alpha(a * (0.18 + 0.72 * (1.0 - age).powi(2))));
                }
            }
            Link::Done => p.svg(CHECK, R::new(mx - 8.0, my - 8.0, 16.0, 16.0), C::hex(if p.dark { "#30d158" } else { "#28a745" }).alpha(a)),
            _ => {}
        }
    }
}
const CHECK: &str = r#"<svg viewBox="0 0 16 16"><path fill="none" stroke="currentColor" stroke-width="2.100" stroke-linecap="round" stroke-linejoin="round" d="M2.800 8.600 6.400 12.200 13.200 4.200"/></svg>"#;

fn sheet(p: &mut Paint, x: f32, y: f32, c: &Card, fx: Option<&Effect>, liquid: bool, hits: &mut Hits<Hit>) {
    let th = Theme { dark: p.dark };
    let pods = &c.pods;
    let r = R::new(x, y, WIDTH, height(pods));
    let old = p.alpha;
    if c.fade {
        p.alpha = old * smooth((1.0 - c.off / c.travel).clamp(0.0, 1.0));
    }
    let all = p.alpha;
    p.glass(r, &Glass { radius: RADIUS, band: 14.0, disp: if liquid { 24.0 } else { 0.0 }, frost: if liquid { 0.65 } else { 0.92 }, tint: th.menu_tint(), rim: 1.0, shadow: 0.30, shadow_blur: 20.0, shadow_y: 8.0, opacity: 1.0, pointer: None });
    p.rrect_stroke(r.inset(0.25), RADIUS, 0.5, if p.dark { C::white(0.18) } else { C::black(0.12) });
    let view = R::new(r.cx() - VIEW.0 / 2.0, r.y + head(pods), VIEW.0, VIEW.1);
    let t = (c.last - c.born) as f32;
    if let Some(fx) = fx.filter(|_| c.solid > 0.004) {
        p.alpha = all * smooth(c.solid);
        p.effect(view, fx, &scene(pods, t, c.stage, c.seen), None);
        p.alpha = all;
    }
    if c.solid < 0.996 {
        flat(p, view, c);
    }
    p.text_in(&pods.name, R::new(r.x + 50.0, r.y + 17.0, r.w - 100.0, 26.0), 19.0, 650, th.text(), Align::Center);
    let sub = about(pods).model;
    if !sub.is_empty() {
        p.text_in(sub, R::new(r.x + 30.0, r.y + 41.0, r.w - 60.0, 18.0), 12.5, 500, th.text2(), Align::Center);
    }
    // the cross
    let (x, y) = (r.r() - EDGE - 13.0, r.y + EDGE + 13.0);
    p.circle(x, y, 13.0, if p.dark { C::white(0.13 + 0.10 * c.glow[1]) } else { C::black(0.07 + 0.07 * c.glow[1]) });
    let g = th.text().alpha(0.62 + 0.3 * c.glow[1]);
    p.line(x - 4.1, y - 4.1, x + 4.1, y + 4.1, 1.8, g);
    p.line(x + 4.1, y - 4.1, x - 4.1, y + 4.1, 1.8, g);
    hits.add(R::new(x - 18.0, y - 18.0, 36.0, 36.0), Hit::Close);
    // batteries: one for the whole headset, or one under each part
    if has_line(pods) {
        let cy = view.b() + 15.0;
        if pods.one.pct.is_some() {
            level(p, r.cx(), cy + 7.0, pods.one, 16.0, 1.0);
        } else {
            // the numbers of the buds come with the buds
            let there = part(c.stage, 0.62, 1.0);
            for (i, (cell, name)) in [(pods.left, "Left"), (pods.case, "Case"), (pods.right, "Right")].into_iter().enumerate() {
                let cx = view.x + view.w * [1.0 / 6.0, 0.5, 5.0 / 6.0][i];
                let a = if i == 1 { 1.0 } else { there };
                if a > 0.004 {
                    let y = cy + (1.0 - a) * 5.0;
                    level(p, cx, y, cell, 14.5, a);
                    p.text_in(name, R::new(cx - 40.0, y + 11.0, 80.0, 14.0), 11.0, 500, th.text2().alpha(a), Align::Center);
                }
            }
        }
    }
    let b = R::new(r.x + EDGE, r.b() - EDGE - BUTTON, r.w - EDGE * 2.0, BUTTON);
    let tip = hint(pods);
    if !tip.is_empty() {
        p.text_in(&tip, R::new(r.x + 12.0, b.y - 27.0, r.w - 24.0, 18.0), 11.5, 500, th.text2(), Align::Center);
    }
    button(p, b, c);
    if matches!(c.link, Link::Offer | Link::Failed) {
        hits.add(b, Hit::Button);
    }
    p.alpha = old;
}

// ------------------------------------------------------------------ previews
pub(crate) fn sample(shape: Shape) -> PodsInfo {
    let cell = |v: u8, charging: bool| Cell { pct: Some(v), charging };
    let (name, model, colour) = match shape {
        Shape::Long => ("AirPods", 0x200f, 0),
        Shape::Short => ("AirPods 4", 0x2019, 0),
        Shape::Tips => ("AirPods Pro", 0x200e, 0),
        Shape::Max => ("AirPods Max", 0x200a, 6),
        Shape::Buds => ("Wireless Buds", 0, 0),
        Shape::Headphones => ("Studio Headphones", 0, 0),
        Shape::Speaker => ("Speaker", 0, 0),
    };
    let mut p = PodsInfo { id: GUID::from_u128(7), name: name.into(), model, shape, colour, lid: Some(true), near: true, ..Default::default() };
    if over_ear(shape) {
        p.one = cell(70, false);
    } else {
        (p.left, p.right, p.case) = (cell(100, true), cell(90, true), cell(60, false));
    }
    p
}

/// `--airpods-preview <dir>`: every model, light and dark, from the first moments to the last,
/// and everything the card can say.
pub fn cli(args: &[String]) -> bool {
    let Some(i) = args.iter().position(|a| a == "--airpods-preview") else { return dev(args) };
    let dir = std::path::PathBuf::from(args.get(i + 1).map(String::as_str).unwrap_or("."));
    let _ = std::fs::create_dir_all(&dir);
    if let Err(e) = Gpu::new().and_then(|g| preview(&g, &dir, args.get(i + 2).map(String::as_str).unwrap_or(""))) {
        println!("preview: {e}");
    }
    true
}

/// Runs a card at 60 pictures a second up to `to`.
fn run(c: &mut Card, to: f64) {
    while c.last < to {
        c.step(c.last + 1.0 / 60.0);
    }
}

fn preview(gpu: &Gpu, dir: &std::path::Path, only: &str) -> Result<()> {
    let (cw, ch) = (WIDTH + 28.0, height(&sample(Shape::Tips)) + 28.0);
    let kinds = [("pro", Shape::Tips), ("short", Shape::Short), ("long", Shape::Long), ("max", Shape::Max), ("buds", Shape::Buds), ("headphones", Shape::Headphones)];
    let fx = [gpu.effect(&source(false))?, gpu.effect(&source(true))?];
    let look = |s: Shape| Some(&fx[over_ear(s) as usize]);
    for dark in [true, false] {
        let theme = if dark { "dark" } else { "light" };
        for (key, shape) in kinds {
            if !only.is_empty() && only != key {
                continue;
            }
            let shots: Vec<Card> = [0.55, 0.95, 1.30, 1.55, 2.6, 5.4]
                .into_iter()
                .map(|at| {
                    let mut c = Card::new(sample(shape), 380.0, false, 0.0);
                    (c.model, c.solid) = (true, 1.0);
                    run(&mut c, at);
                    c
                })
                .collect();
            hud::sheet(gpu, &dir.join(format!("card-{key}-{theme}.png")), cw * 3.0, ch * 2.0, 1.5, dark, &mut |p| {
                for (i, c) in shots.iter().enumerate() {
                    sheet(p, 14.0 + (i % 3) as f32 * cw, 12.0 + (i / 3) as f32 * ch + c.off, c, look(shape), true, &mut Hits::default());
                }
            })?;
        }
        if !only.is_empty() && only != "states" {
            continue;
        }
        let mut cards: Vec<(Card, bool)> = vec![];
        let mut add = |p: PodsInfo, model: bool, at: f64, f: &dyn Fn(&mut Card)| {
            let mut c = Card::new(p, 380.0, false, 0.0);
            (c.model, c.solid) = (model, model as u8 as f32);
            run(&mut c, at);
            f(&mut c);
            run(&mut c, at + 0.9);
            cards.push((c, model));
        };
        let pro = sample(Shape::Tips);
        let cell = |v: u8| Cell { pct: Some(v), charging: false };
        // the pointer on the button; waiting; done; no answer
        add(pro.clone(), true, 2.4, &|c| c.hover = Some(Hit::Button));
        add(pro.clone(), true, 2.4, &|c| (c.link, c.was, c.asked) = (Link::Busy, Link::Offer, 2.4));
        add(PodsInfo { left: cell(80), right: cell(80), connected: true, ..pro.clone() }, true, 2.4, &|_| {});
        add(pro.clone(), true, 2.4, &|c| (c.link, c.was, c.hover) = (Link::Failed, Link::Busy, Some(Hit::Close)));
        // one bud is somewhere else; nearly empty and a long name; a pair that says nothing; no model yet
        add(PodsInfo { left: Cell::default(), ..pro.clone() }, true, 2.4, &|_| {});
        add(PodsInfo { left: cell(10), right: cell(20), case: Cell { pct: Some(30), charging: true }, name: "Somebody\u{2019}s AirPods Pro with a long name".into(), ..pro.clone() }, true, 2.4, &|_| {});
        add(PodsInfo { connected: true, left: Cell::default(), right: Cell::default(), case: Cell::default(), ..sample(Shape::Buds) }, true, 2.4, &|_| {});
        add(pro.clone(), false, 2.4, &|_| {});
        hud::sheet(gpu, &dir.join(format!("card-states-{theme}.png")), cw * 4.0, ch * 2.0, 1.25, dark, &mut |p| {
            for (i, (c, model)) in cards.iter().enumerate() {
                sheet(p, 14.0 + (i % 4) as f32 * cw, 12.0 + (i / 4) as f32 * ch, c, look(c.pods.shape).filter(|_| *model), true, &mut Hits::default());
            }
        })?;
    }
    if only.is_empty() || only == "display" {
        for dark in [true, false] {
            // where it stands: over the Dock, in the middle of the main display
            let name = format!("card-display-{}.png", if dark { "dark" } else { "light" });
            let mut c = Card::new(sample(Shape::Tips), 380.0, false, 0.0);
            (c.model, c.solid) = (true, 1.0);
            run(&mut c, 2.7);
            hud::sheet(gpu, &dir.join(name), 1280.0, 720.0, 1.5, dark, &mut |p| {
                let th = Theme { dark: p.dark };
                p.glass(R::new(-20.0, -20.0, 1320.0, 48.0), &Glass { tint: th.menu_tint(), frost: 0.8, shadow: 0.0, ..Glass::new(0.0) });
                let dock = R::new(400.0, 720.0 - 6.0 - 62.0, 480.0, 62.0);
                p.glass(dock, &Glass { tint: th.menu_tint(), frost: 0.5, shadow: 0.2, ..Glass::new(20.0) });
                for i in 0..9 {
                    generic_icon(p, R::new(dock.x + 8.0 + i as f32 * 52.0, dock.y + 7.0, 48.0, 48.0), ["Finder", "Mail", "Music", "Notes", "Photos", "Maps", "Books", "Clock", "Settings"][i]);
                }
                sheet(p, 640.0 - WIDTH / 2.0, dock.y - GAP - height(&c.pods), &c, look(Shape::Tips), true, &mut Hits::default());
            })?;
        }
    }
    println!("written to {}", dir.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn come(p: PodsInfo) -> Card {
        let mut c = Card::new(p, 380.0, false, 100.0);
        c.model = true;
        c
    }
    fn to(c: &mut Card, t: f64) {
        run(c, 100.0 + t);
    }
    fn hits() -> Hits<Hit> {
        let mut h = Hits::default();
        h.add(R::new(300.0, 40.0, 36.0, 36.0), Hit::Close);
        h.add(R::new(46.0, 300.0, 316.0, 36.0), Hit::Button);
        h
    }
    const CARD: R = R::new(PAD, PAD, WIDTH, 334.0);
    fn mouse(c: &mut Card, ev: fn(HWND, f32, f32) -> Ev, x: f32, y: f32) -> Option<CardAct> {
        c.event(&ev(HWND::default(), x, y), CARD, &hits(), c.last)
    }

    #[test]
    fn comes_opens_and_leaves() {
        let mut c = come(sample(Shape::Tips));
        assert_eq!((c.off, c.stage), (380.0, 0.0));
        to(&mut c, 0.2);
        assert!(c.off < 200.0 && c.stage == 0.0, "shut while it comes: {}", c.off);
        to(&mut c, 0.6);
        assert!(c.off.abs() < 8.0 && c.stage > 0.1, "{} {}", c.off, c.stage);
        to(&mut c, 2.1);
        assert_eq!((c.off, c.stage), (0.0, 1.0));
        to(&mut c, 7.95);
        assert!(c.gone.is_none());
        to(&mut c, 8.1);
        assert!(c.gone.is_some() && !c.away());
        to(&mut c, 8.6);
        assert!(c.away(), "{}", c.off);
    }

    #[test]
    fn stays_under_the_pointer() {
        let mut c = come(sample(Shape::Tips));
        to(&mut c, 7.0);
        mouse(&mut c, Ev::Move, 200.0, 200.0);
        to(&mut c, 30.0);
        assert!(c.gone.is_none());
        // into the shadow around it: no longer on the card
        mouse(&mut c, Ev::Move, 5.0, 5.0);
        to(&mut c, 31.8);
        assert!(c.gone.is_none());
        to(&mut c, 32.2);
        assert!(c.gone.is_some());
        // a pointer left lying on it does not keep it for ever
        let mut c = come(sample(Shape::Tips));
        to(&mut c, 1.0);
        mouse(&mut c, Ev::Move, 200.0, 200.0);
        to(&mut c, 60.0);
        assert!(c.gone.is_none());
        to(&mut c, 64.0);
        assert!(c.away());
    }

    #[test]
    fn connects_with_one_click() {
        let down = |h, x, y| Ev::Down(h, x, y, 0);
        let up = |h, x, y| Ev::Up(h, x, y, 0);
        let mut c = come(sample(Shape::Tips));
        to(&mut c, 3.0);
        // pressed on the button, let go elsewhere: nothing
        assert_eq!(mouse(&mut c, down, 200.0, 310.0), None);
        assert_eq!(mouse(&mut c, up, 200.0, 200.0), None);
        assert_eq!(c.link, Link::Offer);
        mouse(&mut c, down, 200.0, 310.0);
        assert_eq!(mouse(&mut c, up, 210.0, 312.0), Some(CardAct::Connect(c.pods.id)));
        assert_eq!(c.link, Link::Busy);
        // no second time while it waits
        mouse(&mut c, down, 200.0, 310.0);
        assert_eq!(mouse(&mut c, up, 200.0, 310.0), None);
        to(&mut c, 10.0);
        assert!(c.gone.is_none(), "it waits for the answer");
        let p = PodsInfo { connected: true, ..c.pods.clone() };
        c.update(p, c.last);
        assert_eq!(c.link, Link::Done);
        to(&mut c, 12.9);
        assert!(c.gone.is_none());
        to(&mut c, 13.2);
        assert!(c.gone.is_some());

        // no answer at all: it says so and can be clicked again
        let mut c = come(sample(Shape::Tips));
        to(&mut c, 1.0);
        mouse(&mut c, down, 200.0, 310.0);
        mouse(&mut c, up, 200.0, 310.0);
        to(&mut c, 16.2);
        assert_eq!((c.link, c.gone), (Link::Failed, None));
        mouse(&mut c, down, 200.0, 310.0);
        assert!(mouse(&mut c, up, 200.0, 310.0).is_some());
        c.failed(c.last);
        assert_eq!(c.link, Link::Failed);
        // the cross
        mouse(&mut c, down, 310.0, 50.0);
        assert_eq!(mouse(&mut c, up, 310.0, 50.0), None);
        assert!(c.gone.is_some());
        mouse(&mut c, down, 200.0, 310.0);
        assert_eq!(mouse(&mut c, up, 200.0, 310.0), None, "on its way out it does not listen");
    }

    #[test]
    fn follows_the_lid() {
        let mut c = come(sample(Shape::Tips));
        to(&mut c, 3.0);
        c.update(PodsInfo { lid: Some(false), ..sample(Shape::Tips) }, c.last);
        to(&mut c, 3.5);
        assert!(c.stage > 0.4 && c.stage < 0.6 && c.gone.is_none());
        to(&mut c, 4.4);
        assert!(c.stage == 0.0 && c.gone.is_some());
        // opened again while it leaves
        c.update(sample(Shape::Tips), c.last);
        to(&mut c, 7.0);
        assert!(c.stage == 1.0 && c.off == 0.0 && c.gone.is_none());
        // buds in the ears: nobody can say anything about the lid
        c.update(PodsInfo { lid: None, ..sample(Shape::Tips) }, c.last);
        to(&mut c, 9.0);
        assert!(c.stage == 1.0 && c.gone.is_none());
        // one put back, and shut
        c.update(PodsInfo { lid: Some(false), ..sample(Shape::Tips) }, c.last);
        to(&mut c, 10.5);
        assert!(c.stage == 0.0 && c.gone.is_some());
        // connected from the menu while the buds lie in the shut case
        let mut c = come(PodsInfo { lid: Some(false), connected: true, ..sample(Shape::Tips) });
        to(&mut c, 4.0);
        assert_eq!((c.stage, c.link), (0.0, Link::Done));
    }

    /// The real window, on a desktop nobody sees: it takes neither the focus nor more room than
    /// it needs, hears a click, and gives everything back.
    #[test]
    fn the_window() {
        use windows::Win32::System::StationsAndDesktops::*;
        unsafe {
            let desk = CreateDesktopW(w!("MacDesktopPodsTest"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None).unwrap();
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
            let m = Mon { rc, work: RECT { bottom: 1340, ..rc }, primary: true, scale: 1.25 };
            let mut c = PodsCard::new();
            let mut t = 50.0;
            let mut worst = [0.0f64; 2];
            let mut run = |c: &mut PodsCard, t: &mut f64, secs: f64| {
                let to = *t + secs;
                let mut drawn = 0;
                while *t < to {
                    *t += 1.0 / 60.0;
                    c.tick(*t);
                    let t0 = std::time::Instant::now();
                    drawn += c.draw(&gpu, true, true) as u32;
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    let k = (*t > 50.2) as usize;
                    worst[k] = worst[k].max(ms);
                }
                drawn
            };
            assert!(c.shows().is_none() && run(&mut c, &mut t, 0.1) == 0);
            c.show(&gpu, &m, sample(Shape::Tips), t);
            let h = c.win.as_ref().unwrap().hwnd;
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            for (bit, on) in [(WS_EX_NOACTIVATE, true), (WS_EX_TOPMOST, true), (WS_EX_TOOLWINDOW, true), (WS_EX_TRANSPARENT, false)] {
                assert_eq!(ex & bit.0 != 0, on, "{ex:x}");
            }
            assert_eq!(SendMessageW(h, WM_MOUSEACTIVATE, Some(WPARAM(0)), Some(LPARAM(0))).0, MA_NOACTIVATE as isize);
            assert!(run(&mut c, &mut t, 0.2) > 8);
            // the shader comes from the disk or from the thread; the flat drawing until then
            assert_eq!(c.card.as_ref().map(|c| c.solid), Some(0.0));
            for _ in 0..600 {
                if c.fx.is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
                run(&mut c, &mut t, 0.01);
            }
            // time runs faster in here than for the driver
            std::thread::sleep(std::time::Duration::from_millis(400));
            run(&mut c, &mut t, 1.0);
            assert_eq!(c.card.as_ref().map(|c| c.solid), Some(1.0), "the model never came");
            run(&mut c, &mut t, 2.0);
            assert!(IsWindowVisible(h).as_bool() && GetFocus() == plain);
            let mut r = RECT::default();
            GetWindowRect(h, &mut r).unwrap();
            let card_low = r.bottom as f32 - PAD * 1.25;
            assert!((card_low - (1340.0 - GAP * 1.25)).abs() <= 1.0, "{card_low}");
            assert_eq!((r.left + r.right) / 2, 1280);
            // the pointer finds it, but not the room beside its window
            assert_eq!(WindowFromPoint(POINT { x: 1280, y: r.top + 100 }), h);
            assert_eq!(WindowFromPoint(POINT { x: r.left - 5, y: r.top + 100 }), plain);
            // the Dock comes up: out of its way
            c.stand_on(1300);
            run(&mut c, &mut t, 0.8);
            GetWindowRect(h, &mut r).unwrap();
            assert!((r.bottom as f32 - PAD * 1.25 - (1300.0 - GAP * 1.25)).abs() <= 1.0);
            // a click on the button, as Windows sends it
            let b = c.hits.rect_of(|h| *h == Hit::Button).unwrap();
            let at = LPARAM((((b.cy() * 1.25) as isize) << 16) | (b.cx() * 1.25) as isize);
            let _ = take_events();
            let mut act = None;
            for msg in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
                SendMessageW(h, msg, Some(WPARAM(0)), Some(at));
                for e in take_events() {
                    act = act.or(c.event(&e, t));
                }
            }
            assert_eq!(act, Some(CardAct::Connect(GUID::from_u128(7))));
            assert_eq!((GetFocus(), GetCapture()), (plain, HWND::default()));
            c.update(PodsInfo { connected: true, ..sample(Shape::Tips) }, t);
            // news of another pair does not concern it
            c.update(PodsInfo { id: GUID::from_u128(8), ..sample(Shape::Max) }, t);
            c.tick(t);
            assert_eq!(c.card.as_ref().map(|c| (c.link, c.pods.shape)), Some((Link::Done, Shape::Tips)));
            // the pointer has left it by now (Windows said so, it was never there)
            c.event(&Ev::Leave(h), t);
            run(&mut c, &mut t, 6.0);
            assert!(!c.animating() && !IsWindowVisible(h).as_bool() && GetFocus() == plain);
            assert!(c.fx.is_none() && c.win.as_ref().unwrap().w == 8, "everything is given back");
            // the driver knows it now: the model is there from the first picture
            c.show(&gpu, &m, sample(Shape::Short), t);
            run(&mut c, &mut t, 0.02);
            assert_eq!(c.card.as_ref().map(|c| c.solid), Some(1.0));
            // another pair, another model (its shader made before, as at the start of the app),
            // taken away at once
            gpu.effect(&source(true)).unwrap();
            c.show(&gpu, &m, PodsInfo { id: GUID::from_u128(9), ..sample(Shape::Max) }, t);
            run(&mut c, &mut t, 0.1);
            assert!(c.fx.as_ref().is_some_and(|m| m.over) && c.card.as_ref().is_some_and(|c| !c.model));
            c.hide();
            assert!(!IsWindowVisible(h).as_bool() && !c.animating());
            // a loudspeaker is no news for this card
            c.show(&gpu, &m, sample(Shape::Speaker), t);
            assert!(!c.animating());
            println!("longest picture: {:.1} ms at first, {:.1} ms later", worst[0], worst[1]);
            let _ = DestroyWindow(h);
            let _ = DestroyWindow(plain);
            // at the start of the app: both shaders are made once, one after the other, and dropped
            let mut c = PodsCard::new();
            c.draw(&gpu, true, true);
            assert!(c.fx.is_none(), "not before `warm`");
            std::thread::spawn(warm).join().unwrap();
            let t0 = std::time::Instant::now();
            let mut most = 0.0f64;
            while c.known != [true; 2] && t0.elapsed().as_secs() < 10 {
                let t1 = std::time::Instant::now();
                assert!(!c.draw(&gpu, true, true));
                most = most.max(t1.elapsed().as_secs_f64() * 1000.0);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert!(c.known == [true; 2] && c.fx.is_none() && c.win.is_none());
            println!("getting to know both: {:.1} s, {most:.1} ms at a time", t0.elapsed().as_secs_f32());
        }
    }

    #[test]
    fn draws_no_more_than_needed() {
        let mut c = come(sample(Shape::Max));
        to(&mut c, 2.0);
        // a display with 144 pictures a second
        let n = (0..144).filter(|_| c.step(c.last + 1.0 / 144.0)).count();
        assert!((44..=74).contains(&n), "{n}");
    }

    #[test]
    fn what_is_known() {
        let pro = sample(Shape::Tips);
        assert_eq!(here(&pro), [1.0, 1.0]);
        assert!(here(&PodsInfo { left: Cell::default(), ..pro.clone() })[0] < 0.5);
        let none = PodsInfo { left: Cell::default(), right: Cell::default(), case: Cell::default(), ..pro.clone() };
        assert_eq!((here(&none), has_line(&none)), ([1.0, 1.0], false));
        assert!(height(&none) < height(&pro));
        // white AirPods whatever the number says, black buds when nobody says anything
        assert!(tone(&PodsInfo { colour: 1, ..pro.clone() }).0[0] > 0.9);
        assert!(tone(&sample(Shape::Buds)).0[0] < 0.05);
        assert!(tone(&PodsInfo { model: 0x2011, colour: 2, ..sample(Shape::Buds) }).0[0] > 0.5);
        // the buds stand over their batteries, and nothing leaves the picture at the end
        for s in [Shape::Long, Shape::Short, Shape::Tips, Shape::Buds] {
            let v = scene(&sample(s), 3.0, 1.0, [1.0; 2]);
            let wide = v[0][1] * VIEW.0 / VIEW.1;
            assert!((v[2][0] / wide + 0.5 - 5.0 / 6.0).abs() < 0.01, "{s:?}");
            assert_eq!(v[1][0], -v[2][0]);
        }
    }
}

// ---- development
/// How long the graphics card works on `f`, in milliseconds.
fn gpu_ms(gpu: &Gpu, f: &mut dyn FnMut()) -> f32 {
    use windows::Win32::Graphics::Direct3D11::*;
    unsafe {
        let q = |k: D3D11_QUERY| -> Option<ID3D11Query> {
            let mut q = None;
            gpu.device.CreateQuery(&D3D11_QUERY_DESC { Query: k, MiscFlags: 0 }, Some(&mut q)).ok()?;
            q
        };
        let (Some(dj), Some(a), Some(b)) = (q(D3D11_QUERY_TIMESTAMP_DISJOINT), q(D3D11_QUERY_TIMESTAMP), q(D3D11_QUERY_TIMESTAMP)) else { return 0.0 };
        gpu.ctx.Begin(&dj);
        gpu.ctx.End(&a);
        f();
        gpu.ctx.End(&b);
        gpu.ctx.End(&dj);
        gpu.finish();
        let mut d = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
        let (mut ta, mut tb) = (0u64, 0u64);
        for _ in 0..200 {
            let _ = gpu.ctx.GetData(&dj, Some(&mut d as *mut _ as _), size_of_val(&d) as u32, 0);
            if d.Frequency != 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let _ = gpu.ctx.GetData(&a, Some(&mut ta as *mut _ as _), 8, 0);
        let _ = gpu.ctx.GetData(&b, Some(&mut tb as *mut _ as _), 8, 0);
        tb.saturating_sub(ta) as f32 * 1000.0 / d.Frequency.max(1) as f32
    }
}

fn dev(args: &[String]) -> bool {
    let Some(i) = args.iter().position(|a| a == "--airpods-fx") else { return false };
    let arg = |n: usize| args.get(i + n).map(String::as_str).unwrap_or("");
    // files, picture, shape, scale, times
    let src: String = arg(1).split(',').map(|f| std::fs::read_to_string(f).unwrap_or_default() + "\n").collect();
    let src = format!("#define AA {}\n{src}", arg(6).parse::<u32>().unwrap_or(4));
    let shape = match arg(3) {
        "long" => Shape::Long,
        "short" => Shape::Short,
        "buds" => Shape::Buds,
        "max" => Shape::Max,
        "over" => Shape::Headphones,
        "speaker" => Shape::Speaker,
        _ => Shape::Tips,
    };
    let scale: f32 = arg(4).parse().unwrap_or(1.0);
    let times: Vec<(f32, f32)> = arg(5).split(',').filter_map(|s| s.split_once('/')).filter_map(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).collect();
    let gpu = match Gpu::new() {
        Ok(g) => g,
        Err(e) => {
            println!("{e}");
            return true;
        }
    };
    let t0 = std::time::Instant::now();
    let fx: Effect = match gpu.effect(&src) {
        Ok(f) => f,
        Err(e) => {
            println!("shader: {e}");
            return true;
        }
    };
    println!("compiled in {:.0} ms", t0.elapsed().as_secs_f32() * 1000.0);
    let (w, h) = (320.0, 176.0);
    let mut ms = vec![];
    let rows = times.len().div_ceil(2);
    for dark in [true, false] {
        let path = format!("{}-{}.png", arg(2), if dark { "dark" } else { "light" });
        let r = hud::sheet(&gpu, std::path::Path::new(&path), (w + 16.0) * 2.0, (h + 16.0) * rows as f32, scale, dark, &mut |p| {
            for (n, (t, stage)) in times.iter().enumerate() {
                let r = R::new(8.0 + (n % 2) as f32 * (w + 16.0), 8.0 + (n / 2) as f32 * (h + 16.0), w, h);
                p.glass(r, &crate::gfx::Glass { radius: 26.0, band: 14.0, disp: 22.0, frost: 0.7, tint: Theme { dark }.menu_tint(), rim: 1.0, shadow: 0.2, shadow_blur: 10.0, shadow_y: 4.0, opacity: 1.0, pointer: None });
                let sc = scene(&sample(shape), *t, *stage, [1.0; 2]);
                ms.push(gpu_ms(p.gpu, &mut || ()));
                let g = p.gpu;
                let mut done = false;
                let v = gpu_ms(g, &mut || { if !done { p.effect(r, &fx, &sc, None); done = true; } });
                ms.push(v);
            }
        });
        if let Err(e) = r {
            println!("{e}");
        }
    }
    println!("ms: {:?}", ms.iter().skip(1).step_by(2).map(|v| (v * 100.0).round() / 100.0).collect::<Vec<_>>());
    true
}

// ------------------------------------------------------------------ shaders
const STUDIO: &str = r#"
// Centimetres; y is up, the eye looks along -z from a little above, the floor is y = 0.
// P[0] camera: height it looks at, height of the picture, pitch, time
// P[1] left part: x y z, turn    P[2] right part: x y z, turn
// P[3] case (or headset): x y z, turn
// P[4] half the case's width, height, depth, corner radius
// P[5] lid (radians), seam height, lamp, scale of the case
// P[6] stem's end, stem's radius, ear tips, scale of the buds
// P[7] how much is there: left, right, middle; roughness
// P[8] colour of the shell, -    P[9] second colour, -
#ifndef AA
#define AA 4
#endif
float2 rot(float2 p, float a) { float s = sin(a), c = cos(a); return float2(c * p.x - s * p.y, s * p.x + c * p.y); }
float smin(float a, float b, float k) { float h = max(k - abs(a - b), 0.) / k; return min(a, b) - h * h * k * .25; }
float smax(float a, float b, float k) { return -smin(-a, -b, k); }
float box2(float2 p, float2 b, float r) { float2 q = abs(p) - b + r; return min(max(q.x, q.y), 0.) + length(max(q, 0.)) - r; }
float solid(float d, float z, float h, float r) { float2 q = float2(d + r, abs(z) - h + r); return min(max(q.x, q.y), 0.) + length(max(q, 0.)) - r; }
float ell(float3 p, float3 r) { float a = length(p / r), b = length(p / (r * r)); return a * (a - 1.) / max(b, 1e-4); }
float seg3(float3 p, float3 a, float3 b) { float3 d = b - a; return length(p - a - d * saturate(dot(p - a, d) / dot(d, d))); }
float2 near(float2 a, float2 b) { return a.x < b.x ? a : b; }

struct Mat { float3 col; float spec, rough; float3 glow; };
float2 map(float3 p);           // distance, part
Mat mat(float id, float3 p, float3 n);
float there(float id);          // 0..1, for a part that is not here
float under(float2 p);          // the shadow on the table, 0..1

// ---------------------------------------------------------------- the studio
// a rectangle of light: its middle, the two half sides; how much of it a ray meets
float panel(float3 p, float3 d, float3 m, float3 u, float3 v, float soft) {
  float3 n = cross(u, v);
  float k = dot(m - p, n) / dot(d, n);
  if (k <= 0.) return 0.;
  float3 q = p + d * k - m;
  float2 e = abs(float2(dot(q, u) / dot(u, u), dot(q, v) / dot(v, v)));
  float2 w = soft * k / float2(length(u), length(v)) + .10;
  float2 a = smoothstep(1. + w, 1. - w, e);
  return a.x * a.y;
}
static const float3 KEY = float3(-7.5, 15., 10.);
float3 studio(float3 p, float3 d, float rough) {
  bool dark = uC.x > .5;
  float s = .04 + rough * .7;
  // the room: a pale ceiling, a quiet floor
  float3 c = lerp(float3(.20, .205, .22), float3(.66, .68, .72), smoothstep(-.45 - s, .65 + s, d.y));
  // what the edges mirror is behind the things: bright on a dark card, dim on a light one
  float back = smoothstep(.25, -.60, d.z) * smoothstep(-.70, .10, d.y);
  c = lerp(c, dark ? float3(.90, .94, 1.02) : float3(.26, .27, .30), back * .85);
  // the big soft box above, a tall window on the right, a narrow one in front on the left,
  // whose light wanders over the flat sides when something turns, a strip behind the top
  c += 7.0 * panel(p, d, KEY, float3(5.6, 1.2, 2.4), float3(-.6, 2.6, -3.4), rough) * float3(1., .985, .96);
  c += 2.6 * panel(p, d, float3(19., 5., 7.), float3(-1.2, 0, 3.2), float3(0, 8.5, 0), rough) * float3(.94, .97, 1.);
  c += 3.4 * panel(p, d, float3(-12., -3., 22.), float3(1.9, 0, 1.0), float3(0, 13., 0), rough) * float3(1., .99, .97);
  c += (dark ? 1.5 : .5) * smoothstep(.40, .95, d.y) * smoothstep(.15, -.5, d.z);
  return c;
}

float march(float3 o, float3 d, float t, float far, float eps, out float id) {
  id = -1.;
  float2 h = 0.;
  [loop] for (int i = 0; i < 90; i++) {
    h = map(o + d * t);
    if (h.x < eps) { id = h.y; return t; }
    t += h.x * .92;
    if (t > far) return -1.;
  }
  if (h.x < eps * 6.) { id = h.y; return t; }   // it grazes along something
  return -1.;
}
float3 normal(float3 p, float e) {
  float3 n = 0.;
  [loop] for (int i = 0; i < 4; i++) {
    float3 k = .5773 * (2. * float3(((i + 3) >> 1) & 1, (i >> 1) & 1, i & 1) - 1.);
    n += k * map(p + k * e).x;
  }
  return normalize(n);
}
// how much of a wide lamp is not hidden by something
float shade(float3 o, float3 d, float k, float far) {
  float r = 1., t = .05;
  [loop] for (int i = 0; i < 20; i++) {
    float h = map(o + d * t).x;
    r = min(r, .5 + .5 * h * k / t);
    if (r < .02) break;
    t += clamp(h * .8, .05, .55);
    if (t > far) break;
  }
  r = saturate(r);
  return r * r * (3. - 2. * r);
}
float open(float3 p, float3 n) {
  float o = 0., s = 1.;
  [loop] for (int i = 1; i <= 4; i++) {
    float h = .02 + .06 * i * i;
    o += (h - map(p + n * h).x) * s;
    s *= .55;
  }
  return saturate(1. - 1.1 * o);
}

// light to a colour for the screen: as it is, then a soft shoulder
float3 develop(float3 c) {
  float3 x = max(c, 0.);
  x = lerp(x, .74 + .26 * (1. - exp(-(x - .74) / .30)), step(.74, x));
  return pow(saturate(x), 1. / 2.2);
}

float4 look(float3 o, float3 d, float px, float edge) {
  bool dark = uC.x > .5;
  float id;
  float t = march(o, d, 30., 52., px * .35, id);
  if (t < 0.) {
    // the table is not there, only the shadow on it
    if (d.y > -.02) return 0.;
    float3 p = o + d * (-o.y / d.y);
    return float4(0, 0, 0, under(p.xz) * edge * (dark ? .62 : .30));
  }
  float3 p = o + d * t, n = normal(p, .004 + px * .4);
  Mat m = mat(id, p, n);
  float nv = saturate(-dot(n, d));
  float ao = open(p, n);
  float3 l = KEY - p;
  float near_ = 330. / dot(l, l);
  l = normalize(l);
  float sh = shade(p + n * .02, l, 6., 6.);
  // body: the big soft box, the ceiling, the light that comes back from the table
  float key = saturate((dot(n, l) + .22) / 1.22) * near_;
  float3 sky = lerp(float3(.50, .51, .54), float3(1.0, 1.01, 1.04), n.y * .5 + .5);
  float win = saturate(dot(n, normalize(float3(19., 5., 7.) - p)));
  float3 L = key * sh * float3(1., .985, .965) * .74 + sky * ao * .43 + win * ao * float3(.94, .97, 1.) * .16;
  L *= dark ? 1.06 : 1.20;                       // white has to be whiter than a white card
  float3 c = m.col * L;
  // the lacquer
  float3 r = reflect(d, n);
  float so = saturate(.35 + map(p + r * .4).x * 1.7) * saturate(.45 + map(p + r * 1.4).x * .8);
  float F = m.spec + (1. - m.spec) * pow(1. - nv, 5.) * (1. - .85 * m.rough);
  float3 env = lerp(m.col * .45 * ao, studio(p, r, m.rough), so);
  c = c * (1. - F) + env * F;
  c += m.glow;
  return float4(develop(c), 1.) * there(id);
}

float4 fx(float2 uv, float2 q) {
  float px = P[0].y / uView.y;      // centimetres per DIP
  float2 h = uView.xy * .5;
  float cp = cos(P[0].z), sp = sin(P[0].z);
  float3 at = float3(0, P[0].x, 0), e = at + float3(0, sp, cp) * 40.;
  float3 f = float3(0, -sp, -cp), up = float3(0, cp, -sp);
  float4 c = 0.;
  // no shadow is cut off by the edge of the picture
  float edge = smoothstep(2., 18., uView.y - q.y) * smoothstep(0., 26., min(q.x, uView.x - q.x));
  [loop] for (int i = 0; i < AA; i++) {
    // samples on a turned grid
    float2 j = (float2(i % 2, i / 2) - .5) * .5;
    j = AA == 1 ? 0. : float2(j.x * .894 - j.y * .447, j.x * .447 + j.y * .894) / uView.z;
    float2 s = (q + j - h) * px;
    c += look(e, normalize(f * 40. + float3(1, 0, 0) * s.x - up * s.y), px / uView.z, edge);
  }
  return c / AA;
}
"#;
const PODS: &str = r#"
// A case and its two buds.
// one bud, standing: x away from the head, y up, z the way the face looks. The stem hangs in
// front; those of other brands have none, but a flat face to tap on
static const float3 HEAD = float3(-.02, .86, -.10), TAP = normalize(float3(.86, .10, -.34));
float2 bud(float3 p) {
  float tips = P[6].z;
  bool plain = P[6].x > 0.;
  float3 h = p - HEAD;
  float d = ell(h, plain ? float3(.88, .84, .90) : float3(.70, .78, .88));
  // the part that goes into the ear
  float3 a = normalize(float3(-.83, .02, .56)), b = float3(-.18, .80, .02);
  float s = dot(p - b, a), q = length(p - b - a * s);
  float neck = max(q - lerp(.60, .40, saturate(s / .95)), abs(s - .45) - .52);
  neck = smax(q - lerp(.62, .40, saturate(s / .95)), s - (tips > .5 ? .70 : .92), .16);
  neck = max(neck, -s - .2);
  d = smin(d, neck, .30);
  if (plain) d = smax(d, dot(h, TAP) - .58, .13);
  else {
    // the stem, a little flat on its outer side
    float3 t = p - float3(.10, 0, .56);
    float2 fl = float2(t.x * 1.06, t.z);
    float st = solid(length(fl) - P[6].y, t.y - (.95 + P[6].x) * .5, (.95 - P[6].x) * .5, .07);
    st = smax(st, t.x - P[6].y * .80, .10);
    d = smin(d, st, .26);
  }
  float2 r = float2(d, 2.);
  if (tips > .5) {
    float z = s - .74;
    float3 e = float3(q, z, 0.);
    float g = ell(float3(q, z - .04, 0.), float3(.60, .46, .60));
    g = smax(g, z - .36, .10);
    g = smax(g, -z - .30, .08);
    g = smax(g, -max(q - .22, .10 - z), .05);
    r = near(r, float2(g, 3.));
  }
  return r;
}
// the closed case: a pebble with nearly flat faces
float pebble(float3 p) {
  float d = box2(p.xy, P[4].xy, P[4].w);
  float h = P[4].z - .012 * dot(p.xy, p.xy);
  return solid(d, p.z, h, h * .90);
}
float3 inCase(float3 p) { p -= P[3].xyz; p.xz = rot(p.xz, P[3].w); p /= P[5].w; p.y -= P[4].y; return p; }
float3 inLid(float3 q) {
  float3 hinge = float3(0, P[5].y, -P[4].z + .16);
  q -= hinge; q.yz = rot(q.yz, P[5].x); return q + hinge;
}
float2 chest(float3 p) {
  float3 q = inCase(p);
  float seam = P[5].y;
  float o = pebble(q);
  float2 r = float2(smax(o, q.y - seam, .035), 0.);
  [branch] if (P[5].x > .02) {
    // hollow, with a bowl for each bud
    float in_ = max(o + .17, seam - .20 - q.y);
    float3 b = float3(abs(q.x) - P[4].x * .46, q.y - seam + .15, q.z - .02);
    in_ = min(in_, (length(b / float3(P[4].x * .40, .78, P[4].z * .70)) - 1.) * P[4].z * .70);   // never more than it is: ell() is, inside
    float c = smax(r.x, -in_, .045);
    r = float2(c, in_ < .03 ? 1. : 0.);
    float3 l = inLid(q);
    float k = pebble(l);
    float w = smax(k, seam + .015 - l.y, .035);
    w = smax(w, -(k + .17), .045);
    r = near(r, float2(w, k + .17 < .03 ? 1. : 0.));
  } else {
    // shut: only a fine line
    r.x = smax(o, -(abs(q.y - seam) - .012), .03);
  }
  return r * float2(P[5].w, 1.);
}
float2 map(float3 p) {
  float2 r;
  float3 c = p - P[3].xyz - float3(0, P[4].y * P[5].w, 0);
  float b = length(c) - (length(P[4].xy) + (P[5].x > .02 ? 1.4 : .1)) * P[5].w;
  [branch] if (b > 1.) r = float2(b, 0.); else r = chest(p);
  [loop] for (int i = 0; i < 2; i++) {
    float4 w = P[1 + i];
    float k = P[6].w;
    float3 q = (p - w.xyz) / k;
    float low = min(P[6].x, -.2), s = length(q - float3(0, low * .5 + .75, .1)) - (1.55 - low * .5);
    [branch] if (s > 1.) r = near(r, float2(s * k, 2.));
    else {
      q.xz = rot(q.xz, w.w);
      if (i == 0) q.x = -q.x;       // the left one is the mirror image
      float2 u = bud(q);
      r = near(r, float2(u.x * k * .92, u.y + i * 10.));
    }
  }
  return r;
}
// soft ellipses: tight and dark where something stands, wide and faint under what floats
float blob(float2 p, float2 r, float soft) { p /= r + soft; float d = dot(p, p); return exp(-1.6 * d * sqrt(d)); }
float below(float2 p, float4 w) {
  float y = max(w.y + min(P[6].x, .05) * P[6].w, 0.);           // how high its lowest point is
  float2 c = w.xz - P[3].xz;
  return smoothstep(1.4, 10., dot(c, c)) * blob(p - w.xz, .75, .35 + y * .45) * .62 / (1. + y * .35);
}
float under(float2 p) {
  float2 c = rot(p - P[3].xz, P[3].w), r = P[4].xz * P[5].w;
  return saturate((blob(c, r * float2(.78, .80), .10) * .85 + blob(c - float2(.25, -.15), r, 1.1) * .55) * P[7].z + below(p, P[1]) * P[7].x + below(p, P[2]) * P[7].y);
}
float there(float id) { return id < 1.5 ? P[7].z : id < 10. ? P[7].x : P[7].y; }
Mat mat(float id, float3 p, float3 n) {
  Mat m; m.col = P[8].rgb; m.spec = .045; m.rough = P[7].w; m.glow = 0.;
  if (id < 1.5) {
    float3 q = inCase(p);
    if (id > .5) { m.col *= .93; m.rough = .30; return m; }
    // the little lamp in front
    float l = length(q.xy - float2(0, P[5].y - .62));
    if (q.z > 0. && P[5].z > 0.) {
      float k = smoothstep(.085, .06, l);
      float3 c = P[5].z > 1.5 ? float3(1., .36, .02) : float3(.03, .85, .17);
      m.col = lerp(m.col, c * .7, k);
      m.glow = c * (k * .50 + .07 * exp(-l * l * 26.));
    }
    // the line between lid and case
    if (P[5].x < .02) m.col *= lerp(.35, 1., smoothstep(.010, .030, abs(q.y - P[5].y)));
    return m;
  }
  float i = id > 10. ? 1. : 0.;
  float4 w = i > .5 ? P[2] : P[1];
  float3 q = (p - w.xyz) / P[6].w;
  q.xz = rot(q.xz, w.w);
  if (i < .5) q.x = -q.x;
  id -= i * 10.;
  float3 a = normalize(float3(-.83, .02, .56)), b = float3(-.18, .80, .02);
  float s = dot(q - b, a), r = length(q - b - a * s);
  if (id > 2.5) {
    // silicone: soft, a little grey, dark inside
    m.col = P[9].rgb; m.rough = .62; m.spec = .035;
    if (r < .235 && s > .5) { m.col *= .035; m.rough = .7; }
    return m;
  }
  if (P[6].x > 0.) {
    // a fine ring of steel around the face to tap on
    float3 h = q - HEAD;
    float z = dot(h, TAP), k = z > .3 ? smoothstep(.032, .020, abs(length(h - TAP * z) - .50)) : 0.;
    m.col = lerp(m.col, float3(.42, .43, .45), k); m.spec = lerp(m.spec, .62, k);
    return m;
  }
  // black mesh: at the back on top, and in front of the speaker where there are no ear tips
  float3 e = q - float3(.40, 1.28, -.42);
  float3 en = normalize(float3(.52, .62, -.58));
  e -= en * dot(e, en);
  float2 g = float2(dot(e, normalize(cross(en, float3(0, 1, 0)))), 0.);
  g.y = length(e - normalize(cross(en, float3(0, 1, 0))) * g.x);
  float slot = length(float2(max(abs(g.x) - .17, 0.), g.y)) - .10;
  if (dot(q - HEAD, en) > .4) {
    float k = smoothstep(.02, -.01, slot);
    m.col = lerp(m.col, .018, k); m.rough = lerp(m.rough, .6, k);
  }
  if (P[6].z < .5 && s > .74) {
    float k = smoothstep(.30, .27, r);
    m.col = lerp(m.col, .02, k); m.rough = lerp(m.rough, .6, k);
  }
  // the metal at the stem's end
  float end = q.y - P[6].x;
  if (length(q.xz - float2(.10, .56)) < P[6].y + .05) {
    float k = smoothstep(.15, .135, end);
    m.col = lerp(m.col, float3(.55, .56, .58), k); m.spec = lerp(m.spec, .55, k);
    if (end < .012 && length((q.xz - float2(.10, .56))) < P[6].y * .55) { m.col = .03; m.spec = .04; }
  }
  return m;
}
"#;
const OVER: &str = r#"
// Headphones that go over the ears, at three eighths of their size.
// P[4] an ear cup: half its depth, height, thickness, corner   P[6].x 0: AirPods Max, 1: others
float band(float3 p, out float up) {
  // the way of the band seen from the front: straight up from the cups, then half a circle
  const float R = 2.42, Y = 4.55;
  float2 q = float2(p.x, (p.y - Y) * .92);
  up = q.y > 0. ? 1. : 0.;
  return q.y > 0. ? length(q) - R : abs(q.x) - R;
}
float2 map(float3 p) {
  p -= P[3].xyz; p.xz = rot(p.xz, P[3].w);
  float kind = P[6].x;
  // the cups
  float3 c = float3(abs(p.x) - 2.42, p.y - 2.25, p.z);
  c.xy = rot(c.xy, .05);
  float2 o = float2(c.z, c.y);
  float dome = .030 * dot(o, o);
  float shell = solid(box2(o, P[4].xy, P[4].w), c.x - .10 + dome, P[4].z, P[4].z * .80);
  float2 r = float2(shell, kind > .5 ? 7. : 1.);
  // the cushion, with room for the ear
  float pad = solid(box2(o, P[4].xy - .10, P[4].w - .08), c.x + P[4].z + .26, .34, .30);
  pad = smax(pad, -solid(box2(o, P[4].xy - .74, P[4].w - .60), c.x + P[4].z + .60, .55, .1), .16);
  r = near(r, float2(pad, 2.));
  // the band
  float up, b = band(p, up);
  [branch] if (kind < .5) {
    // steel: one arm out of each cup that opens into two rods, a net between them
    float y = p.y - 4.02, w = .46 * smoothstep(0., 1.5, y);
    float rod = length(float2(b, abs(p.z) - w)) - .085;
    rod = max(rod, 3.9 - p.y);
    r = near(r, float2(rod * .82, 3.));
    float n = solid(max(abs(p.z) - w + .02, 4.9 - p.y), b + .05 + .05 * cos(p.z * 3.2), .045, .04);
    r = near(r, float2(n * .82, 4.));
    // the crown on one side, the button on the other
    float3 k = p - float3(2.42, 4.06, p.x > 0. ? -.62 : 0.);
    if (p.x > 0.) r = near(r, float2(solid(length(k.xz) - .17, k.y + .06, .16, .04), 3.));
  } else {
    float w = lerp(.30, .58, smoothstep(3.8, 5.6, p.y));
    float s = solid(box2(float2(b, p.z), float2(.15, w), .14), min(p.y - 3.9, 0.), .2, .1);
    r = near(r, float2(s * .9, 7.));
    // soft on the inside of the top
    float n = solid(max(abs(p.z) - w + .10, 5.35 - p.y), b + .20, .13, .11);
    r = near(r, float2(n * .9, 2.));
    // a thin ring of metal around each cup
    float g = length(float2(box2(o, P[4].xy - .14, P[4].w - .1), c.x - .10 + dome - P[4].z * .92)) - .035;
    r = near(r, float2(g, 3.));
  }
  return r;
}
float there(float id) { return P[7].z; }
float blob(float2 p, float2 r, float soft) { p /= r + soft; float d = dot(p, p); return exp(-1.6 * d * sqrt(d)); }
float under(float2 p) {
  float2 c = rot(p - P[3].xz, P[3].w);
  c.x = abs(c.x) - 2.25;
  return saturate(blob(c, float2(.75, 1.05), .45) * .62 + blob(c, float2(.9, 1.4), 1.3) * .35);
}
Mat mat(float id, float3 p, float3 n) {
  Mat m; m.col = P[8].rgb; m.spec = .05; m.rough = P[7].w; m.glow = 0.;
  float3 q = p - P[3].xyz; q.xz = rot(q.xz, P[3].w);
  if (id < 1.5) { m.col = P[8].rgb * .80; m.spec = .22; m.rough = .34; return m; }            // anodised metal
  if (id < 2.5) {
    // knitted or leather
    float k = P[6].x < .5 ? sin(q.y * 46.) * sin(q.z * 46. + q.x * 30.) : 0.;
    m.col = P[9].rgb * (1. + .10 * k); m.spec = .02; m.rough = .85; return m;
  }
  if (id < 3.5) { m.col = float3(.42, .43, .45); m.spec = .62; m.rough = .14; return m; }     // steel
  if (id < 4.5) {
    float k = sin(q.z * 60.) * sin(atan2(q.x, q.y - 4.55) * 120.);
    m.col = P[9].rgb * (1.02 + .14 * k); m.spec = .02; m.rough = .9; return m;
  }
  m.rough = .20; return m;
}
"#;
// ------------------------------------------------------------------ end of shaders
