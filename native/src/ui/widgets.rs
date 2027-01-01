// Desktop widgets (clock, weather, calendar, system, notes): small cards that live on the
// desktop, just above the icons. Drag one to move it (it snaps to a grid counted from the
// top-right corner); right-click for its menu. Positions are in DIPs from the primary
// display's top-left, the same as the Electron build stored them.
use super::*;
use crate::app::{Act, State};
use crate::gfx::{Align, Glass, R};
use crate::util::now;
use serde_json::Value;

const WPAD: f32 = 30.0;
const CELL: f32 = 164.0;
const PITCH: f32 = 180.0;
pub const NAMES: [&str; 5] = ["clock", "weather", "calendar", "system", "notes"];

fn size_of(name: &str) -> (f32, f32) {
    match name {
        "calendar" | "system" => (344.0, 164.0),
        _ => (164.0, 164.0),
    }
}

struct Widget {
    name: &'static str,
    win: Win,
    x: f32,
    y: f32,
}

struct Drag {
    i: usize,
    start: (i32, i32),
    win0: (i32, i32),
    moved: bool,
}

pub struct Widgets {
    list: Vec<Widget>,
    drag: Option<Drag>,
    notes: String,
    city: String,
    editing: Option<&'static str>,
    focused: Option<&'static str>,
    last_glass: f64,
    day: u16,
    origin: (i32, i32),
}

impl Widgets {
    pub fn new() -> Widgets {
        Widgets { list: vec![], drag: None, notes: String::new(), city: String::new(), editing: None, focused: None, last_glass: 0.0, day: 0, origin: (0, 0) }
    }

    fn pos_px(&self, x: f32, y: f32) -> (i32, i32, f32) {
        let sx = self.origin.0 + x as i32;
        let sy = self.origin.1 + y as i32;
        let s = monitor_scale_at(sx, sy);
        (self.origin.0 + (x * s) as i32 - (WPAD * s) as i32, self.origin.1 + (y * s) as i32 - (WPAD * s) as i32, s)
    }

