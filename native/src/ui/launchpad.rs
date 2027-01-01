// Launchpad: every app on a frosted full-screen sheet, in pages of 7 x 5. Type to search,
// wheel / arrows / dots to change page, click an icon to open, click outside to leave.
// The Windows key opens it (it stands in for the Start menu).
use super::*;
use crate::app::{Act, State};
use crate::gfx::{Align, Glass, R};
use crate::sys::apps::Apps;
use crate::util::{approach, now};

const COLS: usize = 7;
const ROWS: usize = 5;

#[derive(Clone)]
struct AppIcon {
    id: String,
    name: String,
    icon: String,
}

#[derive(Clone, PartialEq)]
enum H {
    App(usize),
    Dot(usize),
    Search,
}

pub struct Launchpad {
    pub win: Win,
    all: Vec<AppIcon>,
    shown_list: Vec<usize>,
    text: String,
    page: usize,
    offset: f32, // animated page position
    hits: Hits<H>,
    shown_at: f64,
    hiding_at: Option<f64>,
    hover: Option<usize>,
    pressed: Option<usize>,
    sel: Option<usize>,
    last_t: f64,
    wheel_acc: f32,
    wheel_at: f64,
}

impl Launchpad {
    pub fn new(gpu: &Gpu) -> Launchpad {
        Launchpad { win: Win::new(gpu, Style::Popup, "Launchpad"), all: vec![], shown_list: vec![], text: String::new(), page: 0, offset: 0.0, hits: Hits::default(), shown_at: 0.0, hiding_at: None, hover: None, pressed: None, sel: None, last_t: now(), wheel_acc: 0.0, wheel_at: 0.0 }
    }
    pub fn count(&self) -> usize {
        self.all.len()
    }
    /// Where the pictures of its first page come from.
    pub fn first_page(&self) -> impl Iterator<Item = &String> {
        self.all.iter().take(COLS * ROWS).map(|a| &a.icon)
    }
    pub fn set_apps(&mut self, apps: &Apps) {
        let mut v: Vec<AppIcon> = apps.index.iter().filter(|a| !a.name.is_empty()).map(|a| AppIcon { id: a.id.clone(), name: a.name.clone(), icon: a.icon_src.clone() }).collect();
        v.sort_by_key(|a| a.name.to_lowercase());
        v.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
        self.all = v;
        self.filter();
    }
    fn filter(&mut self) {
        let q = self.text.trim().to_lowercase();
        if q.is_empty() {
            self.shown_list = (0..self.all.len()).collect();
        } else {
            let mut f: Vec<(i32, usize)> = self.all.iter().enumerate().map(|(i, a)| (super::spotlight::score(&a.name, &q), i)).filter(|x| x.0 > 0).collect();
            f.sort_by(|a, b| b.0.cmp(&a.0));
            self.shown_list = f.into_iter().map(|x| x.1).collect();
        }
        self.page = 0;
        self.offset = 0.0;
        self.sel = if q.is_empty() { None } else { Some(0) };
        self.win.dirty = true;
    }
    fn pages(&self) -> usize {
        self.shown_list.len().div_ceil(COLS * ROWS).max(1)
    }
    pub fn animating(&self) -> bool {
        self.win.shown && (now() - self.shown_at < 0.25 || self.hiding_at.is_some() || (self.offset - self.page as f32).abs() > 0.001)
    }
    pub fn show(&mut self, gpu: &Gpu, m: &Mon) {
        self.text.clear();
        self.filter();
        let wd = (m.rc.right - m.rc.left) as f32 / m.scale;
        let hd = (m.rc.bottom - m.rc.top) as f32 / m.scale;
        self.win.place(gpu, m.rc.left, m.rc.top, wd, hd, m.scale);
        self.shown_at = now();
        self.hiding_at = None;
        self.win.show(true);
    }
    pub fn hide(&mut self) {
        if self.win.shown && self.hiding_at.is_none() {
            self.hiding_at = Some(now());
            self.win.dirty = true;
        }
    }
    fn go(&mut self, page: isize) {
        let n = self.pages() as isize;
        let p = page.clamp(0, n - 1) as usize;
        if p != self.page {
            self.page = p;
            self.win.dirty = true;
        }
    }

