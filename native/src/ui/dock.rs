// The Dock: pinned and running apps, Downloads and Trash on a Liquid Glass shelf at the
// bottom of a display (the app keeps one on each). Icons magnify under the pointer, running
// apps have a dot, launching bounces, and with autohide it slides away until the pointer
// reaches the bottom edge. In a game only the Windows key reveals it. Outside the shelf it
// lets every click through to what is below; slid away, the window is hidden altogether.
use super::*;
use crate::app::{Act, State};
use crate::gfx::{Glass, R};
use crate::sys::apps::DockItem;
use crate::util::{approach, now};
use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_MOVE, DROPEFFECT_NONE};

const GAP: f32 = 2.0;
const PADX: f32 = 6.0;
const SEP_W: f32 = 13.0;
const BOTTOM_PAD: f32 = 7.0;
const BOTTOM: f32 = 6.0;
const TIP: f32 = 44.0;

#[derive(Clone, PartialEq, Debug)]
pub enum Hit {
    Item(String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Desktop,
    Fullscreen, // non-game fullscreen, e.g. a browser video
    Game,       // no window, edge polling or animations
    Invoked,    // explicitly opened with Win, remains up until dismissed
}

/// A picture as it came from the program: kept, so that no other one gets its address.
type Mark = std::sync::Arc<(u32, u32, Vec<u8>)>;

pub struct Dock {
    pub win: Win,
    items: Vec<DockItem>,
    hits: Hits<Hit>,
    s0: f32,
    s: f32,
    mag: f32,
    autohide: bool,
    magnify: bool,
    shown: bool,
    slide: f32, // 0 shown .. 1 hidden
    inside: bool,
    amp: f32,
    mouse_x: Option<f32>,
    hovered: Option<String>,
    pressed: Option<String>,
    press_x: f32,
    moving: Option<String>, // the icon that is dragged to another place in the row
    moved: bool,            // it just changed places: the hits are of the row before that
    carry: Option<(String, f64)>, // something is dragged over this icon, since when
    bounce: Vec<(String, f64, bool)>, // which, since when, whether it calls (or starts)
    marks: Vec<(Mark, Image)>,       // small pictures programs put over their icon
    hide_at: Option<f64>,
    reveal_at: Option<f64>,
    pub menu_open: bool,
    shift: f32,
    max_size: f32,
    rect: R, // the shelf as drawn (DIPs)
    last_t: f64,
    mon: Option<Mon>,
    ptr: Option<(f32, f32)>,
    lean: art::Lean,
    lean_at: f64,
    mode: Mode,
    blank_drawn: bool, // the last frame drawn was the slid-away (empty) one
}

impl Dock {
    /// Where the pictures of its apps come from.
    pub fn pictures(&self) -> impl Iterator<Item = &String> {
        self.items.iter().filter_map(|i| i.icon_src.as_ref())
    }

