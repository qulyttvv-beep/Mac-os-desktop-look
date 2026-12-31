// The menu bar: Apple-style logo menu, the app in front and its menus on the left;
// battery, network, Spotlight, Control Center and the clock on the right. Transparent
// with a soft gradient (Liquid Glass look); text turns dark over a light wallpaper.
use super::*;
use crate::app::{Act, State};
use crate::gfx::{Align, R};

pub const H: f32 = 28.0;

#[derive(Clone, PartialEq, Debug)]
pub enum Item {
    Menu(String), // logo, app, menu:File, battery, wifi, control, clock
    Spotlight,
}

pub struct MenuBar {
    pub win: Win,
    hits: Hits<Item>,
    pub open: Option<String>,
    hover_sent: Option<String>,
    pub on_light: bool,
    pub mon: usize,
}

impl MenuBar {
    pub fn new(gpu: &Gpu) -> MenuBar {
        MenuBar { win: Win::new(gpu, Style::Bar, "Menu Bar"), hits: Hits::default(), open: None, hover_sent: None, on_light: false, mon: 0 }
    }

    pub fn place(&mut self, gpu: &Gpu, m: &Mon) {
        self.win.place(gpu, m.rc.left, m.rc.top, (m.rc.right - m.rc.left) as f32 / m.scale, H, m.scale);
        // App::check_fullscreen decides visibility after all displays are placed.
    }

    /// The anchor (screen px) under a menu: its left edge, or right edge for the right side.
    fn anchor(&self, kind: &str) -> (i32, bool) {
        let r = self.hits.rect_of(|a| *a == Item::Menu(kind.to_string())).unwrap_or(R::new(0.0, 0.0, 0.0, 0.0));
        let right = matches!(kind, "battery" | "wifi" | "control" | "clock");
        let x = if right { r.r() } else { r.x };
        (self.win.x + (x * self.win.scale) as i32, right)
    }
    pub fn bottom(&self) -> i32 {
        self.win.y + self.win.h
    }

    pub fn event(&mut self, ev: &Ev, acts: &mut Vec<Act>) {
        match *ev {
            Ev::Down(_, x, _, 0) => {
                match self.item_at(x) {
                    Some(Item::Spotlight) => acts.push(Act::Open("spotlight".into())),
                    Some(Item::Menu(k)) => {
                        let (ax, right) = self.anchor(&k);
                        acts.push(Act::ToggleMenu { kind: k, x: ax, y: self.bottom(), right, mon: self.mon });
                    }
                    None => {}
                }
            }
            Ev::Move(_, x, _) => {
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
        });
    }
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
