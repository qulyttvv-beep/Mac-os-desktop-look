// Spotlight: a glass search bar in the upper middle of the display. Finds apps as you type
// (prefix, word and initials matches first), does quick sums, and falls back to the web.
use super::*;
use crate::app::{Act, State};
use crate::gfx::{Align, Glass, R};
use crate::sys::apps::Apps;
use crate::util::now;

const PAD: f32 = 30.0;
const W: f32 = 680.0;
const BAR: f32 = 58.0;
const RH: f32 = 44.0;

#[derive(Clone)]
struct Res {
    name: String,
    kind: &'static str,
    icon: Option<String>,
    act: Act,
}

pub struct Spotlight {
    pub win: Win,
    text: String,
    results: Vec<Res>,
    sel: usize,
    hits: Hits<usize>,
    shown_at: f64,
    mon: Option<Mon>,
    hover: Option<usize>,
    resize_pending: bool,
}

pub fn score(name: &str, q: &str) -> i32 {
    let n = name.to_lowercase();
    if q.is_empty() {
        return 0;
    }
    if n == q {
        return 1000;
    }
    if n.starts_with(q) {
        return 800 - n.len() as i32;
    }
    let words: Vec<&str> = n.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if words.iter().any(|w| w.starts_with(q)) {
        return 600 - n.len() as i32;
    }
    let initials: String = words.iter().filter_map(|w| w.chars().next()).collect();
    if q.len() >= 2 && initials.starts_with(q) {
        return 500 - n.len() as i32;
    }
    if n.contains(q) {
        return 300 - n.len() as i32;
    }
    // letters in order
    let mut it = n.chars();
    if q.len() >= 3 && q.chars().all(|c| it.any(|x| x == c)) {
        return 100 - n.len() as i32;
    }
    0
}

/// Tiny calculator: + - * / % ^ and parentheses.
pub fn calc(s: &str) -> Option<f64> {
    let s: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).map(|c| if c == ',' { '.' } else if c == 'x' || c == '×' { '*' } else if c == '÷' { '/' } else { c }).collect();
    if s.is_empty() || !s.iter().any(|c| "+-*/^%".contains(*c)) || !s.iter().all(|c| c.is_ascii_digit() || "+-*/^%().".contains(*c)) {
        return None;
    }
    fn expr(s: &[char], i: &mut usize) -> Option<f64> {
        let mut v = term(s, i)?;
        while *i < s.len() && (s[*i] == '+' || s[*i] == '-') {
            let op = s[*i];
            *i += 1;
            let r = term(s, i)?;
            v = if op == '+' { v + r } else { v - r };
        }
        Some(v)
    }
    fn term(s: &[char], i: &mut usize) -> Option<f64> {
        let mut v = pow(s, i)?;
        while *i < s.len() && (s[*i] == '*' || s[*i] == '/' || s[*i] == '%') {
            let op = s[*i];
            *i += 1;
            let r = pow(s, i)?;
            v = match op {
                '*' => v * r,
                '/' => v / r,
                _ => v % r,
            };
        }
        Some(v)
    }
    fn pow(s: &[char], i: &mut usize) -> Option<f64> {
        let b = atom(s, i)?;
        if *i < s.len() && s[*i] == '^' {
            *i += 1;
            let e = pow(s, i)?;
            return Some(b.powf(e));
        }
        Some(b)
    }
    fn atom(s: &[char], i: &mut usize) -> Option<f64> {
        if *i >= s.len() {
            return None;
        }
        if s[*i] == '-' {
            *i += 1;
            return atom(s, i).map(|v| -v);
        }
        if s[*i] == '(' {
            *i += 1;
            let v = expr(s, i)?;
            if *i < s.len() && s[*i] == ')' {
                *i += 1;
            }
            return Some(v);
        }
        let st = *i;
        while *i < s.len() && (s[*i].is_ascii_digit() || s[*i] == '.') {
            *i += 1;
        }
        s[st..*i].iter().collect::<String>().parse().ok()
    }
    let mut i = 0;
    let v = expr(&s, &mut i)?;
    if i == s.len() && v.is_finite() {
        Some(v)
    } else {
        None
    }
}

fn fmt_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e15 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{:.8}", v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