    pub fn new(gpu: &Gpu) -> Dock {
        let mut win = Win::new(gpu, Style::Bar, "Dock");
        // clicks pass through until the pointer is over the shelf
        win.set_through(true);
        Dock {
            win,
            items: vec![],
            hits: Hits::default(),
            s0: 52.0,
            s: 52.0,
            mag: 1.75,
            autohide: true,
            magnify: true,
            shown: true,
            slide: 0.0,
            inside: false,
            amp: 0.0,
            mouse_x: None,
            hovered: None,
            pressed: None,
            press_x: 0.0,
            moving: None,
            moved: false,
            carry: None,
            bounce: vec![],
            marks: vec![],
            hide_at: None,
            reveal_at: None,
            menu_open: false,
            shift: 0.0,
            max_size: 52.0,
            rect: R::new(0.0, 0.0, 0.0, 0.0),
            last_t: now(),
            mon: None,
            ptr: None,
            lean: Default::default(),
            lean_at: 0.0,
            mode: Mode::Desktop,
            blank_drawn: false,
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode == mode {
            return;
        }
        let old = self.mode;
        self.mode = mode;
        self.hide_at = None;
        self.reveal_at = None;
        if mode == Mode::Game || old == Mode::Invoked {
            self.inside = false;
            self.amp = 0.0;
            self.ptr = None;
            self.mouse_x = None;
            self.pressed = None;
            self.moving = None;
            self.carry = None;
            self.hovered = None;
            self.bounce.clear();
            self.win.set_through(true);
            self.shown = false;
            self.slide = 1.0;
            self.blank_drawn = true;
            self.win.show(false);
        }
        if mode == Mode::Invoked {
            self.show_now();
            self.slide = 0.0;
            self.win.dirty = true;
            self.win.show(true);
            self.win.raise();
        } else if mode != Mode::Game && !self.autohide {
            self.show_now();
        }
    }

    pub fn blocked(&self) -> bool {
        self.mode == Mode::Game
    }

    pub fn configure(&mut self, st: &State) {
        self.s0 = st.dock_size.clamp(24.0, 128.0);
        self.mag = st.dock_mag.clamp(1.0, 3.0);
        self.magnify = st.dock_magnify;
        if self.autohide != st.dock_autohide {
            self.autohide = st.dock_autohide;
            if !self.autohide && !self.blocked() {
                self.show_now();
            } else {
                self.hide_at = Some(now() + 0.8);
            }
        }
        let mut items = st.dock.clone();
        items.push(DockItem { id: "__sep".into(), ..Default::default() });
        items.push(DockItem { id: "downloads".into(), name: "Downloads".into(), svg: Some("downloads".into()), ..Default::default() });
        items.push(DockItem { id: "trash".into(), name: "Trash".into(), svg: Some(if st.trash_full { "trashFull" } else { "trash" }.into()), ..Default::default() });
        if items != self.items && self.moving.is_none() {
            self.items = items;
            self.win.dirty = true;
        }
    }

    pub fn place(&mut self, gpu: &Gpu, m: &Mon) {
        self.mon = Some(*m);
        let wd = (m.rc.right - m.rc.left) as f32 / m.scale;
        let hd = self.s0 * self.mag.max(1.0) + 16.0 + BOTTOM + TIP;
        let y = m.rc.bottom - (hd * m.scale).round() as i32;
        self.win.place(gpu, m.rc.left, y, wd, hd, m.scale);
        self.fit();
    }

    fn fit(&mut self) {
        let n = self.items.iter().filter(|i| i.id != "__sep").count() as f32;
        let seps = (self.items.len() as f32 - n).max(0.0);
        let mut s = self.s0;
        if n > 0.0 {
            let avail = self.win.w as f32 / self.win.scale - 24.0 - PADX * 2.0 - seps * SEP_W - (n + seps - 1.0) * GAP;
            s = (avail / n).floor().clamp(24.0, self.s0);
        }
        self.s = s;
    }

    fn show_now(&mut self) {
        self.hide_at = None;
        self.shown = true;
    }

    /// Self-test: as if the pointer rested over the shelf at `x` (DIPs).
    pub fn force_hover(&mut self, x: f32, y: f32) {
        self.inside = true;
        self.shown = true;
        self.slide = 0.0;
        self.amp = 1.0;
        self.mouse_x = Some(x);
        self.ptr = Some((x, y));
        self.hovered = match self.hits.at(x, y) {
            Some(Hit::Item(id)) => Some(id),
            None => None,
        };
    }
    pub fn shelf(&self) -> R {
        self.rect
    }

    /// Whether (x, y), physical px, is on this Dock's display.
    pub fn on_display(&self, x: i32, y: i32) -> bool {
        self.mon.map(|m| x >= m.rc.left && x < m.rc.right && y >= m.rc.top && y < m.rc.bottom).unwrap_or(false)
    }

    pub fn visible(&self) -> bool {
        self.win.shown && self.slide < 0.999
    }

    pub fn bounce(&mut self, id: &str) {
        if self.blocked() { return; }
        self.bounce.retain(|b| b.0 != id);
        self.bounce.push((id.to_string(), now(), false));
    }

    /// A program wants to be looked at: its icon jumps a few times, over the edge of the
    /// screen too while the Dock is away. Not over what fills the screen.
    pub fn call(&mut self, id: &str) {
        if self.mode != Mode::Desktop || self.bounce.iter().any(|b| b.0 == id) {
            return;
        }
        self.bounce.push((id.to_string(), now(), true));
    }

    /// An icon that moves without the pointer: a bar whose program cannot tell how far it is.
    fn busy(&self) -> bool {
        self.slide < 0.999 && self.items.iter().any(|i| i.progress.is_some_and(|p| p.0 < 0.0))
    }

    /// An icon jumps where it can be seen: away from the screen only the calling ones do.
    fn jumping(&self) -> bool {
        let away = !self.shown && self.slide >= 0.999;
        self.bounce.iter().any(|b| !away || (b.2 && self.mode == Mode::Desktop))
    }

    pub fn animating(&self) -> bool {
        if self.blocked() { return false; }
        let target_amp = if self.inside && !self.menu_open && self.magnify { 1.0 } else { 0.0 };
        let target_slide = if self.shown { 0.0 } else { 1.0 };
        (self.amp - target_amp).abs() > 0.005 || (self.slide - target_slide).abs() > 0.002 || self.jumping() || self.busy() || self.lean.moving()
    }

    /// The pointer anywhere on screen (physical px), polled by the app.
    pub fn pointer(&mut self, sx: i32, sy: i32, acts: &mut Vec<Act>) {
        if self.blocked() {
            return;
        }
        let Some(m) = self.mon else { return };
        let hide = self.autohide && self.mode != Mode::Invoked;
        let t = now();
        let (x, y) = self.win.to_local(sx, sy);
        let on_mon = sx >= m.rc.left && sx < m.rc.right && sy >= m.rc.top && sy < m.rc.bottom;
        let hd = self.win.h as f32 / self.win.scale;
        if hide && !self.shown {
            if on_mon && sy >= m.rc.bottom - 4 {
                if self.reveal_at.is_none() {
                    self.reveal_at = Some(t + if self.mode == Mode::Fullscreen { 0.4 } else { 0.09 });
                }
            } else {
                self.reveal_at = None;
            }
        }
        let r = self.rect;
        let top = if self.inside { (r.b() - BOTTOM_PAD - self.max_size).min(r.y) } else { r.y };
        let over = self.shown && self.slide < 0.5 && on_mon && x >= r.x - 2.0 && x <= r.r() + 2.0 && y >= top - 2.0 && y <= hd;
        if over != self.inside {
            self.inside = over;
            self.win.set_through(!over);
            if over {
                self.hide_at = None;
            } else {
                self.hovered = None;
                if hide {
                    self.hide_at = Some(t + 0.45);
                }
            }
            self.win.dirty = true;
        } else if hide && self.shown && !over && !self.menu_open {
            if on_mon && sy >= m.rc.bottom - 4 {
                self.hide_at = None;
            } else if self.hide_at.is_none() {
                self.hide_at = Some(t + 0.6);
            }
        }
        if over {
            if self.mouse_x != Some(x) {
                self.mouse_x = Some(x);
                self.win.dirty = true;
            }
            let h = match self.hits.at(x, y) {
                Some(Hit::Item(id)) => Some(id),
                None => None,
            };
            if h != self.hovered {
                self.hovered = h;
                self.win.dirty = true;
            }
            self.ptr = Some((x, y));
        } else {
            self.ptr = None;
        }
        let _ = acts;
    }

    pub fn event(&mut self, ev: &Ev, acts: &mut Vec<Act>) {
        if self.blocked() { return; }
        match *ev {
            Ev::Move(_, x, _) => self.reorder(x),
            // like on the taskbar: another window of the app
            Ev::Middle(_, x, y, false) if self.moving.is_none() => {
                if let Some(Hit::Item(id)) = self.hits.at(x, y).filter(|_| self.mode == Mode::Desktop) {
                    if !matches!(id.as_str(), "__sep" | "downloads" | "trash") {
                        acts.push(Act::NewWindow(id));
                    }
                }
            }
            Ev::Lost(_) => {
                if self.pressed.take().is_some() {
                    self.win.dirty = true;
                }
                self.settle(acts);
            }
            Ev::Drag(_, sx, sy, files) => {
                let id = self.item_under(sx, sy);
                super::drop::only_moves(id.as_deref() == Some("trash"));
                super::drop::answer(match id.as_deref() {
                    Some("trash" | "downloads") if files => DROPEFFECT_MOVE,
                    Some("__sep") | None => DROPEFFECT_NONE,
                    _ if files => DROPEFFECT_COPY,
                    _ => DROPEFFECT_NONE,
                });
                if self.carry.as_ref().map(|c| &c.0) != id.as_ref() {
                    self.carry = id.map(|i| (i, now()));
                }
            }
            Ev::DragLeave(_) => self.carry = None,
            Ev::Drop(_, sx, sy, ref files) => {
                self.carry = None;
                if let Some(id) = self.item_under(sx, sy) {
                    acts.push(Act::DropOn(id, files.clone()));
                }
            }
            Ev::Down(_, x, y, b) => {
                if let Some(Hit::Item(id)) = self.hits.at(x, y) {
                    if b == 0 {
                        self.press_x = x;
                        self.moving = None;
                        self.pressed = Some(id);
                        self.win.dirty = true;
                    } else if id != "__sep" && self.mode != Mode::Fullscreen {
                        let r = self.hits.rect_of(|h| *h == Hit::Item(id.clone())).unwrap_or(self.rect);
                        let ax = self.win.x + ((r.cx() + self.shift) * self.win.scale) as i32;
                        let ay = self.win.y + ((r.y - 8.0) * self.win.scale) as i32;
                        self.hovered = None;
                        acts.push(Act::DockMenu { id, x: ax, y: ay });
                    }
                }
            }
            Ev::Up(_, x, y, 0) => {
                let p = self.pressed.take();
                self.win.dirty = true;
                if self.settle(acts) {
                    return;
                }
                if let (Some(Hit::Item(id)), Some(pid)) = (self.hits.at(x, y), p) {
                    if id == pid && id != "__sep" {
                        acts.push(Act::DockClick(id));
                    }
                }
            }
            _ => {}
        }
    }

    fn item_under(&self, sx: i32, sy: i32) -> Option<String> {
        let (x, y) = self.win.to_local(sx, sy);
        self.hits.at(x, y).map(|Hit::Item(id)| id)
    }

    /// The icon that was dragged stays where it is now.
    fn settle(&mut self, acts: &mut Vec<Act>) -> bool {
        let Some(id) = self.moving.take() else { return false };
        let row = self.items.iter().take_while(|i| i.id != "__sep").map(|i| i.id.clone()).collect();
        acts.push(Act::DockOrder(id, row));
        true
    }

    /// Dragging an icon along the row: it changes places with the ones it passes.
    fn reorder(&mut self, x: f32) {
        let Some(id) = self.pressed.clone() else { return };
        if self.moving.is_none() {
            if (x - self.press_x).abs() < 9.0 || self.mode != Mode::Desktop || matches!(id.as_str(), "__sep" | "downloads" | "trash") {
                return;
            }
            self.moving = Some(id.clone());
        }
        if self.moved {
            return;
        }
        let Some(Hit::Item(over)) = self.hits.at(x, self.rect.cy()) else { return };
        let end = self.items.iter().position(|i| i.id == "__sep").unwrap_or(self.items.len());
        let at = |id: &str| self.items.iter().position(|i| i.id == id).filter(|&i| i < end);
        if let (Some(a), Some(b)) = (at(&id), at(&over)) {
            if a != b {
                let it = self.items.remove(a);
                self.items.insert(b, it);
                self.moved = true;
                self.win.dirty = true;
            }
        }
    }

    /// Something held still over the icon of an app: its window should come to the front, to
    /// be dropped into. Says so once.
    pub fn spring(&mut self) -> Option<String> {
        match &mut self.carry {
            Some((id, since)) if now() - *since > 0.7 => {
                *since = f64::MAX;
                Some(id.clone())
            }
            _ => None,
        }
    }

    pub fn tick(&mut self) {
        if self.blocked() { return; }
        let t = now();
        let dt = ((t - self.last_t) as f32).clamp(0.0, 0.1);
        self.last_t = t;
        if let Some(r) = self.reveal_at {
            if t >= r {
                self.reveal_at = None;
                self.show_now();
                self.win.dirty = true;
            }
        }
        if let Some(h) = self.hide_at {
            if t >= h {
                self.hide_at = None;
                if self.autohide && self.mode != Mode::Invoked && !self.inside && !self.menu_open {
                    self.shown = false;
                    self.hovered = None;
                }
            }
        }
        let ta = if self.inside && !self.menu_open && self.magnify { 1.0 } else { 0.0 };
        let na = approach(self.amp, ta, 16.0, dt);
        let na = if (na - ta).abs() < 0.005 { ta } else { na };
        let ts = if self.shown { 0.0 } else { 1.0 };
        let ns = approach(self.slide, ts, if self.shown { 11.0 } else { 9.0 }, dt);
        let ns = if (ns - ts).abs() < 0.002 { ts } else { ns };
        if na != self.amp || ns != self.slide {
            self.amp = na;
            self.slide = ns;
            self.win.dirty = true;
        }
        let before = self.bounce.len();
        let running: Vec<String> = self.items.iter().filter(|i| i.running).map(|i| i.id.clone()).collect();
        self.bounce.retain(|(id, t0, call)| {
            let e = t - t0;
            let cycles = (e / 0.62).floor();
            let done = if *call { e > 2.4 } else { (running.contains(id) && e > 1.1) || e > 5.5 };
            !(done && (e - cycles * 0.62) < 0.05)
        });
        if !self.bounce.is_empty() || before != self.bounce.len() || self.busy() {
            self.win.dirty = true;
        }
        // Slid away (and the empty frame drawn), the window goes too: nothing of ours stays
        // over a full-screen game, which keeps its direct path to the display. It comes back
        // as the pointer reaches the edge, on top of a game that keeps itself top-most.
        let want = self.shown || self.slide < 1.0 || !self.blank_drawn || (self.mode == Mode::Desktop && self.bounce.iter().any(|b| b.2));
        if want != self.win.shown {
            self.win.show(want);
            if want {
                self.win.raise();
            }
        }
    }

    pub fn paint(&mut self, gpu: &Gpu, st: &State, imgs: &mut IconImages, icons: &mut crate::sys::icons::Icons) {
        self.fit();
        let s = self.s;
        let wd = self.win.w as f32 / self.win.scale;
        let hd = self.win.h as f32 / self.win.scale;
        // base layout
        let mut centers = vec![];
        let mut x = 0.0;
        for it in &self.items {
            let w = if it.id == "__sep" { SEP_W } else { s };
            centers.push(x + w / 2.0);
            x += w + GAP;
        }
        let total_base = x - GAP + PADX * 2.0;
        let left0 = (wd - total_base) / 2.0 + PADX;
        let m = if self.magnify { (self.mag - 1.0) * self.amp } else { 0.0 };
        let mut max_size = s;
        let sizes: Vec<f32> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| {
                if it.id == "__sep" {
                    return SEP_W;
                }
                let mut k = 1.0;
                if m > 0.0 {
                    if let Some(mx) = self.mouse_x {
                        let d = (mx - (left0 + centers[i])).abs() / (s * 3.1);
                        if d < 1.0 {
                            k = 1.0 + m * ((std::f32::consts::PI * d).cos() + 1.0) / 2.0;
                        }
                    }
                }
                let sz = s * k;
                max_size = max_size.max(sz);
                sz
            })
            .collect();
        self.max_size = max_size;
        // keep the icon under the pointer under the pointer while the row grows
        let base_w = |i: usize| if self.items[i].id == "__sep" { SEP_W } else { s };
        let mut shift = 0.0;
        if self.amp > 0.0 && !sizes.is_empty() {
            if let Some(mx) = self.mouse_x {
                let u = mx - left0;
                let mut k = 0;
                while k < sizes.len() - 1 && u > centers[k] + base_w(k) / 2.0 + GAP / 2.0 {
                    k += 1;
                }
                let f = ((u - (centers[k] - base_w(k) / 2.0)) / base_w(k)).clamp(0.0, 1.0);
                let mut before = 0.0;
                let mut total = 0.0;
                for (i, w) in sizes.iter().enumerate() {
                    if i < k {
                        before += w + GAP;
                    }
                    total += w + if i > 0 { GAP } else { 0.0 };
                }
                let under = before + f * sizes[k];
                let grow = total + PADX * 2.0 - total_base;
                shift = (u - under + grow / 2.0).clamp(-grow / 2.0, grow / 2.0);
            }
        }
        self.shift = shift;
        let lg = st.liquid_glass;
        let dock_h = s + if lg { 16.0 } else { 14.0 };
        let slide_px = self.slide * (s + 40.0 + BOTTOM);
        let shelf = R::new(left0 - PADX + shift, hd - BOTTOM - dock_h + slide_px, total_base, dock_h);
        self.rect = shelf;
        let dark = st.dark;
        let items = self.items.clone();
        let hovered = self.hovered.clone();
        let pressed = self.pressed.clone();
        let bounce = self.bounce.clone();
        let hits = &mut self.hits;
        let ptr = self.ptr;
        let t = now();
        self.marks.retain(|m| items.iter().any(|i| i.mark.as_ref().is_some_and(|a| Mark::ptr_eq(a, &m.0))));
        for a in items.iter().filter_map(|i| i.mark.as_ref()) {
            if !self.marks.iter().any(|m| Mark::ptr_eq(&m.0, a)) {
                if let Some(i) = gpu.image_from_pixels(a.0, a.1, &premultiplied(&a.2)) {
                    self.marks.push((a.clone(), i));
                }
            }
        }
        let marks = &self.marks;
        self.moved = false;
        let at = self.ptr;
        let grow = if self.magnify { self.mag } else { 1.0 };
        let lean = &mut self.lean;
        lean.begin((t - std::mem::replace(&mut self.lean_at, t)) as f32);
        let away = self.slide >= 0.999;
        let calling = self.mode == Mode::Desktop && bounce.iter().any(|b| b.2);
        self.blank_drawn = away && !calling;
        self.win.draw(gpu, dark, &mut |p| {
            hits.clear();
            if away {
                // only what calls, jumping over the edge
                if calling {
                    let mut x = left0;
                    for (i, it) in items.iter().enumerate() {
                        if let Some(b) = bounce.iter().find(|b| b.2 && b.0 == it.id) {
                            let k = hop(((t - b.1) % 0.62 / 0.62) as f32);
                            let r = R::new(x, hd + 4.0 - k * (s + 14.0), s, s);
                            draw_app(p, st, imgs, icons, it, r, &art::Look { dark, ..Default::default() });
                            draw_state(p, it, r, marks, t);
                        }
                        x += sizes[i] + GAP;
                    }
                }
                return;
            }
            // the shelf: the row grows to the magnified width
            let grown: f32 = sizes.iter().sum::<f32>() + GAP * (sizes.len().max(1) - 1) as f32 + PADX * 2.0;
            let bg = R::new(wd / 2.0 - grown / 2.0 + shift + (total_base - grown) * 0.0, shelf.y, grown, shelf.h);
            let bg = R::new(bg.x.max(shelf.x - (grown - total_base)), bg.y, bg.w, bg.h);
            let tint = if dark { C::rgba(24, 24, 28, 0.16) } else { C::white(0.1) };
            p.glass(bg, &Glass { radius: if lg { 24.0 } else { 19.0 }, band: 16.0, disp: if lg { 38.0 } else { 0.0 }, frost: if lg { 0.3 } else { 0.85 }, tint, rim: 1.0, shadow: 0.26, shadow_blur: 17.0, shadow_y: 12.0, opacity: 1.0, pointer: ptr });
            if !lg {
                p.rrect_stroke(bg.inset(0.3), 19.0, 0.6, if dark { C::white(0.2) } else { C::white(0.45) });
            }
            if self.mode == Mode::Invoked && hovered.is_none() && !self.menu_open {
                let label = "Win / Esc   Return to game       ↓   Minimize";
                let (tw, th) = p.gpu.measure(label, 13.0, 500);
                let hint = R::new((wd - tw) / 2.0 - 14.0, bg.y - th - 20.0, tw + 28.0, th + 10.0);
                p.rrect(hint, 12.0, C::rgba(30, 30, 34, 0.90));
                p.rrect_stroke(hint.inset(0.25), 12.0, 0.5, C::white(0.25));
                p.text_in(label, hint, 13.0, 500, C::white(0.98), crate::gfx::Align::Center);
            }
            // icons along the bottom of the shelf
            let mut x = bg.x + PADX;
            let base_y = bg.b() - BOTTOM_PAD;
            for (i, it) in items.iter().enumerate() {
                let sz = sizes[i];
                if it.id == "__sep" {
                    let sx = x + SEP_W / 2.0;
                    p.fill(R::new(sx - 0.5, bg.y + 9.0, 1.0, bg.h - 11.0), if dark { C::white(0.25) } else { C::black(0.18) });
                    x += SEP_W + GAP;
                    continue;
                }
                let mut r = R::new(x, base_y - sz, sz, sz);
                hits.add(R::new(r.x - GAP / 2.0, r.y.min(bg.y), r.w + GAP, bg.b() - r.y.min(bg.y)), Hit::Item(it.id.clone()));
                if let Some((_, t0, _)) = bounce.iter().find(|b| b.0 == it.id) {
                    r = r.off(0.0, -hop(((t - t0) % 0.62 / 0.62) as f32) * s * 0.62);
                }
                // it leans toward the pointer and comes up to it
                let over = hovered.as_deref() == Some(it.id.as_str()) && !self.menu_open;
                let look = art::Look {
                    hover: lean.at(&it.id, if over { at.map(|a| art::pointer_in(r, a.0, a.1)) } else { None }),
                    press: if pressed.as_deref() == Some(it.id.as_str()) { 1.0 } else { 0.0 },
                    lift: if grow > 1.0 { ((sz / s - 1.0) / (grow - 1.0)).clamp(0.0, 1.0) } else { 0.0 },
                    dark,
                };
                draw_app(p, st, imgs, icons, it, r, &look);
                draw_state(p, it, r, marks, t);
                if it.running {
                    let c = if dark { C::white(0.85) } else { C::black(0.75) };
                    p.circle(x + sz / 2.0, base_y + 4.0, 2.0, c);
                }
                if hovered.as_deref() == Some(it.id.as_str()) && !self.menu_open {
                    let (tw, th) = p.gpu.measure(&it.name, 13.0, 500);
                    let tr = R::new(r.cx() - tw / 2.0 - 11.0, r.y - 36.0, tw + 22.0, th + 8.0);
                    let tb = if dark { C::rgba(40, 40, 46, 0.86) } else { C::rgba(250, 250, 252, 0.86) };
                    p.rrect(tr, 10.0, tb);
                    p.rrect_stroke(tr.inset(0.25), 10.0, 0.5, if dark { C::white(0.25) } else { C::black(0.18) });
                    p.text_in(&it.name, tr, 13.0, 500, if dark { C::hex("#f5f5f7") } else { C::hex("#1d1d1f") }, crate::gfx::Align::Center);
                }
                x += sz + GAP;
            }
        });
    }
}

/// One jump: up fast, down like something that falls. `e` 0..1.
fn hop(e: f32) -> f32 {
    if e < 0.45 {
        1.0 - (1.0 - e / 0.45).powi(2)
    } else {
        1.0 - ((e - 0.45) / 0.55).powi(2)
    }
}

fn premultiplied(px: &[u8]) -> Vec<u8> {
    px.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2], 255].map(|c| (c as u32 * p[3] as u32 / 255) as u8)).collect()
}

