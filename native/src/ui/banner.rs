// Mac-style notification banners: glass cards that slide in at the top right of the main
// display, under the menu bar, stay a few seconds (longer while the pointer is on them)
// and slide away. Up to three at a time, the newest on top. A click opens the app it is from,
// the cross on the corner puts it away.
use super::*;
use crate::app::State;
use crate::gfx::{Align, Glass, R};

const CARD_W: f32 = 344.0;
const CARD_H: f32 = 74.0;
const GAP: f32 = 8.0;
const PAD: f32 = 14.0; // room around the cards for the shadow
const MAX: usize = 3;
const STAY: f64 = 6.0;
const SLIDE: f64 = 0.32;

pub struct Note {
    pub app: String,
    /// the app's AppUserModelID, to open it; "" = nothing to open
    pub id: String,
    /// where its icon comes from (see sys::icons)
    pub icon: Option<String>,
    pub title: String,
    pub body: String,
    born: f64,
    until: f64,
    gone: Option<f64>,
}

pub struct Banners {
    pub win: Win,
    notes: Vec<Note>,
    hits: Hits<usize>,
    hover: Option<usize>,
    pub on: bool,
}

fn ease(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

impl Banners {
    pub fn new(gpu: &Gpu) -> Banners {
        Banners { win: Win::new(gpu, Style::Bar, "Notifications"), notes: vec![], hits: Hits::default(), hover: None, on: true }
    }

    pub fn push(&mut self, app: &str, id: &str, icon: Option<String>, title: &str, body: &str, t: f64) {
        // the same text again (an app updating its toast) only renews the one there
        if let Some(n) = self.notes.iter_mut().find(|n| n.gone.is_none() && n.app == app && n.title == title) {
            n.body = body.to_string();
            n.until = t + STAY;
            self.win.dirty = true;
            return;
        }
        self.notes.insert(0, Note { app: app.into(), id: id.into(), icon, title: title.into(), body: body.into(), born: t, until: t + STAY, gone: None });
        // too many: the oldest leave
        let live: Vec<usize> = (0..self.notes.len()).filter(|&i| self.notes[i].gone.is_none()).collect();
        for &i in live.iter().skip(MAX) {
            self.notes[i].gone = Some(t);
        }
        self.win.dirty = true;
    }

    pub fn dismiss_all(&mut self) {
        self.notes.clear();
        self.hover = None;
        self.win.show(false);
    }

    pub fn animating(&self) -> bool {
        !self.notes.is_empty()
    }

    /// Place the stack under the menu bar of display `m`; grow and shrink with the cards.
    pub fn place(&mut self, gpu: &Gpu, m: &Mon, bar_h: f32) {
        let n = self.notes.len().clamp(1, MAX + 1) as f32;
        let h = PAD * 2.0 + n * CARD_H + (n - 1.0) * GAP;
        let w = CARD_W + PAD * 2.0;
        let x = m.rc.right - (w * m.scale).round() as i32;
        let y = m.rc.top + ((bar_h + 2.0) * m.scale).round() as i32;
        self.win.place(gpu, x, y, w, h, m.scale);
    }

    pub fn tick(&mut self, t: f64) {
        if self.notes.is_empty() {
            if self.win.shown {
                self.win.show(false);
            }
            return;
        }
        for (i, n) in self.notes.iter_mut().enumerate() {
            if n.gone.is_none() {
                if self.hover == Some(i) {
                    n.until = n.until.max(t + 2.0);
                } else if t >= n.until {
                    n.gone = Some(t);
                }
            }
        }
        let before = self.notes.len();
        self.notes.retain(|n| n.gone.map(|g| t - g < SLIDE).unwrap_or(true));
        if self.notes.len() != before {
            self.hover = None;
        }
        if !self.win.shown && !self.notes.is_empty() {
            self.win.show(true);
            self.win.raise();
        }
        self.win.dirty = true;
    }

    /// Returns the id of the app to open, when a card was clicked.
    pub fn event(&mut self, ev: &Ev, t: f64) -> Option<String> {
        let mut open = None;
        match *ev {
            Ev::Move(_, x, y) => {
                let h = self.hits.at(x, y);
                if h != self.hover {
                    self.hover = h;
                    self.win.dirty = true;
                }
            }
            Ev::Leave(_) => {
                self.hover = None;
                self.win.dirty = true;
            }
            Ev::Down(_, x, y, b) => {
                if let Some(i) = self.hits.at(x, y) {
                    let r = self.hits.rect_of(|&h| h == i).unwrap_or(R::new(0.0, 0.0, 0.0, 0.0));
                    let cross = x < r.x + 20.0 && y < r.y + 20.0;
                    if let Some(n) = self.notes.get_mut(i) {
                        n.gone.get_or_insert(t);
                        if b == 0 && !cross && !n.id.is_empty() {
                            open = Some(n.id.clone());
                        }
                    }
                    self.win.dirty = true;
                }
            }
            _ => {}
        }
        open
    }

    pub fn paint(&mut self, gpu: &Gpu, st: &State, imgs: &mut IconImages, icons: &mut crate::sys::icons::Icons, t: f64) {
        let dark = st.dark;
        let lg = st.liquid_glass;
        let th = Theme { dark };
        let notes = &self.notes;
        let hover = self.hover;
        let hits = &mut self.hits;
        self.win.draw(gpu, dark, &mut |p| {
            hits.clear();
            let mut y = PAD;
            for (i, n) in notes.iter().enumerate() {
                // in from the right edge, out the same way
                let come = ease((t - n.born) / SLIDE);
                let go = n.gone.map(|g| ease((t - g) / SLIDE)).unwrap_or(0.0);
                let off = ((1.0 - come) + go) as f32 * (CARD_W + PAD * 2.0);
                let r = R::new(PAD + off, y, CARD_W, CARD_H);
                let a = (1.0 - go as f32).clamp(0.0, 1.0);
                p.alpha = a;
                let tint = th.menu_tint();
                p.glass(r, &Glass { radius: 18.0, band: 12.0, disp: if lg { 22.0 } else { 0.0 }, frost: if lg { 0.55 } else { 0.9 }, tint, rim: 1.0, shadow: 0.28, shadow_blur: 14.0, shadow_y: 6.0, opacity: 1.0, pointer: None });
                p.rrect_stroke(r.inset(0.25), 18.0, 0.5, if dark { C::white(0.18) } else { C::black(0.12) });
                // the app's mark: its initial on a colour of its own
                let ic = R::new(r.x + 12.0, r.y + 13.0, 34.0, 34.0);
                if let Some(img) = n.icon.as_ref().and_then(|s| imgs.get(gpu, icons, s)) {
                    art::draw_icon(p, img, ic.inset(-2.0), &art::Look { dark, ..Default::default() });
                } else {
                let hue = n.app.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 6;
                let cols = [("#0a84ff", "#5e5ce6"), ("#30d158", "#00a86b"), ("#ff9f0a", "#ff375f"), ("#bf5af2", "#5e5ce6"), ("#64d2ff", "#0a84ff"), ("#ff453a", "#ff9f0a")];
                let (c1, c2) = cols[hue as usize];
                p.gradient_rrect(ic, 8.0, C::hex(c1), C::hex(c2));
                let initial: String = n.app.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                p.text_in(&initial, ic, 17.0, 700, C::white(1.0), Align::Center);
                }
                let tx = ic.r() + 11.0;
                let tw = r.r() - tx - 12.0;
                p.text_in(&n.app.to_uppercase(), R::new(tx, r.y + 9.0, tw - 40.0, 14.0), 10.5, 600, th.text2(), Align::Left);
                p.text_in("now", R::new(r.r() - 52.0, r.y + 9.0, 40.0, 14.0), 11.0, 400, th.text2(), Align::Right);
                p.text_in(&n.title, R::new(tx, r.y + 25.0, tw, 18.0), 13.2, 650, th.text(), Align::Left);
                let body = n.body.replace('\n', " · ");
                p.text_in(&body, R::new(tx, r.y + 44.0, tw, 18.0), 12.8, 400, th.text(), Align::Left);
                // the close button, on the corner, while the pointer is on the card
                if hover == Some(i) && n.gone.is_none() {
                    let cr = R::new(r.x - 6.0, r.y - 6.0, 20.0, 20.0);
                    p.rrect(cr, 10.0, if dark { C::hex("#3a3a3c") } else { C::white(1.0) });
                    p.rrect_stroke(cr.inset(0.25), 10.0, 0.5, th.border());
                    p.text_in("✕", cr, 9.5, 700, th.text2(), Align::Center);
                }
                p.alpha = 1.0;
                if n.gone.is_none() {
                    hits.add(R::new(r.x - 6.0, r.y - 6.0, r.w + 6.0, r.h + 6.0), i);
                }
                y += CARD_H + GAP;
            }
        });
    }
}