    pub fn configure(&mut self, gpu: &Gpu, st: &State, mons: &[Mon]) {
        if let Some(p) = mons.first() {
            self.origin = (p.rc.left, p.rc.top);
        }
        let cfg = &st.settings["widgets"];
        self.notes = cfg["notes"]["text"].as_str().unwrap_or("").to_string();
        let defaults = self.arrange(mons, &st.settings);
        for name in NAMES {
            let on = cfg[name]["on"].as_bool().unwrap_or(true);
            let idx = self.list.iter().position(|w| w.name == name);
            if !on {
                if let Some(i) = idx {
                    let w = self.list.remove(i);
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(w.win.hwnd);
                    }
                }
                continue;
            }
            let (x, y) = match (cfg[name]["x"].as_f64(), cfg[name]["y"].as_f64()) {
                (Some(x), Some(y)) => (x as f32, y as f32),
                _ => defaults.iter().find(|d| d.0 == name).map(|d| (d.1 as f32, d.2 as f32)).unwrap_or((100.0, 100.0)),
            };
            let i = match idx {
                Some(i) => i,
                None => {
                    let style = if matches!(name, "notes" | "weather") { Style::DesktopKb } else { Style::Desktop };
                    self.list.push(Widget { name, win: Win::new(gpu, style, "Widget"), x, y });
                    self.list.len() - 1
                }
            };
            let (px, py, s) = self.pos_px(x, y);
            let (w, h) = size_of(name);
            let wd = &mut self.list[i];
            wd.x = x;
            wd.y = y;
            if self.drag.as_ref().map(|d| d.i == i).unwrap_or(false) {
                continue;
            }
            wd.win.place(gpu, px, py, w + WPAD * 2.0, h + WPAD * 2.0, s);
            let was = wd.win.shown;
            wd.win.show(true);
            if !was {
                crate::sys::win::send_to_desktop(wd.win.hwnd);
            }
            wd.win.dirty = true;
        }
    }

    /// Self-test: the next paint of each widget goes to a PNG (never the note).
    pub fn capture_all(&mut self, out: &std::path::Path) {
        for w in &mut self.list {
            if w.name != "notes" {
                w.win.capture = Some(out.join(format!("ui-widget-{}.png", w.name)));
                w.win.dirty = true;
            } else {
                w.win.dirty = false;
            }
        }
    }

    pub fn restack(&mut self) {
        for w in &self.list {
            crate::sys::win::send_to_desktop(w.win.hwnd);
        }
    }
    pub fn owns(&self, h: HWND) -> bool {
        self.list.iter().any(|w| w.win.hwnd == h)
    }
    pub fn is_on(&self, name: &str) -> bool {
        self.list.iter().any(|w| w.name == name)
    }
    pub fn dirty(&mut self, name: &str) {
        for w in &mut self.list {
            if w.name == name {
                w.win.dirty = true;
            }
        }
    }
    pub fn dirty_all(&mut self) {
        for w in &mut self.list {
            w.win.dirty = true;
        }
    }
    pub fn animating(&self) -> bool {
        false
    }
    pub fn second(&mut self, _st: &State) {
        self.dirty("clock");
        let d = local_time().wDay;
        if d != self.day {
            self.day = d;
            self.dirty("calendar");
        }
    }
    pub fn backdrop_changed(&mut self, glass: bool) {
        if glass && now() - self.last_glass > 0.1 {
            self.last_glass = now();
            self.dirty_all();
        }
    }
    pub fn set_notes(&mut self, t: &str) {
        self.notes = t.to_string();
        self.dirty("notes");
    }
    pub fn edit(&mut self, name: &str) {
        if name == "weather" {
            self.editing = Some("weather");
            self.city.clear();
            if let Some(w) = self.list.iter().find(|w| w.name == "weather") {
                crate::sys::win::focus(w.win.hwnd);
            }
            self.dirty("weather");
        }
    }

    /// Default spots: packed into the top-right corner of the primary display.
    pub fn arrange(&self, mons: &[Mon], _settings: &Value) -> Vec<(String, i32, i32)> {
        let Some(p) = mons.first() else { return vec![] };
        let wd = (p.rc.right - p.rc.left) as f32 / p.scale;
        let r = wd - 24.0;
        let t = 28.0 + 22.0;
        let slot = |k: f32, cells: f32, row: f32| -> (i32, i32) { ((r - CELL - (k + cells - 1.0) * PITCH) as i32, (t + row * PITCH) as i32) };
        let mut out = vec![];
        let place = |n: &str, (x, y): (i32, i32), out: &mut Vec<(String, i32, i32)>| out.push((n.to_string(), x, y));
        place("weather", slot(0.0, 1.0, 0.0), &mut out);
        place("clock", slot(1.0, 1.0, 0.0), &mut out);
        place("calendar", slot(0.0, 2.0, 1.0), &mut out);
        place("system", slot(0.0, 2.0, 2.0), &mut out);
        place("notes", slot(0.0, 1.0, 3.0), &mut out);
        out
    }

    fn snap(&self, i: usize, mons: &[Mon]) -> (i32, i32) {
        let w = &self.list[i];
        let (cw, chh) = size_of(w.name);
        // the display under the card's centre (DIPs relative to the primary origin)
        let cx = self.origin.0 + w.x as i32 + cw as i32 / 2;
        let cy = self.origin.1 + w.y as i32 + chh as i32 / 2;
        let m = mons.iter().find(|m| cx >= m.rc.left && cx < m.rc.right && cy >= m.rc.top && cy < m.rc.bottom).or(mons.first()).copied();
        let Some(m) = m else { return (w.x as i32, w.y as i32) };
        let ox = (m.rc.left - self.origin.0) as f32;
        let oy = (m.rc.top - self.origin.1) as f32;
        let mw = (m.rc.right - m.rc.left) as f32 / m.scale;
        let mh = (m.rc.bottom - m.rc.top) as f32 / m.scale;
        let r = ox + mw - 24.0;
        let t = oy + 28.0 + 22.0;
        let cells = ((cw + 16.0) / PITCH).round();
        let k = ((r - CELL - w.x) / PITCH - (cells - 1.0)).round().max(0.0);
        let row = ((w.y - t) / PITCH).round().max(0.0);
        let x = (r - CELL - (k + cells - 1.0) * PITCH).clamp(ox + 8.0, ox + mw - cw - 8.0);
        let y = (t + row * PITCH).clamp(oy + 36.0, oy + mh - chh - 8.0);
        (x as i32, y as i32)
    }

    pub fn event(&mut self, gpu: &Gpu, ev: &Ev, mons: &[Mon], acts: &mut Vec<Act>) {
        let h = match ev {
            Ev::Move(h, ..) | Ev::Down(h, ..) | Ev::Up(h, ..) | Ev::Key(h, ..) | Ev::Char(h, ..) | Ev::Active(h, ..) | Ev::Leave(h) | Ev::Wheel(h, ..) => *h,
            _ => return,
        };
        let Some(i) = self.list.iter().position(|w| w.win.hwnd == h) else { return };
        let name = self.list[i].name;
        match *ev {
            Ev::Down(_, x, y, b) => {
                let card = R::new(WPAD, WPAD, size_of(name).0, size_of(name).1);
                if !card.has(x, y) {
                    return;
                }
                if b == 1 {
                    let (cx, cy) = crate::sys::win::cursor();
                    acts.push(Act::WidgetMenu { name: name.to_string(), x: cx, y: cy + 4 });
                    return;
                }
                // the notes text and the city field take the keyboard; everywhere else drags
                if name == "notes" && y > WPAD + 34.0 {
                    self.focused = Some("notes");
                    self.dirty("notes");
                    return;
                }
                if name == "weather" && self.editing == Some("weather") {
                    return;
                }
                let w = &self.list[i];
                self.drag = Some(Drag { i, start: crate::sys::win::cursor(), win0: (w.win.x, w.win.y), moved: false });
            }
            Ev::Move(..) => {
                if let Some(d) = &mut self.drag {
                    let (cx, cy) = crate::sys::win::cursor();
                    let (dx, dy) = (cx - d.start.0, cy - d.start.1);
                    if !d.moved && dx.abs() + dy.abs() < 4 {
                        return;
                    }
                    d.moved = true;
                    let (di, nx, ny) = (d.i, d.win0.0 + dx, d.win0.1 + dy);
                    let w = &mut self.list[di];
                    let (ww, hh, s) = (w.win.w as f32 / w.win.scale, w.win.h as f32 / w.win.scale, w.win.scale);
                    w.win.place(gpu, nx, ny, ww, hh, s);
                    w.x = ((nx - self.origin.0) as f32 + WPAD * s) / s;
                    w.y = ((ny - self.origin.1) as f32 + WPAD * s) / s;
                }
            }
            Ev::Up(_, _, _, 0) => {
                if let Some(d) = self.drag.take() {
                    if d.moved {
                        let (x, y) = self.snap(d.i, mons);
                        let n = self.list[d.i].name;
                        acts.push(Act::Set(format!("widgets.{n}.x"), serde_json::json!(x)));
                        acts.push(Act::Set(format!("widgets.{n}.y"), serde_json::json!(y)));
                    }
                }
            }
            Ev::Active(_, false) => {
                self.focused = None;
                if self.editing.is_some() && name == "weather" {
                    self.editing = None;
                }
                crate::sys::win::send_to_desktop(h);
                self.dirty(name);
            }
            Ev::Char(_, c) => {
                if name == "notes" && self.focused == Some("notes") {
                    let mut t = self.notes.clone();
                    match c {
                        '\u{8}' => {
                            t.pop();
                        }
                        '\r' => t.push('\n'),
                        c if !c.is_control() => t.push(c),
                        _ => return,
                    }
                    if t.chars().count() <= 20000 {
                        acts.push(Act::NotesText(t));
                    }
                } else if name == "weather" && self.editing == Some("weather") {
                    match c {
                        '\u{8}' => {
                            self.city.pop();
                        }
                        '\r' => {
                            let c = self.city.trim().to_string();
                            self.editing = None;
                            if !c.is_empty() {
                                acts.push(Act::WeatherCity(c));
                            }
                        }
                        '\u{1b}' => self.editing = None,
                        c if !c.is_control() && self.city.len() < 60 => self.city.push(c),
                        _ => return,
                    }
                    self.dirty("weather");
                }
            }
            Ev::Key(_, 0x1b, true) => {
                self.focused = None;
                self.editing = None;
                self.dirty(name);
            }
            _ => {}
        }
    }

    pub fn paint(&mut self, gpu: &Gpu, st: &State) -> bool {
        let mut any = false;
        let glass = st.widget_glass;
        let lg = st.liquid_glass;
        let notes = self.notes.clone();
        let focused = self.focused;
        let editing = self.editing;
        let city_text = self.city.clone();
        for w in &mut self.list {
            if !w.win.dirty || !w.win.shown {
                continue;
            }
            any = true;
            let name = w.name;
            let (cw, ch) = size_of(name);
            let card = R::new(WPAD, WPAD, cw, ch);
            let dark = st.dark;
            w.win.draw(gpu, dark, &mut |p| {
                if glass {
                    p.glass(card, &Glass { radius: 24.0, band: 16.0, disp: if lg { 30.0 } else { 0.0 }, frost: if lg { 0.45 } else { 0.85 }, tint: C::black(0.2), rim: 1.0, shadow: 0.22, shadow_blur: 22.0, shadow_y: 10.0, opacity: 1.0, pointer: None });
                } else {
                    p.shadow(card, 24.0, 0.26, 18.0, 8.0);
                    let bg = match name {
                        "notes" => {
                            if dark {
                                C::hex("#3a3320")
                            } else {
                                C::hex("#fff4b8")
                            }
                        }
                        _ => {
                            if dark {
                                C::hex("#1e1e20")
                            } else {
                                C::white(1.0)
                            }
                        }
                    };
                    p.rrect(card, 24.0, bg);
                }
                let pal = Pal::new(glass, dark);
                match name {
                    "clock" => paint_clock(p, card, &pal),
                    "weather" => paint_weather(p, card, &pal, st, editing == Some("weather"), &city_text),
                    "calendar" => paint_calendar(p, card, &pal),
                    "system" => paint_system(p, card, &pal, st),
                    "notes" => paint_notes(p, card, &pal, &notes, focused == Some("notes")),
                    _ => {}
                }
            });
        }
        any
    }
}