/// The icon itself, with its shadow.
fn draw_app(p: &mut Paint, st: &State, imgs: &mut IconImages, icons: &mut crate::sys::icons::Icons, it: &DockItem, r: R, look: &art::Look) {
    let gpu = gpu_of(p);
    let img = match &it.svg {
        Some(k) => imgs.art.get(gpu, k),
        None => it.icon_src.as_ref().and_then(|src| imgs.get(gpu, icons, src)),
    };
    let a = p.alpha;
    if it.missing {
        p.alpha *= 0.45;
    }
    match (img, it.svg.as_ref().and_then(|k| st.svgs.app.get(k))) {
        (Some(img), _) => art::draw_icon(p, img, r, look),
        (None, Some(svg)) => p.svg(svg, r, C::black(1.0)),
        _ => generic_icon(p, r, &it.name),
    }
    p.alpha = a;
}

/// What a program says about itself on its icon: how far it is, what is new, that it calls;
/// and a question mark on one that is gone.
fn draw_state(p: &mut Paint, it: &DockItem, r: R, marks: &[(Mark, Image)], t: f64) {
    if it.missing {
        let d = r.w * 0.46;
        let c = R::new(r.cx() - d / 2.0, r.cy() - d / 2.0, d, d);
        p.rrect(c, d / 2.0, C::rgba(30, 30, 34, 0.72));
        p.text_in("?", c, d * 0.66, 700, C::white(0.95), crate::gfx::Align::Center);
    }
    if let Some((v, state)) = it.progress {
        let b = R::new(r.x + r.w * 0.12, r.y + r.h * 0.80, r.w * 0.76, (r.h * 0.085).max(4.0));
        p.rrect(b.inset(-1.0), b.h / 2.0 + 1.0, C::rgba(20, 20, 24, 0.62));
        let c = match state {
            4 => C::hex("#ff453a"),
            8 => C::hex("#ffd60a"),
            _ => C::white(0.96),
        };
        let f = if v >= 0.0 {
            R::new(b.x, b.y, (b.w * v).max(b.h), b.h)
        } else {
            // back and forth
            let u = ((t * 1.1) % 2.0) as f32;
            let u = if u > 1.0 { 2.0 - u } else { u };
            let u = u * u * (3.0 - 2.0 * u);
            R::new(b.x + b.w * 0.66 * u, b.y, b.w * 0.34, b.h)
        };
        p.rrect(f, b.h / 2.0, c);
    }
    if let Some(img) = it.mark.as_ref().and_then(|a| marks.iter().find(|m| Mark::ptr_eq(&m.0, a))) {
        let d = r.w * 0.42;
        p.image(&img.1, R::new(r.r() - d * 0.86, r.y - d * 0.10, d, d), 1.0);
    } else if !it.badge.is_empty() || it.calls {
        let h = (r.h * 0.36).max(12.0);
        let size = h * 0.62;
        let tw = if it.badge.is_empty() { 0.0 } else { p.gpu.measure(&it.badge, size, 600).0 };
        let (w, h) = if it.badge.is_empty() { (h * 0.62, h * 0.62) } else { ((tw + h * 0.62).max(h), h) };
        let b = R::new(r.r() - w + r.w * 0.05, r.y - r.h * 0.03, w, h);
        p.rrect(b.off(0.0, 1.0), h / 2.0, C::black(0.22));
        p.rrect(b, h / 2.0, C::hex("#ff3b30"));
        if !it.badge.is_empty() {
            p.text_in(&it.badge, b, size, 600, C::white(1.0), crate::gfx::Align::Center);
        }
    }
}

