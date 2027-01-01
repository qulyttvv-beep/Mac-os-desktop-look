// The menu bar: Apple-style logo menu, the app in front and its menus on the left; the icons
// of other programs (what sits beside the Windows clock), the keyboard language, battery,
// network, Spotlight, Control Center and the clock on the right. Transparent with a soft
// gradient (Liquid Glass look); text turns dark over a light wallpaper.
use super::*;
use crate::app::{Act, State};
use crate::gfx::{Align, R};
use crate::sys::tray::Extra;
use crate::util::now;

pub const H: f32 = 28.0;

#[derive(Clone, PartialEq, Debug)]
pub enum Item {
    Menu(String), // logo, app, menu:File, input, battery, wifi, control, clock
    Spotlight,
    Extra(u64), // another program's icon
    More,       // the rest of them
}

/// Room for one icon of another program.
const EXTRA_W: f32 = 25.0;
/// With more than this many, only the ones the owner always shows are out at first.
const FEW: usize = 4;

pub struct MenuBar {
    pub win: Win,
    hits: Hits<Item>,
    pub open: Option<String>,
    hover_sent: Option<String>,
    pub on_light: bool,
    pub mon: usize,
    more: bool,
    more_until: f64,
    over: Option<u64>,
    pressed: Option<u64>,
    imgs: HashMap<u64, (u64, bool, Image)>,
}

impl MenuBar {
    pub fn new(gpu: &Gpu) -> MenuBar {
        MenuBar { win: Win::new(gpu, Style::Bar, "Menu Bar"), hits: Hits::default(), open: None, hover_sent: None, on_light: false, mon: 0, more: false, more_until: 0.0, over: None, pressed: None, imgs: HashMap::new() }
    }

    pub fn place(&mut self, gpu: &Gpu, m: &Mon) {
        self.win.place(gpu, m.rc.left, m.rc.top, (m.rc.right - m.rc.left) as f32 / m.scale, H, m.scale);
        // App::check_fullscreen decides visibility after all displays are placed.
    }

    /// The anchor (screen px) under a menu: its left edge, or right edge for the right side.
    fn anchor(&self, kind: &str) -> (i32, bool) {
        let r = self.hits.rect_of(|a| *a == Item::Menu(kind.to_string())).unwrap_or(R::new(0.0, 0.0, 0.0, 0.0));
        let right = matches!(kind, "input" | "battery" | "wifi" | "control" | "clock");
        let x = if right { r.r() } else { r.x };
        (self.win.x + (x * self.win.scale) as i32, right)
    }
    pub fn bottom(&self) -> i32 {
        self.win.y + self.win.h
    }

    /// Where each program's icon is, screen px (behind the chevron: where that is).
    pub fn places(&self, extras: &[Extra]) -> Vec<(u64, RECT)> {
        let rc = |r: R| {
            let s = self.win.scale;
            RECT { left: self.win.x + (r.x * s) as i32, top: self.win.y, right: self.win.x + (r.r() * s) as i32, bottom: self.bottom() }
        };
        let more = self.hits.rect_of(|a| *a == Item::More);
        extras.iter().filter_map(|e| Some((e.key, rc(self.hits.rect_of(|a| *a == Item::Extra(e.key)).or(more)?)))).collect()
    }

    /// All the icons, or only the ones that are always out.
    pub fn show_more(&mut self, on: bool) {
        self.more = on;
        self.more_until = now() + 12.0;
        self.win.dirty = true;
    }

    /// Put the rest of the icons away again once nobody uses them.
    pub fn tick(&mut self) {
        if self.more && now() > self.more_until {
            self.more = false;
            self.win.dirty = true;
        }
    }