struct Pal {
    text: C,
    text2: C,
    text3: C,
    track: C,
    shadow: bool,
}
impl Pal {
    fn new(glass: bool, dark: bool) -> Pal {
        if glass {
            Pal { text: C::white(1.0), text2: C::white(0.76), text3: C::white(0.45), track: C::white(0.24), shadow: true }
        } else if dark {
            Pal { text: C::hex("#f5f5f7"), text2: C::white(0.6), text3: C::white(0.35), track: C::white(0.12), shadow: false }
        } else {
            Pal { text: C::hex("#1d1d1f"), text2: C::black(0.55), text3: C::black(0.3), track: C::black(0.08), shadow: false }
        }
    }
}

fn txt(p: &mut Paint, pal: &Pal, s: &str, x: f32, y: f32, size: f32, weight: u32, c: C, maxw: f32) -> f32 {
    if pal.shadow {
        p.text(s, x, y + 1.0, size, weight, C::black(0.28), maxw);
    }
    p.text(s, x, y, size, weight, c, maxw)
}
fn txt_al(p: &mut Paint, pal: &Pal, s: &str, r: R, size: f32, weight: u32, c: C, al: Align) {
    if pal.shadow {
        p.text_in(s, r.off(0.0, 1.0), size, weight, C::black(0.28), al);
    }
    p.text_in(s, r, size, weight, c, al);
}