fn gpu_of<'a>(p: &Paint<'a>) -> &'a Gpu {
    p.gpu
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::*;
    use windows::Win32::System::StationsAndDesktops::*;

    #[test]
    fn icons_are_dragged_and_dropped_on() {
        unsafe {
            let desk = CreateDesktopW(w!("MacDesktopDockTest2"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None).unwrap();
            SetThreadDesktop(desk).unwrap();
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            crate::ui::register_class();
            let gpu = Gpu::new().unwrap();
            assert!(!gpu.is_lost() && crate::gfx::hardware_ready());
            let mut d = Dock::new(&gpu);
            let r = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
            d.place(&gpu, &Mon { rc: r, work: r, primary: true, scale: 1.0 });
            d.items = ["a", "b", "c", "__sep", "downloads", "trash"].iter().map(|i| DockItem { id: i.to_string(), ..Default::default() }).collect();
            d.rect = R::new(0.0, 40.0, 300.0, 50.0);
            // as after a paint: every icon 50 wide
            let drawn = |d: &mut Dock| {
                d.moved = false;
                d.hits.clear();
                for (i, it) in d.items.iter().enumerate() {
                    d.hits.add(R::new(i as f32 * 50.0, 40.0, 50.0, 50.0), Hit::Item(it.id.clone()));
                }
            };
            let row = |d: &Dock| d.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>().join(" ");
            let h = d.win.hwnd;
            let mut acts = vec![];
            drawn(&mut d);
            d.event(&Ev::Down(h, 25.0, 60.0, 0), &mut acts);
            d.event(&Ev::Move(h, 30.0, 60.0), &mut acts);
            assert!(d.moving.is_none(), "a shaky click is a click");
            d.event(&Ev::Move(h, 75.0, 60.0), &mut acts);
            assert_eq!(row(&d), "b a c __sep downloads trash");
            d.event(&Ev::Move(h, 60.0, 60.0), &mut acts);
            assert_eq!(row(&d), "b a c __sep downloads trash", "waits until the new row is drawn");
            drawn(&mut d);
            d.event(&Ev::Move(h, 130.0, 5.0), &mut acts);
            assert_eq!(row(&d), "b c a __sep downloads trash");
            drawn(&mut d);
            d.event(&Ev::Move(h, 280.0, 60.0), &mut acts);
            assert_eq!(row(&d), "b c a __sep downloads trash", "not past the line");
            d.event(&Ev::Up(h, 280.0, 60.0, 0), &mut acts);
            assert_eq!(acts, [Act::DockOrder("a".into(), vec!["b".into(), "c".into(), "a".into()])]);
            acts.clear();
            d.event(&Ev::Down(h, 25.0, 60.0, 0), &mut acts);
            d.event(&Ev::Up(h, 26.0, 60.0, 0), &mut acts);
            assert_eq!(acts, [Act::DockClick("b".into())]);
            acts.clear();
            d.event(&Ev::Middle(h, 75.0, 60.0, true), &mut acts);
            d.event(&Ev::Middle(h, 75.0, 60.0, false), &mut acts);
            d.event(&Ev::Middle(h, 280.0, 60.0, false), &mut acts); // the Trash: nothing
            assert_eq!(acts, [Act::NewWindow("c".into())]);
            acts.clear();
            // something took the mouse away in the middle of it
            drawn(&mut d);
            d.event(&Ev::Down(h, 25.0, 60.0, 0), &mut acts);
            d.event(&Ev::Move(h, 75.0, 60.0), &mut acts);
            d.event(&Ev::Lost(h), &mut acts);
            assert_eq!(acts, [Act::DockOrder("b".into(), vec!["c".into(), "b".into(), "a".into()])]);
            assert!(d.pressed.is_none() && d.moving.is_none());
            acts.clear();
            drawn(&mut d);
            // files held over an icon, then dropped
            let (sx, sy) = (d.win.x + 75, d.win.y + 60);
            d.event(&Ev::Drag(h, sx, sy, true), &mut acts);
            assert!(d.spring().is_none(), "only when they rest there");
            d.carry.as_mut().unwrap().1 -= 1.0;
            assert_eq!(d.spring().as_deref(), Some("b"));
            d.event(&Ev::Drag(h, sx, sy, true), &mut acts);
            assert!(d.spring().is_none(), "once");
            d.event(&Ev::Drop(h, sx, sy, vec!["C:\\x.txt".into()]), &mut acts);
            assert_eq!(acts, [Act::DropOn("b".into(), vec!["C:\\x.txt".into()])]);
            assert!(d.carry.is_none());
            let _ = DestroyWindow(h);
        }
    }

    #[test]
    fn game_dock_requires_explicit_activation() {
        unsafe {
            // Real HWNDs, but never on the user's input desktop.
            let desk = CreateDesktopW(w!("MacDesktopDockTest"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None).unwrap();
            SetThreadDesktop(desk).unwrap();
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            crate::ui::register_class();
            let gpu = Gpu::new().unwrap();
            let mut d = Dock::new(&gpu);
            let r = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
            d.place(&gpu, &Mon { rc: r, work: r, primary: true, scale: 1.0 });
            d.win.show(true);
            d.win.set_through(false);
            d.reveal_at = Some(0.0);
            d.pressed = Some("old".into());
            d.set_mode(Mode::Game);
            for _ in 0..3 {
                d.pointer(960, 1079, &mut vec![]);
                d.bounce("test");
                d.tick();
                assert!(!IsWindowVisible(d.win.hwnd).as_bool());
                assert!(d.win.through && d.pressed.is_none() && d.reveal_at.is_none());
                assert!(!d.animating());
            }
            d.set_mode(Mode::Invoked);
            d.pointer(50, 50, &mut vec![]);
            d.tick();
            assert!(IsWindowVisible(d.win.hwnd).as_bool() && d.visible());
            assert!(d.hide_at.is_none());
            // The window normally ignores activation by a mouse click. A deliberate
            // activation must still route Escape and Down to this window.
            let _ = SetActiveWindow(d.win.hwnd);
            let _ = SetFocus(Some(d.win.hwnd));
            assert_eq!(GetFocus(), d.win.hwnd);
            d.set_mode(Mode::Game);
            assert!(!d.visible() && d.win.through);
            d.set_mode(Mode::Desktop);
            d.pointer(960, 1079, &mut vec![]);
            assert!(d.reveal_at.is_some());
            d.autohide = false;
            d.set_mode(Mode::Game);
            d.tick();
            assert!(!d.visible());
            d.set_mode(Mode::Desktop);
            assert!(d.shown);
            let _ = DestroyWindow(d.win.hwnd);
        }
    }
}