    pub fn event(&mut self, ev: &Ev, acts: &mut Vec<Act>) {
        if matches!(ev, Ev::Move(..) | Ev::Down(..)) {
            self.more_until = now() + 12.0;
        }
        match *ev {
            Ev::Up(_, _, _, b) => {
                if let Some(key) = self.pressed.take() {
                    acts.push(Act::Extra { key, button: Some(b), down: false, mon: self.mon });
                }
            }
            Ev::Middle(_, x, _, down) => {
                if let Some(Item::Extra(key)) = self.item_at(x) {
                    acts.push(Act::Extra { key, button: Some(2), down, mon: self.mon });
                }
            }
            Ev::Leave(_) => {
                if self.over.take().is_some() {
                    acts.push(Act::Extra { key: 0, button: None, down: false, mon: self.mon });
                }
            }
            Ev::Down(_, x, _, b) if matches!(self.item_at(x), Some(Item::Extra(_))) => {
                if let Some(Item::Extra(key)) = self.item_at(x) {
                    self.pressed = Some(key);
                    acts.push(Act::Extra { key, button: Some(b), down: true, mon: self.mon });
                }
            }
            Ev::Down(_, x, _, 0) => {
                match self.item_at(x) {
                    Some(Item::More) => {
                        self.show_more(!self.more);
                        acts.push(Act::ClosePopup);
                    }
                    Some(Item::Extra(_)) => {}
                    Some(Item::Spotlight) => acts.push(Act::Open("spotlight".into())),
                    Some(Item::Menu(k)) => {
                        let (ax, right) = self.anchor(&k);
                        acts.push(Act::ToggleMenu { kind: k, x: ax, y: self.bottom(), right, mon: self.mon });
                    }
                    None => {}
                }
            }
            Ev::Move(_, x, _) => {
                let over = match self.item_at(x) {
                    Some(Item::Extra(k)) => Some(k),
                    _ => None,
                };
                if over.is_some() || self.over.is_some() {
                    acts.push(Act::Extra { key: over.unwrap_or(0), button: None, down: false, mon: self.mon });
                }
                self.over = over;
                if self.open.is_some() {
                    if let Some(Item::Menu(k)) = self.item_at(x) {
                        if Some(&k) != self.open.as_ref() && Some(&k) != self.hover_sent.as_ref() {
                            self.hover_sent = Some(k.clone());
                            let (ax, right) = self.anchor(&k);
                            acts.push(Act::HoverMenu { kind: k, x: ax, y: self.bottom(), right, mon: self.mon });
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub fn set_open(&mut self, k: Option<String>) {
        if k != self.open {
            self.open = k;
            self.hover_sent = None;
            self.win.dirty = true;
        }
    }

    /// The whole height is clickable, and a few px between items are forgiven.
    fn item_at(&self, x: f32) -> Option<Item> {
        let mut best = None;
        let mut bd = 8.0;
        for (r, a) in &self.hits.list {
            let d = if x < r.x { r.x - x } else if x > r.r() { x - r.r() } else { 0.0 };
            if d < bd {
                bd = d;
                best = Some(a.clone());
            }
        }
        best
    }

    pub fn paint(&mut self, gpu: &Gpu, st: &State) {
        let lum = gpu.backdrop_luma(self.win.x as f32, self.win.y as f32, self.win.w as f32, self.win.h as f32 * 1.4);
        let on_light = lum.map(|l| l > 0.62).unwrap_or(!st.dark);
        self.on_light = on_light;
        let dark = st.dark;
        let open = self.open.clone();
        let hits = &mut self.hits;
        let lg = st.liquid_glass;
        // the pictures of other programs' icons, in the bar's own colour where they are glyphs
        self.imgs.retain(|k, _| st.extras.iter().any(|e| e.key == *k));
        for e in &st.extras {
            if self.imgs.get(&e.key).map(|i| (i.0, i.1) != (e.seq, on_light)).unwrap_or(true) {
                if let Some(i) = extra_image(gpu, e, on_light) {
                    self.imgs.insert(e.key, (e.seq, on_light, i));
                }
            }
        }
        let imgs = &self.imgs;
        let few = st.extras.len() <= FEW;
        let more = self.more && !few;
        self.win.draw(gpu, dark, &mut |p| {
            hits.clear();
            let fg = if on_light { C::hex("#141414") } else { C::white(1.0) };
            let w = p.w;
            // the bar: a soft gradient from the top
            if lg {
                let top = if on_light { C::white(0.3) } else { C::black(0.22) };
                p.gradient_rrect(R::new(0.0, 0.0, w, H), 0.0, top, top.alpha(0.0));
            } else {
                let tint = if on_light { C::white(0.34) } else { C::black(0.18) };
                p.fill(R::new(0.0, 0.0, w, H), tint);
            }
            let item_h = 22.0;
            let iy = (H - item_h) / 2.0;
            let radius = if lg { 8.0 } else { 5.0 };
            let active_bg = |p: &mut Paint, r: R| {
                if on_light {
                    p.rrect(r, radius, C::white(0.5));
                    p.rrect_stroke(r, radius, 0.5, C::black(0.1));
                } else {
                    p.rrect(r, radius, C::white(0.2));
                    p.rrect_stroke(r.inset(0.25), radius, 0.5, C::white(0.5));
                }
            };
            let shadow_text = |p: &mut Paint, s: &str, x: f32, size: f32, weight: u32, maxw: f32| -> f32 {
                let (_, th) = p.gpu.measure("Ag", size, weight);
                let y = (H - th) / 2.0;
                if !on_light {
                    p.text(s, x, y + 0.6, size, weight, C::black(0.18), maxw);
                }
                p.text(s, x, y, size, weight, fg, maxw)
            };
            // ---- left
            let mut x = 8.0;
            let mut item = |p: &mut Paint, kind: Item, wd: f32, x: &mut f32| -> R {
                let r = R::new(*x, iy, wd, item_h);
                if let Item::Menu(k) = &kind {
                    if open.as_deref() == Some(k.as_str()) {
                        active_bg(p, r);
                    }
                }
                hits.add(R::new(r.x, 0.0, r.w, H), kind);
                *x += wd;
                r
            };
            let r = item(p, Item::Menu("logo".into()), 35.0, &mut x);
            p.svg(st.svgs.g("logo"), R::new(r.x + 9.0, r.y + 3.5, 15.0, 15.0), fg);
            let name = st.fg_name.clone();
            let nw = p.gpu.measure(&name, 13.3, 700).0.min(260.0);
            let r = item(p, Item::Menu("app".into()), nw + 18.0, &mut x);
            shadow_text(p, &name, r.x + 9.0, 13.3, 700, 260.0);
            let menus: &[&str] = if st.fg_finder { &["File", "Edit", "View", "Go", "Window", "Help"] } else { &["File", "Edit", "View", "Window", "Help"] };
            for m in menus {
                let mw = p.gpu.measure(m, 13.3, 500).0;
                let r = item(p, Item::Menu(format!("menu:{m}")), mw + 18.0, &mut x);
                shadow_text(p, m, r.x + 9.0, 13.3, 500, 0.0);
            }
            // ---- right (laid out from the right edge)
            let mut rx = w - 10.0;
            let clock = st.clock.clone();
            let cw = p.gpu.measure(&clock, 13.3, 500).0;
            rx -= cw + 16.0;
            let rc = R::new(rx, iy, cw + 16.0, item_h);
            if open.as_deref() == Some("clock") {
                active_bg(p, rc);
            }
            hits.add(R::new(rc.x, 0.0, rc.w, H), Item::Menu("clock".into()));
            shadow_text(p, &clock, rc.x + 8.0, 13.3, 500, 0.0);
            let icon_item = |p: &mut Paint, hits: &mut Hits<Item>, kind: Item, glyph: &str, rx: &mut f32| {
                *rx -= 30.0;
                let r = R::new(*rx, iy, 30.0, item_h);
                if let Item::Menu(k) = &kind {
                    if open.as_deref() == Some(k.as_str()) {
                        active_bg(p, r);
                    }
                }
                hits.add(R::new(r.x, 0.0, r.w, H), kind);
                if !on_light {
                    p.svg(glyph, R::new(r.x + 7.0, r.y + 3.6, 16.0, 16.0), C::black(0.15));
                }
                p.svg(glyph, R::new(r.x + 7.0, r.y + 3.0, 16.0, 16.0), fg);
            };
            icon_item(p, hits, Item::Menu("control".into()), st.svgs.g("control"), &mut rx);
            icon_item(p, hits, Item::Spotlight, st.svgs.g("search"), &mut rx);
            if st.settings["bagley"]["on"].as_bool().unwrap_or(true) {
                icon_item(p, hits, Item::Menu("bagley".into()), st.svgs.g("orb"), &mut rx);
            }
            let net = if st.wifi.has_wifi {
                if st.wifi.connected {
                    "wifi"
                } else {
                    "wifiOff"
                }
            } else if st.online {
                "ethernet"
            } else {
                "wifiOff"
            };
            icon_item(p, hits, Item::Menu("wifi".into()), st.svgs.g(net), &mut rx);
            if st.power.has_battery && st.show_battery {
                let pct = st.power.percent.map(|p| format!("{p}%")).unwrap_or_default();
                let tw = p.gpu.measure(&pct, 12.5, 500).0;
                let bw = tw + 25.0 + 5.0 + 14.0;
                rx -= bw;
                let r = R::new(rx, iy, bw, item_h);
                if open.as_deref() == Some("battery") {
                    active_bg(p, r);
                }
                hits.add(R::new(r.x, 0.0, r.w, H), Item::Menu("battery".into()));
                shadow_text(p, &pct, r.x + 7.0, 12.5, 500, 0.0);
                battery(p, r.x + 7.0 + tw + 5.0, r.y + 5.5, st.power.percent.unwrap_or(0) as f32, st.power.charging || st.power.plugged, fg);
            }
            if !st.input.is_empty() {
                let tw = p.gpu.measure(&st.input, 10.0, 700).0;
                let bw = (tw + 9.0).max(21.0);
                rx -= bw + 12.0;
                let r = R::new(rx, iy, bw + 12.0, item_h);
                if open.as_deref() == Some("input") {
                    active_bg(p, r);
                }
                hits.add(R::new(r.x, 0.0, r.w, H), Item::Menu("input".into()));
                let k = R::new(r.x + 6.0, r.y + 4.0, bw, 14.0);
                p.rrect(k, 3.5, fg.alpha(fg.a * 0.92));
                p.text_in(&st.input, k, 10.0, 700, if on_light { C::white(1.0) } else { C::hex("#1a1a1c") }, Align::Center);
            }
            // other programs' icons, as far as the menus on the left leave room
            let room = (((rx - x - 30.0) / EXTRA_W).max(0.0)) as usize;
            rx = rx.floor();
            for e in st.extras.iter().filter(|e| few || more || e.pinned).take(room) {
                rx -= EXTRA_W;
                hits.add(R::new(rx, 0.0, EXTRA_W, H), Item::Extra(e.key));
                if let Some((_, _, img)) = imgs.get(&e.key) {
                    p.image(img, R::new(rx + 4.0, iy + 3.0, 16.0, 16.0), 1.0);
                }
            }
            if !few && room > 0 {
                rx -= 18.0;
                hits.add(R::new(rx, 0.0, 18.0, H), Item::More);
                let (cx, cy, d) = (rx + 9.0, H / 2.0, if more { -2.2 } else { 2.2 });
                p.line(cx + d, cy - 4.2, cx - d, cy, 1.5, fg);
                p.line(cx - d, cy, cx + d, cy + 4.2, 1.5, fg);
            }
        });
    }
}

/// An icon as a picture; one that is a single colour takes the bar's.
fn extra_image(gpu: &Gpu, e: &Extra, on_light: bool) -> Option<Image> {
    let (w, h, px) = &*e.px;
    let fg = if on_light { 0x14u32 } else { 0xff };
    let out: Vec<u8> = px
        .chunks_exact(4)
        .flat_map(|p| {
            let a = p[3] as u32;
            let c = |v: u8| ((if e.mono { fg } else { v as u32 }) * a / 255) as u8;
            [c(p[0]), c(p[1]), c(p[2]), p[3]]
        })
        .collect();
    gpu.image_from_pixels(*w, *h, &out)
}

/// The battery glyph (25 x 12).
pub fn battery(p: &mut Paint, x: f32, y: f32, pct: f32, charging: bool, fg: C) {
    let w = (pct.clamp(0.0, 100.0) / 100.0 * 16.0).max(1.5);
    p.rrect_stroke(R::new(x + 0.6, y + 0.6, 21.0, 10.8), 3.2, 1.2, fg.alpha(fg.a * 0.45));
    let c = if pct <= 20.0 && !charging { C::hex("#ff3b30") } else { fg };
    p.rrect(R::new(x + 2.5, y + 2.5, w, 7.0), 1.6, c);
    p.rrect(R::new(x + 22.6, y + 4.2, 1.6, 3.6), 0.8, fg.alpha(fg.a * 0.45));
    if charging {
        p.text_in("⚡", R::new(x, y - 1.0, 22.0, 13.0), 9.0, 700, C::white(1.0), Align::Center);
    }
}