fn paint_clock(p: &mut Paint, card: R, pal: &Pal) {
    let t = local_time();
    let k = card.w / 100.0;
    let (cx, cy) = (card.cx(), card.cy());
    for i in 0..60 {
        let a = i as f32 / 60.0 * std::f32::consts::TAU;
        let (s, c) = a.sin_cos();
        let (r0, r1, wd) = if i % 5 == 0 { (41.0, 46.0, 1.4) } else { (44.0, 46.0, 0.7) };
        p.line(cx + s * r0 * k, cy - c * r0 * k, cx + s * r1 * k, cy - c * r1 * k, wd * k * 0.6, if i % 5 == 0 { pal.text2 } else { pal.text3 });
    }
    for h in 1..=12 {
        let a = h as f32 / 12.0 * std::f32::consts::TAU;
        let (s, c) = a.sin_cos();
        let r = R::new(cx + s * 34.0 * k - 10.0, cy - c * 34.0 * k - 9.0, 20.0, 18.0);
        txt_al(p, pal, &h.to_string(), r, 9.5 * k, 600, pal.text, Align::Center);
    }
    let sec = t.wSecond as f32;
    let min = t.wMinute as f32 + sec / 60.0;
    let hr = (t.wHour % 12) as f32 + min / 60.0;
    let hand = |p: &mut Paint, a: f32, back: f32, len: f32, w: f32, c: C| {
        let (s, co) = (a * std::f32::consts::TAU).sin_cos();
        p.line(cx - s * back * k, cy + co * back * k, cx + s * len * k, cy - co * len * k, w * k * 0.62, c);
    };
    if pal.shadow {
        hand(p, hr / 12.0, 2.0, 22.0, 3.4, C::black(0.2));
    }
    hand(p, hr / 12.0, 2.0, 22.0, 3.4, pal.text);
    hand(p, min / 60.0, 3.0, 35.0, 2.4, pal.text);
    hand(p, sec / 60.0, 9.0, 39.0, 1.0, C::hex("#ff9500"));
    p.circle(cx, cy, 2.4 * k * 0.62, pal.text);
    p.circle(cx, cy, 1.3 * k * 0.62, C::hex("#ff9500"));
}