impl Spotlight {
    pub fn new(gpu: &Gpu) -> Spotlight {
        Spotlight { win: Win::new(gpu, Style::Popup, "Spotlight"), text: String::new(), results: vec![], sel: 0, hits: Hits::default(), shown_at: 0.0, mon: None, hover: None, resize_pending: false }
    }
    pub fn animating(&self) -> bool {
        self.win.shown && now() - self.shown_at < 0.16
    }
    pub fn show(&mut self, gpu: &Gpu, m: &Mon) {
        self.text.clear();
        self.results.clear();
        self.sel = 0;
        self.mon = Some(*m);
        self.place(gpu);
        self.shown_at = now();
        self.win.show(true);
    }
    pub fn hide(&mut self) {
        self.win.show(false);
    }
    fn place(&mut self, gpu: &Gpu) {
        let Some(m) = self.mon else { return };
        let h = BAR + if self.results.is_empty() { 0.0 } else { 9.0 + self.results.len() as f32 * RH + 8.0 };
        let mw = (m.rc.right - m.rc.left) as f32 / m.scale;
        let mh = (m.rc.bottom - m.rc.top) as f32 / m.scale;
        let x = m.rc.left + (((mw - W) / 2.0 - PAD) * m.scale) as i32;
        let y = m.rc.top + ((mh * 0.22 - PAD) * m.scale) as i32;
        self.win.place(gpu, x, y, W + PAD * 2.0, h + PAD * 2.0, m.scale);
        self.win.dirty = true;
    }