    pub fn event(&mut self, ev: &Ev, apps: &Apps, acts: &mut Vec<Act>) {
        let _ = apps;
        match *ev {
            Ev::Active(_, false) => self.hide(),
            Ev::Char(_, c) => {
                if c == '\u{8}' {
                    self.text.pop();
                } else if !c.is_control() && self.text.chars().count() < 60 {
                    self.text.push(c);
                } else {
                    return;
                }
                self.filter();
            }
            Ev::Key(_, vk, true) => match vk {
                0x1b => {
                    if self.text.is_empty() {
                        self.hide();
                    } else {
                        self.text.clear();
                        self.filter();
                    }
                }
                0x25 if self.text.is_empty() => self.go(self.page as isize - 1),
                0x27 if self.text.is_empty() => self.go(self.page as isize + 1),
                0x25 | 0x27 | 0x26 | 0x28 => {
                    let n = self.shown_list.len();
                    if n > 0 {
                        let s = self.sel.unwrap_or(0) as isize;
                        let d: isize = match vk {
                            0x25 => -1,
                            0x27 => 1,
                            0x26 => -(COLS as isize),
                            _ => COLS as isize,
                        };
                        self.sel = Some((s + d).clamp(0, n as isize - 1) as usize);
                        self.page = self.sel.unwrap() / (COLS * ROWS);
                        self.win.dirty = true;
                    }
                }
                0x0d => {
                    if let Some(i) = self.sel.or(if self.shown_list.is_empty() { None } else { Some(0) }) {
                        if let Some(&ai) = self.shown_list.get(i) {
                            acts.push(Act::LaunchIndex(self.all[ai].id.clone()));
                            self.hide();
                        }
                    }
                }
                _ => {}
            },
            Ev::Wheel(_, d) => {
                let t = now();
                if t - self.wheel_at > 0.35 {
                    self.wheel_acc = 0.0;
                }
                self.wheel_at = t;
                self.wheel_acc += d;
                if self.wheel_acc.abs() >= 1.0 {
                    let dir = if self.wheel_acc < 0.0 { 1 } else { -1 };
                    self.wheel_acc = 0.0;
                    self.go(self.page as isize + dir);
                }
            }
            Ev::Move(_, x, y) => {
                let h = match self.hits.at(x, y) {
                    Some(H::App(i)) => Some(i),
                    _ => None,
                };
                if h != self.hover {
                    self.hover = h;
                    self.win.dirty = true;
                }
            }
            Ev::Down(_, x, y, 0) => match self.hits.at(x, y) {
                Some(H::App(i)) => {
                    self.pressed = Some(i);
                    self.win.dirty = true;
                }
                Some(H::Dot(p)) => self.go(p as isize),
                Some(H::Search) => {}
                None => self.hide(),
            },
            Ev::Up(_, x, y, 0) => {
                let p = self.pressed.take();
                self.win.dirty = true;
                if let (Some(H::App(i)), Some(pi)) = (self.hits.at(x, y), p) {
                    if i == pi {
                        if let Some(&ai) = self.shown_list.get(i) {
                            acts.push(Act::LaunchIndex(self.all[ai].id.clone()));
                            self.hide();
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub fn paint(&mut self, gpu: &Gpu, st: &State, imgs: &mut IconImages, icons: &mut crate::sys::icons::Icons) {
        let t = now();
        let dt = ((t - self.last_t) as f32).clamp(0.0, 0.1);
        self.last_t = t;
        self.offset = approach(self.offset, self.page as f32, 14.0, dt);
        if (self.offset - self.page as f32).abs() < 0.001 {
            self.offset = self.page as f32;
        }
        let mut k = ((t - self.shown_at) / 0.22).clamp(0.0, 1.0) as f32;
        if let Some(h) = self.hiding_at {
            let e = ((t - h) / 0.16) as f32;
            if e >= 1.0 {
                self.hiding_at = None;
                self.win.show(false);
                return;
            }
            k = 1.0 - e;
        }
        let ease = 1.0 - (1.0 - k).powi(3);
        let (w, h) = (self.win.w as f32 / self.win.scale, self.win.h as f32 / self.win.scale);
        let dark = st.dark;
        let all = &self.all;
        let list = self.shown_list.clone();
        let text = self.text.clone();
        let offset = self.offset;
        let pages = self.pages();
        let page = self.page;
        let hover = self.hover;
        let pressed = self.pressed;
        let sel = self.sel;
        let hits = &mut self.hits;
        self.win.draw(gpu, dark, &mut |p| {
            hits.clear();
            p.alpha = ease;
            p.glass(R::new(0.0, 0.0, w, h), &Glass { radius: 0.5, band: 1.0, disp: 0.0, frost: 1.0, tint: if dark { C::rgba(10, 10, 14, 0.42) } else { C::rgba(30, 30, 40, 0.28) }, rim: 0.0, shadow: 0.0, shadow_blur: 0.0, shadow_y: 0.0, opacity: 1.0, pointer: None });
            // search field
            let sw = 250.0;
            let sr = R::new((w - sw) / 2.0, 46.0, sw, 30.0);
            p.rrect(sr, 9.0, C::white(0.16));
            p.rrect_stroke(sr.inset(0.25), 9.0, 0.5, C::white(0.28));
            hits.add(sr, H::Search);
            let (_, fh) = p.gpu.measure("Ag", 14.0, 400);
            if text.is_empty() {
                let label = "Search";
                let lw = p.gpu.measure(label, 14.0, 400).0;
                let gx = sr.cx() - (lw + 22.0) / 2.0;
                p.svg(st.svgs.g("search"), R::new(gx, sr.y + 7.5, 15.0, 15.0), C::white(0.7));
                p.text(label, gx + 22.0, sr.y + (sr.h - fh) / 2.0, 14.0, 400, C::white(0.7), 0.0);
            } else {
                p.svg(st.svgs.g("search"), R::new(sr.x + 10.0, sr.y + 7.5, 15.0, 15.0), C::white(0.8));
                let tw = p.text(&text, sr.x + 32.0, sr.y + (sr.h - fh) / 2.0, 14.0, 400, C::white(1.0), sw - 44.0);
                p.fill(R::new(sr.x + 33.0 + tw, sr.y + 7.0, 1.4, 16.0), C::white(0.9));
            }
            // the grid
            let top = 116.0;
            let bottom = h - 90.0;
            let side = (w * 0.1).max(60.0);
            let cw = (w - side * 2.0) / COLS as f32;
            let ch = (bottom - top) / ROWS as f32;
            let icon = (cw.min(ch) * 0.62).clamp(48.0, 112.0);
            let zoom = 0.94 + 0.06 * ease;
            let per = COLS * ROWS;
            for (slot, &ai) in list.iter().enumerate() {
                let pg = slot / per;
                let px = (pg as f32 - offset) * w;
                if px.abs() >= w {
                    continue;
                }
                let k = slot % per;
                let (col, row) = (k % COLS, k / COLS);
                let cx = px + side + cw * (col as f32 + 0.5);
                let cy = top + ch * row as f32 + ch * 0.42;
                let cxz = w / 2.0 + (cx - w / 2.0) * zoom;
                let cyz = h / 2.0 + (cy - h / 2.0) * zoom;
                let s = icon * zoom;
                let ir = R::new(cxz - s / 2.0, cyz - s / 2.0, s, s);
                let a = &all[ai];
                if sel == Some(slot) {
                    p.rrect(ir.inset(-10.0), 22.0, C::white(0.16));
                }
                let look = art::Look { press: if pressed == Some(slot) { 1.0 } else { 0.0 }, dark: true, ..Default::default() };
                match imgs.get(p.gpu, icons, &a.icon) {
                    Some(img) => art::draw_icon(p, img, ir, &look),
                    None => generic_icon(p, ir, &a.name),
                }
                let lr = R::new(cxz - cw / 2.0 + 6.0, ir.b() + 8.0, cw - 12.0, 18.0);
                p.text_al(&a.name, lr.x, lr.y + 0.8, 13.0, 500, C::black(0.35), lr.w, Align::Center);
                p.text_al(&a.name, lr.x, lr.y, 13.0, 500, C::white(if hover == Some(slot) { 1.0 } else { 0.94 }), lr.w, Align::Center);
                if px.abs() < 1.0 {
                    hits.add(R::new(cxz - cw / 2.0, ir.y - 8.0, cw, ir.h + 36.0), H::App(slot));
                }
            }
            if list.is_empty() {
                p.text_al("No Results", 0.0, h / 2.0 - 20.0, 22.0, 500, C::white(0.7), w, Align::Center);
            }
            // page dots
            if pages > 1 {
                let dw = 18.0;
                let x0 = w / 2.0 - dw * pages as f32 / 2.0;
                for i in 0..pages {
                    let cx = x0 + dw * (i as f32 + 0.5);
                    p.circle(cx, h - 50.0, 4.0, C::white(if i == page { 0.95 } else { 0.35 }));
                    hits.add(R::new(cx - dw / 2.0, h - 62.0, dw, 24.0), H::Dot(i));
                }
            }
        });
    }
}