pub(super) fn weather_glyph(p: &mut Paint, r: R, code: i32, day: bool, c: C) {
    let (cx, cy) = (r.cx(), r.cy());
    let s = r.w;
    let clear = code <= 1;
    let rain = matches!(code, 51..=67 | 80..=82 | 95..=99);
    let snow = matches!(code, 71..=77 | 85 | 86);
    if clear {
        if day {
            p.circle(cx, cy, s * 0.22, C::hex("#ffd60a"));
            for i in 0..8 {
                let a = i as f32 / 8.0 * std::f32::consts::TAU;
                let (sn, cs) = a.sin_cos();
                p.line(cx + sn * s * 0.32, cy - cs * s * 0.32, cx + sn * s * 0.44, cy - cs * s * 0.44, s * 0.06, C::hex("#ffd60a"));
            }
        } else {
            p.circle(cx, cy, s * 0.3, C::hex("#f2f2f7"));
            p.circle(cx + s * 0.14, cy - s * 0.1, s * 0.26, C::rgba(40, 50, 90, 1.0));
        }
        return;
    }
    if code == 2 && day {
        p.circle(cx + s * 0.14, cy - s * 0.14, s * 0.2, C::hex("#ffd60a"));
    }
    let cloud = c;
    p.circle(cx - s * 0.16, cy + s * 0.04, s * 0.18, cloud);
    p.circle(cx + s * 0.04, cy - s * 0.06, s * 0.24, cloud);
    p.circle(cx + s * 0.24, cy + s * 0.06, s * 0.16, cloud);
    p.rrect(R::new(cx - s * 0.34, cy + s * 0.02, s * 0.74, s * 0.2), s * 0.1, cloud);
    if rain {
        for i in 0..3 {
            let x = cx - s * 0.18 + i as f32 * s * 0.18;
            p.line(x, cy + s * 0.3, x - s * 0.05, cy + s * 0.44, s * 0.05, C::hex("#64d2ff"));
        }
    }
    if snow {
        for i in 0..3 {
            p.circle(cx - s * 0.18 + i as f32 * s * 0.18, cy + s * 0.38, s * 0.04, C::white(1.0));
        }
    }
}