    fn search(&mut self, apps: &Apps) {
        let q = self.text.trim().to_lowercase();
        self.results.clear();
        self.sel = 0;
        if q.is_empty() {
            return;
        }
        if let Some(v) = calc(&q) {
            self.results.push(Res { name: format!("{} = {}", self.text.trim(), fmt_num(v)), kind: "Calculator", icon: None, act: Act::ClosePopup });
        }
        let mut found: Vec<(i32, usize)> = apps.index.iter().enumerate().map(|(i, a)| (score(&a.name, &q), i)).filter(|x| x.0 > 0).collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| apps.index[a.1].name.cmp(&apps.index[b.1].name)));
        for (_, i) in found.into_iter().take(7) {
            let a = &apps.index[i];
            self.results.push(Res { name: a.name.clone(), kind: "Application", icon: Some(a.icon_src.clone()), act: Act::LaunchIndex(a.id.clone()) });
        }
        let t = self.text.trim().to_string();
        self.results.push(Res { name: format!("Search the web for “{t}”"), kind: "Web", icon: None, act: Act::Uri(format!("https://www.google.com/search?q={}", super::popup::url_q(&t))) });
    }

    pub fn event(&mut self, ev: &Ev, apps: &Apps, acts: &mut Vec<Act>) {
        match *ev {
            Ev::Active(_, false) => self.hide(),
            Ev::Char(_, c) => {
                if c == '\u{8}' {
                    self.text.pop();
                } else if c == '\u{7f}' {
                    // ctrl+backspace: drop the last word
                    let t = self.text.trim_end().to_string();
                    let cut = t.rfind(' ').map(|i| i + 1).unwrap_or(0);
                    self.text.truncate(cut);
                } else if !c.is_control() && self.text.chars().count() < 200 {
                    self.text.push(c);
                } else {
                    return;
                }
                self.search(apps);
                self.win.dirty = true;
                self.reposition();
            }
            Ev::Key(_, vk, true) => match vk {
                0x1b => self.hide(),
                0x28 => {
                    if !self.results.is_empty() {
                        self.sel = (self.sel + 1) % self.results.len();
                        self.win.dirty = true;
                    }
                }
                0x26 => {
                    if !self.results.is_empty() {
                        self.sel = (self.sel + self.results.len() - 1) % self.results.len();
                        self.win.dirty = true;
                    }
                }
                0x0d => {
                    if let Some(r) = self.results.get(self.sel) {
                        let a = r.act.clone();
                        self.hide();
                        acts.push(a);
                    }
                }
                _ => {}
            },
            Ev::Move(_, x, y) => {
                let h = self.hits.at(x, y);
                if h != self.hover {
                    self.hover = h;
                    if let Some(i) = h {
                        self.sel = i;
                    }
                    self.win.dirty = true;
                }
            }
            Ev::Down(_, x, y, 0) => {
                if let Some(i) = self.hits.at(x, y) {
                    if let Some(r) = self.results.get(i) {
                        let a = r.act.clone();
                        self.hide();
                        acts.push(a);
                    }
                } else if !R::new(PAD, PAD, W, self.win.h as f32 / self.win.scale - PAD * 2.0).has(x, y) {
                    self.hide();
                }
            }
            _ => {}
        }
    }

    fn reposition(&mut self) {
        // the size changes with the results: the window is placed again on the next paint
        self.win.dirty = true;
        self.resize_pending = true;
    }

    pub fn paint(&mut self, gpu: &Gpu, st: &State, _apps: &Apps, imgs: &mut IconImages, icons: &mut crate::sys::icons::Icons) {
        if self.resize_pending {
            self.resize_pending = false;
            self.place(gpu);
        }
        let dark = st.dark;
        let th = Theme { dark };
        let h = self.win.h as f32 / self.win.scale - PAD * 2.0;
        let panel = R::new(PAD, PAD, W, h);
        let lg = st.liquid_glass;
        let text = self.text.clone();
        let results = self.results.clone();
        let sel = self.sel;
        let hits = &mut self.hits;
        let k = ((now() - self.shown_at) / 0.16).clamp(0.0, 1.0) as f32;
        let ease = 1.0 - (1.0 - k) * (1.0 - k);
        self.win.draw(gpu, dark, &mut |p| {
            hits.clear();
            p.alpha = ease;
            let radius = if results.is_empty() { BAR / 2.0 } else { 22.0 };
            p.glass(panel, &Glass { radius, band: 18.0, disp: if lg { 30.0 } else { 0.0 }, frost: if lg { 0.6 } else { 0.92 }, tint: th.menu_tint(), rim: 1.0, shadow: 0.36, shadow_blur: 24.0, shadow_y: 14.0, opacity: 1.0, pointer: None });
            p.rrect_stroke(panel.inset(0.25), radius, 0.5, if dark { C::white(0.18) } else { C::black(0.12) });
            p.svg(st.svgs.g("search"), R::new(panel.x + 20.0, panel.y + 17.0, 24.0, 24.0), th.text2());
            let tx = panel.x + 56.0;
            let (_, fh) = p.gpu.measure("Ag", 22.0, 400);
            let ty = panel.y + (BAR - fh) / 2.0;
            if text.is_empty() {
                p.text("Spotlight Search", tx, ty, 22.0, 400, th.text3(), 0.0);
                p.fill(R::new(tx, ty + 3.0, 1.6, fh - 6.0), crate::gfx::ACCENT);
            } else {
                let tw = p.text(&text, tx, ty, 22.0, 400, th.text(), W - 80.0);
                p.fill(R::new(tx + tw + 1.0, ty + 3.0, 1.6, fh - 6.0), crate::gfx::ACCENT);
            }
            if !results.is_empty() {
                p.fill(R::new(panel.x, panel.y + BAR, W, 1.0), th.sep());
                let mut y = panel.y + BAR + 9.0;
                for (i, r) in results.iter().enumerate() {
                    let rr = R::new(panel.x + 8.0, y, W - 16.0, RH - 2.0);
                    let on = i == sel;
                    if on {
                        p.rrect(rr, 10.0, MENU_HI);
                    }
                    let ir = R::new(rr.x + 8.0, rr.y + 5.0, 32.0, 32.0);
                    match &r.icon {
                        Some(src) => match imgs.get(p.gpu, icons, src) {
                            Some(img) => art::draw_icon(p, img, ir, &art::Look { dark, ..Default::default() }),
                            None => generic_icon(p, ir, &r.name),
                        },
                        None => {
                            let g = if r.kind == "Web" { "search" } else { "control" };
                            p.rrect(ir.inset(2.0), 8.0, if on { C::white(0.25) } else if dark { C::white(0.12) } else { C::black(0.07) });
                            p.svg(st.svgs.g(g), ir.inset(8.0), if on { C::white(1.0) } else { th.text2() });
                        }
                    }
                    let fg = if on { C::white(1.0) } else { th.text() };
                    p.text_in(&r.name, R::new(rr.x + 52.0, rr.y, rr.w - 170.0, rr.h), 15.0, 500, fg, Align::Left);
                    p.text_in(r.kind, R::new(rr.r() - 120.0, rr.y, 108.0, rr.h), 12.5, 400, if on { C::white(0.8) } else { th.text3() }, Align::Right);
                    hits.add(rr, i);
                    y += RH;
                }
            }
        });
    }
}