fn paint_weather(p: &mut Paint, card: R, pal: &Pal, st: &State, editing: bool, city_text: &str) {
    let x = card.x + 16.0;
    let wx = st.info.weather.clone().unwrap_or_default();
    let units_f = st.settings["widgets"]["weather"]["units"].as_str() == Some("f");
    let deg = |v: f32| format!("{}°", v.round() as i32);
    if editing || wx.error.as_deref() == Some("no-city") {
        txt(p, pal, "Weather", x, card.y + 16.0, 14.0, 700, pal.text, 0.0);
        txt(p, pal, if editing { "Type a city, then Enter" } else { "Right-click → Change Location" }, x, card.y + 40.0, 11.5, 400, pal.text2, card.w - 32.0);
        let fr = R::new(x, card.y + 100.0, card.w - 32.0, 30.0);
        p.rrect(fr, 9.0, C::white(0.18));
        let shown = if city_text.is_empty() && !editing { "City…" } else { city_text };
        let tw = p.text(shown, fr.x + 10.0, fr.y + 7.0, 13.0, 500, if city_text.is_empty() { pal.text3 } else { pal.text }, fr.w - 20.0);
        if editing {
            p.fill(R::new(fr.x + 11.0 + tw, fr.y + 7.0, 1.4, 16.0), pal.text);
        }
        return;
    }
    if let Some(e) = &wx.error {
        let city = st.settings["widgets"]["weather"]["city"].as_str().unwrap_or("").to_string();
        txt(p, pal, &city, x, card.y + 16.0, 14.0, 700, pal.text, card.w - 32.0);
        txt(p, pal, if e == "offline" { "Weather unavailable. Will retry soon." } else { "Weather unavailable." }, x, card.y + 44.0, 12.0, 400, pal.text2, card.w - 32.0);
        return;
    }
    if wx.place.is_empty() {
        txt(p, pal, "Weather", x, card.y + 16.0, 14.0, 700, pal.text, 0.0);
        txt(p, pal, "Loading…", x, card.y + 44.0, 12.0, 400, pal.text2, 0.0);
        return;
    }
    let _ = units_f;
    txt(p, pal, &wx.place, x, card.y + 14.0, 14.0, 700, pal.text, card.w - 32.0);
    txt(p, pal, &deg(wx.temp), x - 2.0, card.y + 30.0, 42.0, 300, pal.text, 0.0);
    weather_glyph(p, R::new(x, card.y + 92.0, 24.0, 24.0), wx.code, wx.is_day, C::white(0.92));
    txt(p, pal, crate::sys::info::weather_text(wx.code), x, card.y + 118.0, 12.5, 600, pal.text, card.w - 32.0);
    txt(p, pal, &format!("H:{}  L:{}", deg(wx.hi), deg(wx.lo)), x, card.y + 136.0, 12.0, 500, pal.text2, 0.0);
}

fn paint_calendar(p: &mut Paint, card: R, pal: &Pal) {
    let t = local_time();
    let red = C::hex("#ff453a");
    let (y, m, d) = (t.wYear as i32, t.wMonth as i32, t.wDay as i32);
    let lx = card.x + 16.0;
    let wd = ["SUNDAY", "MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY"][t.wDayOfWeek as usize % 7];
    txt(p, pal, wd, lx, card.y + 16.0, 11.0, 700, red, 0.0);
    txt(p, pal, &d.to_string(), lx - 2.0, card.y + 30.0, 46.0, 300, pal.text, 0.0);
    // day of year and ISO week
    let doy: i32 = (1..m).map(|mm| days_in_month(y, mm)).sum::<i32>() + d;
    let wdn = (super::popup::weekday(y, m, d) + 6) % 7; // Monday = 0
    let week = ((doy - wdn - 1 + 10) / 7).max(1);
    txt(p, pal, &format!("{} {}", MONTHS_LONG[(m - 1) as usize], y), lx, card.y + 100.0, 12.0, 600, pal.text2, 150.0);
    txt(p, pal, &format!("Week {week} · Day {doy}"), lx, card.y + 118.0, 12.0, 500, pal.text3, 150.0);
    // month grid
    let gx = card.x + 172.0;
    let gw = card.w - 172.0 - 14.0;
    txt(p, pal, &MONTHS_LONG[(m - 1) as usize].to_uppercase(), gx + 4.0, card.y + 16.0, 11.0, 700, red, 0.0);
    let cw = gw / 7.0;
    for (i, l) in ["S", "M", "T", "W", "T", "F", "S"].iter().enumerate() {
        txt_al(p, pal, l, R::new(gx + cw * i as f32, card.y + 34.0, cw, 14.0), 9.5, 700, pal.text3, Align::Center);
    }
    let first = super::popup::weekday(y, m, 1);
    for day in 1..=days_in_month(y, m) {
        let k = first + day - 1;
        let (c, r) = (k % 7, k / 7);
        let cr = R::new(gx + cw * c as f32, card.y + 50.0 + r as f32 * 17.5, cw, 17.0);
        if day == d {
            p.circle(cr.cx(), cr.cy(), 8.5, red);
        }
        let col = if day == d { C::white(1.0) } else if c == 0 || c == 6 { pal.text2 } else { pal.text };
        if day == d {
            p.text_in(&day.to_string(), cr, 10.0, 700, col, Align::Center);
        } else {
            txt_al(p, pal, &day.to_string(), cr, 10.0, 500, col, Align::Center);
        }
    }
}

fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

fn ring(p: &mut Paint, pal: &Pal, cx: f32, cy: f32, pct: f32, color: C, val: &str, label: &str) {
    let r = 25.0;
    p.circle_stroke(cx, cy, r, 7.0, pal.track);
    let f = pct.clamp(0.0, 100.0) / 100.0;
    if f > 0.005 {
        let a0 = -std::f32::consts::FRAC_PI_2;
        p.arc(cx, cy, r, a0, a0 + f * std::f32::consts::TAU, 7.0, color);
    }
    txt_al(p, pal, val, R::new(cx - 30.0, cy - 9.0, 60.0, 18.0), 12.5, 650, pal.text, Align::Center);
    txt_al(p, pal, label, R::new(cx - 40.0, cy + 33.0, 80.0, 16.0), 11.5, 500, pal.text2, Align::Center);
}

fn paint_system(p: &mut Paint, card: R, pal: &Pal, st: &State) {
    let i = &st.info;
    txt(p, pal, "System", card.x + 16.0, card.y + 14.0, 14.0, 700, pal.text, 0.0);
    let up = i.uptime;
    let ups = if up >= 86400 { format!("up {}d {}h", up / 86400, (up % 86400) / 3600) } else { format!("up {}h {}m", up / 3600, (up % 3600) / 60) };
    txt_al(p, pal, &ups, R::new(card.x, card.y + 14.0, card.w - 16.0, 18.0), 11.5, 500, pal.text2, Align::Right);
    let cw = (card.w - 16.0) / 4.0;
    let cy = card.y + 84.0;
    let mem = if i.mem.0 > 0 { i.mem.1 as f32 / i.mem.0 as f32 * 100.0 } else { 0.0 };
    let disk = i.disk.map(|(t, u)| if t > 0 { u as f32 / t as f32 * 100.0 } else { 0.0 }).unwrap_or(0.0);
    ring(p, pal, card.x + 8.0 + cw * 0.5, cy, i.cpu, C::hex("#34c759"), &format!("{}%", i.cpu.round() as i32), "CPU");
    ring(p, pal, card.x + 8.0 + cw * 1.5, cy, mem, C::hex("#0a84ff"), &format!("{}%", mem.round() as i32), "Memory");
    ring(p, pal, card.x + 8.0 + cw * 2.5, cy, disk, C::hex("#bf5af2"), &format!("{}%", disk.round() as i32), "Disk");
    if st.power.has_battery {
        let b = st.power.percent.unwrap_or(0) as f32;
        ring(p, pal, card.x + 8.0 + cw * 3.5, cy, b, if b <= 20.0 { C::hex("#ff453a") } else { C::hex("#34c759") }, &format!("{}%", b as i32), "Battery");
    } else {
        let gb = |b: u64| format!("{:.1}", b as f64 / 1073741824.0);
        let x = card.x + 8.0 + cw * 3.5;
        txt_al(p, pal, &gb(i.mem.1), R::new(x - 40.0, cy - 16.0, 80.0, 20.0), 18.0, 650, pal.text, Align::Center);
        txt_al(p, pal, &format!("of {} GB", gb(i.mem.0)), R::new(x - 40.0, cy + 4.0, 80.0, 16.0), 11.5, 400, pal.text2, Align::Center);
        txt_al(p, pal, "In use", R::new(x - 40.0, cy + 33.0, 80.0, 16.0), 11.5, 500, pal.text2, Align::Center);
    }
}

fn paint_notes(p: &mut Paint, card: R, pal: &Pal, text: &str, focused: bool) {
    let x = card.x + 16.0;
    txt(p, pal, "NOTES", x, card.y + 14.0, 11.0, 700, C::hex("#ffd60a"), 0.0);
    let tr = R::new(x, card.y + 36.0, card.w - 32.0, card.h - 50.0);
    if text.is_empty() {
        txt(p, pal, "Write something…", tr.x, tr.y, 13.0, 400, pal.text3, tr.w);
    } else {
        if pal.shadow {
            p.text_box(text, tr.off(0.0, 1.0), 13.0, 400, C::black(0.25), Align::Left);
        }
        p.text_box(text, tr, 13.0, 400, pal.text, Align::Left);
    }
    if focused {
        p.rrect_stroke(card.inset(1.0), 23.0, 1.5, crate::gfx::ACCENT.alpha(0.7));
    }
}
