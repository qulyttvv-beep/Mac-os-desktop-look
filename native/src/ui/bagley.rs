// Bagley's panel: a glass card under the menu bar with his orb, a line to write in, what he
// says, a card that shows it (a timer running down, the weather, a question with two buttons)
// and a few things that could be said next. Win+B or his icon in the menu bar opens it. He
// himself is in bagley/; the app asks him and hands the answer to push_answer().
use super::*;
use crate::app::State;
use crate::bagley::brain::{Answer, Card, Gauge, Sky};
use crate::bagley::say::{self, Lang};
use crate::bagley::timers::Timers;
use crate::gfx::{Align, Effect, Glass, ACCENT};
use crate::util::{approach, smooth};

#[derive(Clone, Debug, PartialEq)]
pub enum PanelAct {
    Ask(String),
    Close,
    /// Windows' own voice typing, into the line
    Dictate,
}
#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Say(String),
    Mic,
}

const W: f32 = 404.0;
const PAD: f32 = 30.0;
const TOP: f32 = 66.0;
const IN: f32 = 18.0;

pub struct BagleyPanel {
    win: Option<Win>,
    mon: Option<Mon>,
    text: String,
    /// the caret, in characters
    at: usize,
    all: bool,
    before: String,
    asked: String,
    answer: Option<Answer>,
    ideas: Vec<String>,
    lang: Lang,
    /// he works on it: since when
    busy: Option<f64>,
    born: f64,
    gone: Option<f64>,
    /// when the answer came
    said: f64,
    h: f32,
    last: f64,
    energy: f32,
    hover: Option<Hit>,
    hits: Hits<Hit>,
    orb: Option<Option<Effect>>,
}

impl BagleyPanel {
    pub fn new() -> BagleyPanel {
        BagleyPanel { win: None, mon: None, text: String::new(), at: 0, all: false, before: String::new(), asked: String::new(), answer: None, ideas: vec![], lang: Lang::Hr, busy: None, born: 0.0, gone: None, said: 0.0, h: TOP, last: 0.0, energy: 0.0, hover: None, hits: Hits::default(), orb: None }
    }
    pub fn is(&self, h: HWND) -> bool {
        self.win.as_ref().is_some_and(|w| w.hwnd == h)
    }
    pub fn is_up(&self) -> bool {
        self.gone.is_none() && self.win.as_ref().is_some_and(|w| w.shown)
    }
    pub fn animating(&self) -> bool {
        self.win.as_ref().is_some_and(|w| w.shown)
    }

    /// Open it on a display; `ideas` are what might be said, in his language.
    pub fn show(&mut self, gpu: &Gpu, m: &Mon, ideas: Vec<String>, lang: Lang, t: f64) {
        self.win.get_or_insert_with(|| Win::new(gpu, Style::Popup, "Bagley"));
        self.mon = Some(*m);
        self.text.clear();
        (self.at, self.all) = (0, false);
        self.answer = None;
        self.asked.clear();
        self.busy = None;
        self.gone = None;
        self.born = t;
        self.said = t;
        self.last = t;
        (self.ideas, self.lang) = (ideas, lang);
        if self.orb.is_none() {
            self.orb = Some(gpu.effect_cached(ORB));
        }
        let to = self.height(gpu, None);
        self.h = to;
        self.place(gpu, to);
        if let Some(w) = &mut self.win {
            w.show(true);
            w.dirty = true;
        }
    }
    pub fn hide(&mut self, t: f64) {
        if self.is_up() {
            self.gone = Some(t);
        }
    }
    /// At once: a picture of the screen is taken, or the lock comes up.
    pub fn vanish(&mut self) {
        self.gone = None;
        if let Some(w) = &mut self.win {
            w.show(false);
        }
    }
    /// He thinks about it (the weather is asked for, the big model is).
    pub fn wait(&mut self, asked: &str, t: f64) {
        self.asked = asked.to_string();
        self.busy.get_or_insert(t);
    }
    pub fn push_answer(&mut self, asked: &str, a: Answer, t: f64) {
        self.lang = a.lang;
        self.asked = asked.to_string();
        self.answer = Some(a);
        self.busy = None;
        self.said = t;
        self.energy = 1.0;
    }

    fn place(&mut self, gpu: &Gpu, h: f32) {
        let (Some(m), Some(w)) = (self.mon, &mut self.win) else { return };
        let x = m.rc.right - ((W + PAD + 12.0) * m.scale).round() as i32;
        let y = m.rc.top + ((menubar::H + 10.0 - PAD) * m.scale).round() as i32;
        w.place(gpu, x, y, W + PAD * 2.0, h.ceil() + PAD * 2.0, m.scale);
    }

    pub fn tick(&mut self, gpu: &Gpu, timers: &Timers, t: f64) {
        if !self.animating() {
            return;
        }
        let dt = (t - self.last).clamp(0.0, 0.05) as f32;
        self.last = t;
        if self.gone.is_some_and(|g| t - g > 0.16) {
            self.vanish();
            return;
        }
        let to = self.height(gpu, Some(timers));
        if (self.h - to).abs() > 0.5 {
            let h = approach(self.h, to, 18.0, dt);
            self.h = if (h - to).abs() < 0.6 { to } else { h };
            self.place(gpu, self.h.max(to));
        }
        self.energy = approach(self.energy, if self.busy.is_some() { 1.0 } else { 0.0 }, if self.busy.is_some() { 8.0 } else { 1.6 }, dt);
        if let Some(w) = &mut self.win {
            w.dirty = true;
        }
    }

    // -------------------------------------------------------------- input
    fn insert(&mut self, s: &str) {
        if std::mem::take(&mut self.all) {
            self.text.clear();
            self.at = 0;
        }
        for c in s.chars().filter(|c| !c.is_control()) {
            if self.text.chars().count() < 300 {
                let i = self.byte(self.at);
                self.text.insert(i, c);
                self.at += 1;
            }
        }
    }
    fn byte(&self, n: usize) -> usize {
        self.text.char_indices().nth(n).map(|c| c.0).unwrap_or(self.text.len())
    }
    fn cut(&mut self, from: usize, to: usize) {
        let (a, b) = (self.byte(from), self.byte(to));
        self.text.replace_range(a..b, "");
        self.at = from;
    }

    pub fn event(&mut self, ev: &Ev) -> Vec<PanelAct> {
        let n = self.text.chars().count();
        let held = |vk: i32| unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(vk) < 0 };
        match *ev {
            Ev::Active(_, false) => return vec![PanelAct::Close],
            Ev::Char(_, c) => match c {
                '\u{8}' if self.all => {
                    self.text.clear();
                    (self.at, self.all) = (0, false);
                }
                '\u{8}' if self.at > 0 => self.cut(self.at - 1, self.at),
                '\u{7f}' => {
                    // a whole word
                    let v: Vec<char> = self.text.chars().take(self.at).collect();
                    let end = v.iter().rposition(|c| *c != ' ').map_or(0, |i| i + 1);
                    let from = v[..end].iter().rposition(|c| *c == ' ').map_or(0, |i| i + 1);
                    self.cut(from, self.at);
                }
                '\u{1}' => self.all = n > 0,
                '\u{16}' => {
                    if let Some(s) = crate::sys::win::get_clipboard() {
                        self.insert(&s.replace(['\r', '\n', '\t'], " "));
                    }
                }
                c if !c.is_control() => self.insert(c.encode_utf8(&mut [0; 4])),
                _ => {}
            },
            Ev::Key(_, vk, true) => {
                let was = std::mem::take(&mut self.all);
                match vk {
                    0x1b => return vec![PanelAct::Close],
                    0x0d => {
                        let s = self.text.trim().to_string();
                        if !s.is_empty() && self.busy.is_none() {
                            self.before = std::mem::take(&mut self.text);
                            self.at = 0;
                            return vec![PanelAct::Ask(s)];
                        }
                    }
                    0x25 => self.at = if was { 0 } else { self.at.saturating_sub(1) },
                    0x27 => self.at = if was { n } else { (self.at + 1).min(n) },
                    0x24 => self.at = 0,
                    0x23 => self.at = n,
                    0x2e if was => {
                        self.text.clear();
                        self.at = 0;
                    }
                    0x2e if self.at < n => self.cut(self.at, self.at + 1),
                    0x26 if self.text.is_empty() => {
                        self.text = self.before.clone();
                        self.at = self.text.chars().count();
                    }
                    // Ctrl, and what comes as a character as well
                    0x08 | 0x11 => self.all = was,
                    0x41 | 0x56 if held(0x11) => self.all = was,
                    _ => self.all = was && !held(0x11),
                }
            }
            Ev::Move(_, x, y) => self.hover = self.hits.at(x, y),
            Ev::Leave(_) => self.hover = None,
            Ev::Down(_, x, y, 0) => match self.hits.at(x, y) {
                Some(Hit::Say(s)) if self.busy.is_none() => return vec![PanelAct::Ask(s)],
                Some(Hit::Mic) => return vec![PanelAct::Dictate],
                _ if !R::new(PAD, PAD, W, self.h).has(x, y) => return vec![PanelAct::Close],
                _ => {}
            },
            _ => {}
        }
        vec![]
    }

    // -------------------------------------------------------------- how tall it is
    fn chips(&self) -> &[String] {
        match &self.answer {
            Some(a) if matches!(a.card, Some(Card::Sure { .. })) => &[],
            // the list says them already
            Some(Answer { card: Some(Card::List(v)), .. }) if v.iter().any(|x| x.1.is_empty()) => &[],
            Some(a) => &a.chips,
            None => &self.ideas,
        }
    }
    /// The chips in rows: text, place from the left, row.
    fn rows(gpu: &Gpu, chips: &[String]) -> Vec<(String, f32, f32, usize)> {
        let (mut x, mut row, mut out) = (0.0, 0, vec![]);
        for c in chips {
            let w = (gpu.measure(c, 12.5, 500).0 + 24.0).min(W - IN * 2.0);
            if x > 0.0 && x + w > W - IN * 2.0 {
                x = 0.0;
                row += 1;
            }
            out.push((c.clone(), x, w, row));
            x += w + 7.0;
        }
        out
    }
    fn height(&self, gpu: &Gpu, timers: Option<&Timers>) -> f32 {
        let mut h = TOP;
        if self.busy.is_some() {
            h += 40.0;
        } else if let Some(a) = &self.answer {
            if !a.say.is_empty() {
                h += gpu.measure_box(&a.say, 15.0, 500, W - IN * 2.0).1 + 12.0;
            }
            if let Some(c) = &a.card {
                h += card_height(c, timers) + 12.0;
            }
        }
        if self.busy.is_none() {
            if let Some(r) = Self::rows(gpu, self.chips()).last() {
                h += (r.3 + 1) as f32 * 34.0 + 6.0;
            }
        }
        if h > TOP { h + 6.0 } else { h }
    }

    // -------------------------------------------------------------- drawing
    /// `icon` draws an app's icon by its id (false = there is none).
    pub fn paint(&mut self, gpu: &Gpu, st: &State, timers: &Timers, now: (i64, i64), t: f64, icon: &mut dyn FnMut(&mut Paint, R, &str) -> bool) -> bool {
        if !self.win.as_ref().is_some_and(|w| w.shown && w.dirty) {
            return false;
        }
        if self.orb.as_ref().is_some_and(|o| o.is_none()) {
            self.orb = Some(gpu.effect_cached(ORB)); // (it may be compiled by now)
        }
        let come = ((t - self.born) / 0.24).clamp(0.0, 1.0) as f32;
        let go = self.gone.map_or(0.0, |g| ((t - g) / 0.16).clamp(0.0, 1.0) as f32);
        let up = (1.0 - (1.0 - come).powi(3)) * (1.0 - smooth(go));
        let (dark, lg) = (st.dark, st.liquid_glass);
        let th = Theme { dark };
        let panel = R::new(PAD, PAD - 10.0 * (1.0 - up), W, self.h);
        let rows = Self::rows(gpu, self.chips());
        let fresh = smooth(((t - self.said) / 0.22).clamp(0.0, 1.0) as f32);
        let (text, at, all, answer, asked, busy, lang) = (self.text.clone(), self.at, self.all, self.answer.clone(), self.asked.clone(), self.busy, self.lang);
        let (energy, orb, hover) = (self.energy, self.orb.as_ref().and_then(|o| o.as_ref()), self.hover.clone());
        let hits = &mut self.hits;
        let Some(w) = self.win.as_mut() else { return false };
        w.draw(gpu, dark, &mut |p| {
            hits.clear();
            p.alpha = up;
            p.glass(panel, &Glass { radius: 26.0, band: 16.0, disp: if lg { 26.0 } else { 0.0 }, frost: if lg { 0.62 } else { 0.92 }, tint: th.menu_tint(), rim: 1.0, shadow: 0.34, shadow_blur: 22.0, shadow_y: 12.0, opacity: 1.0, pointer: None });
            p.rrect_stroke(panel.inset(0.25), 26.0, 0.5, if dark { C::white(0.18) } else { C::black(0.12) });
            // the orb, with room for its glow
            let o = R::new(panel.x + 10.0, panel.y + 9.0, 48.0, 48.0);
            match orb {
                Some(fx) => p.effect(o.inset(-10.0), fx, &[[t as f32 % 1000.0, energy, up, dark as u8 as f32]], None),
                None => p.circle(o.cx(), o.cy(), 17.0, ACCENT),
            }
            // the line
            let (tx, cy) = (o.r() + 9.0, panel.y + TOP / 2.0);
            let room = panel.r() - 52.0 - tx;
            let size = 17.0;
            let place = |p: &Paint, n: usize| p.gpu.measure(&text.chars().take(n).collect::<String>().replace(' ', "\u{a0}"), size, 400).0;
            if text.is_empty() {
                p.text_in(lang.of("Pitaj Bagleyja…", "Ask Bagley…"), R::new(tx + 2.0, cy - 14.0, room, 28.0), size, 400, th.text3(), Align::Left);
            }
            let caret = place(p, at);
            let off = (caret - room + 4.0).max(0.0);
            p.push_clip(R::new(tx - 1.0, cy - 16.0, room + 2.0, 32.0));
            if all && !text.is_empty() {
                let wt = place(p, usize::MAX);
                p.rrect(R::new(tx - off, cy - 12.0, wt, 24.0), 4.0, ACCENT.alpha(0.45));
            }
            if !text.is_empty() {
                p.text_in(&text.replace(' ', "\u{a0}"), R::new(tx - off, cy - 14.0, 4000.0, 28.0), size, 400, th.text(), Align::Left);
            }
            if !all && (t * 1.8) as i64 % 2 == 0 && go == 0.0 {
                p.fill(R::new(tx - off + caret, cy - 10.0, 1.6, 20.0), ACCENT);
            }
            p.pop_clip();
            let mic = R::new(panel.r() - 44.0, cy - 15.0, 30.0, 30.0);
            if hover == Some(Hit::Mic) {
                p.rrect(mic, 15.0, if dark { C::white(0.14) } else { C::black(0.08) });
            }
            p.svg(st.svgs.g("mic"), mic.inset(7.5), th.text2());
            hits.add(mic, Hit::Mic);

            // what he says
            let mut y = panel.y + TOP;
            if panel.h > TOP + 8.0 {
                p.fill(R::new(panel.x + IN, y - 3.0, panel.w - IN * 2.0, 1.0), th.sep());
            }
            p.push_clip(R::new(panel.x, y - 2.0, panel.w, (panel.b() - y - 4.0).max(0.0)));
            let (x, w) = (panel.x + IN, panel.w - IN * 2.0);
            p.alpha = up * fresh;
            if let Some(since) = busy {
                p.alpha = up;
                let dots = ".".repeat(1 + ((t - since) * 2.5) as usize % 3);
                let s = if asked.is_empty() { dots } else { format!("{} {dots}", say::short(&asked, 44)) };
                p.text_in(&s, R::new(x, y + 6.0, w, 28.0), 13.5, 400, th.text2(), Align::Left);
            } else if let Some(a) = &answer {
                y += 8.0;
                if !a.say.is_empty() {
                    let h = p.gpu.measure_box(&a.say, 15.0, 500, w).1;
                    p.text_box(&a.say, R::new(x, y, w, h + 2.0), 15.0, 500, th.text(), Align::Left);
                    y += h + 12.0;
                }
                if let Some(c) = &a.card {
                    let h = card_height(c, Some(timers));
                    card(p, hits, R::new(x, y, w, h), c, a.lang, st, timers, now, &hover, icon);
                    y += h + 12.0;
                }
            }
            if busy.is_none() {
                for (s, cx, cw, row) in &rows {
                    let r = R::new(x + cx, y + 2.0 + *row as f32 * 34.0, *cw, 28.0);
                    let over = hover == Some(Hit::Say(s.clone()));
                    p.rrect(r, 14.0, if dark { C::white(if over { 0.2 } else { 0.1 }) } else { C::black(if over { 0.12 } else { 0.06 }) });
                    p.text_in(s, r.inset(0.0), 12.5, 500, th.text(), Align::Center);
                    hits.add(r, Hit::Say(s.clone()));
                }
            }
            p.pop_clip();
            p.alpha = 1.0;
        });
        true
    }
}

fn live<'a>(ids: &[u32], t: Option<&'a Timers>) -> Vec<&'a crate::bagley::timers::Item> {
    t.map(|t| ids.iter().filter_map(|i| t.get(*i)).collect()).unwrap_or_default()
}
fn card_height(c: &Card, timers: Option<&Timers>) -> f32 {
    match c {
        Card::Timers(ids) => live(ids, timers).len().clamp(1, 6) as f32 * 46.0,
        Card::Sky(s, _) => if s.days.len() > 1 { 158.0 } else { 74.0 },
        Card::Sum(..) | Card::Big(..) => 78.0,
        Card::Song(_) | Card::App(..) | Card::Note(_) => 58.0,
        Card::Gauge(..) => 46.0,
        Card::List(v) => v.len().clamp(1, 9) as f32 * 30.0 + 8.0,
        Card::Sure { .. } => 40.0,
        Card::Coin(_) | Card::Dice(_) => 72.0,
    }
}

#[allow(clippy::too_many_arguments)]
fn card(p: &mut Paint, hits: &mut Hits<Hit>, r: R, c: &Card, l: Lang, st: &State, timers: &Timers, (now, offset): (i64, i64), hover: &Option<Hit>, icon: &mut dyn FnMut(&mut Paint, R, &str) -> bool) {
    let dark = p.dark;
    let th = Theme { dark };
    let plate = |p: &mut Paint| {
        p.rrect(r, 14.0, if dark { C::white(0.08) } else { C::white(0.5) });
        p.rrect_stroke(r.inset(0.25), 14.0, 0.5, if dark { C::white(0.1) } else { C::black(0.06) });
    };
    let two = |p: &mut Paint, x: f32, a: &str, b: &str| {
        p.text_in(a, R::new(x, r.y + 10.0, r.r() - x - 12.0, 20.0), 14.0, 600, th.text(), Align::Left);
        p.text_in(b, R::new(x, r.y + 30.0, r.r() - x - 12.0, 18.0), 12.0, 400, th.text2(), Align::Left);
    };
    match c {
        Card::Timers(ids) => {
            plate(p);
            use crate::bagley::timers::Kind::*;
            let v = live(ids, Some(timers));
            if v.is_empty() {
                p.text_in(l.of("Gotovo", "Done"), r, 14.0, 500, th.text2(), Align::Center);
            }
            for (i, t) in v.iter().take(6).enumerate() {
                let q = R::new(r.x + 14.0, r.y + i as f32 * 46.0, r.w - 28.0, 46.0);
                let (big, name) = match t.kind {
                    Timer => (say::running(t.left(now, offset)), l.of("Timer", "Timer")),
                    Alarm => (say::clock(t.local(offset).rem_euclid(86400) / 60, l, st.clock24), l.of("Budilica", "Alarm")),
                    Reminder => (say::clock(t.local(offset).rem_euclid(86400) / 60, l, st.clock24), l.of("Podsjetnik", "Reminder")),
                };
                if i > 0 {
                    p.fill(R::new(q.x, q.y, q.w, 1.0), th.sep());
                }
                if t.kind == Timer && t.len > 0 {
                    // what is left of it
                    let (cx, cy) = (q.x + 11.0, q.cy());
                    p.circle_stroke(cx, cy, 10.0, 2.6, if dark { C::white(0.16) } else { C::black(0.1) });
                    let f = (t.left(now, offset) as f32 / t.len as f32).clamp(0.0, 1.0);
                    p.arc(cx, cy, 10.0, 0.0, f * std::f32::consts::TAU * 0.9999, 2.6, C::hex("#ff9f0a"));
                } else {
                    p.svg(st.svgs.g("bell"), R::new(q.x + 2.0, q.cy() - 9.0, 18.0, 18.0), C::hex("#ff9f0a"));
                }
                let w = p.text_in(&big, R::new(q.x + 34.0, q.y, q.w - 34.0, q.h), 21.0, 400, th.text(), Align::Left);
                let label = if t.label.is_empty() { name } else { &t.label };
                p.text_in(label, R::new(q.x + 46.0 + w, q.y, q.w - w - 46.0, q.h), 13.0, 500, th.text2(), Align::Right);
            }
        }
        Card::Sky(s, day) => sky(p, r, s, *day, l, &plate),
        Card::Song(s) => {
            plate(p);
            let a = R::new(r.x + 10.0, r.cy() - 19.0, 38.0, 38.0);
            if !icon(p, a, "art:music") {
                p.svg(st.svgs.g("music"), a.inset(8.0), th.text());
            }
            two(p, a.r() + 10.0, &s.title, &s.artist);
        }
        Card::App(a, what) => {
            plate(p);
            let q = R::new(r.x + 10.0, r.cy() - 19.0, 38.0, 38.0);
            if !icon(p, q, &a.id) {
                generic_icon(p, q, &a.name);
            }
            two(p, q.r() + 10.0, &a.name, what);
        }
        Card::Note(s) => {
            p.rrect(r, 14.0, C::hex("#ffe27a"));
            p.text_in(s, R::new(r.x + 14.0, r.y, r.w - 28.0, r.h), 14.0, 500, C::rgba(70, 55, 10, 0.95), Align::Left);
        }
        Card::Sum(a, b) | Card::Big(b, a) => {
            plate(p);
            let size = if b.chars().count() > 16 { 22.0 } else { 32.0 };
            p.text_in(b, R::new(r.x + 16.0, r.y + 7.0, r.w - 32.0, 42.0), size, 300, th.text(), Align::Left);
            p.text_in(a, R::new(r.x + 16.0, r.y + 50.0, r.w - 32.0, 18.0), 12.0, 500, th.text2(), Align::Left);
        }
        Card::Gauge(kind, v, off) => {
            plate(p);
            let g = match (kind, *off) {
                (Gauge::Light, _) => "sun",
                (Gauge::Bass, _) => "music",
                (Gauge::Sound, true) => "speakerMute",
                _ => "speaker",
            };
            p.svg(st.svgs.g(g), R::new(r.x + 14.0, r.cy() - 9.0, 18.0, 18.0), th.text());
            let b = R::new(r.x + 44.0, r.cy() - 3.0, r.w - 108.0, 6.0);
            p.rrect(b, 3.0, if dark { C::white(0.2) } else { C::black(0.13) });
            if !off && *v > 0.0 {
                p.rrect(R::new(b.x, b.y, (b.w * v.clamp(0.0, 1.0)).max(6.0), 6.0), 3.0, th.text());
            }
            p.text_in(&format!("{}%", (v * 100.0).round()), R::new(b.r() + 6.0, r.y, 46.0, r.h), 13.0, 600, th.text2(), Align::Right);
        }
        Card::List(v) => {
            plate(p);
            for (i, (a, b)) in v.iter().take(9).enumerate() {
                let q = R::new(r.x + 6.0, r.y + 4.0 + i as f32 * 30.0, r.w - 12.0, 30.0);
                // what can be said is a button
                if b.is_empty() {
                    let hit = Hit::Say(a.clone());
                    if *hover == Some(hit.clone()) {
                        p.rrect(q, 9.0, if dark { C::white(0.12) } else { C::black(0.07) });
                    }
                    hits.add(q, hit);
                }
                let w = p.text_in(b, R::new(q.x + 8.0, q.y, q.w - 16.0, q.h), 13.0, 600, th.text(), Align::Right);
                p.text_in(a, R::new(q.x + 8.0, q.y, (q.w - 24.0 - w).max(40.0), q.h), 13.0, 500, if b.is_empty() { th.text() } else { th.text2() }, Align::Left);
            }
        }
        Card::Sure { yes, no, bad, .. } => {
            let w = (r.w - 10.0) / 2.0;
            for (i, (s, word)) in [(no, l.of("ne", "no")), (yes, l.of("da", "yes"))].into_iter().enumerate() {
                let q = R::new(r.x + i as f32 * (w + 10.0), r.y, w, 36.0);
                let hit = Hit::Say(word.into());
                let over = *hover == Some(hit.clone());
                let c = match (i, bad) {
                    (0, _) => if dark { C::white(if over { 0.24 } else { 0.16 }) } else { C::black(if over { 0.14 } else { 0.08 }) },
                    (_, true) => C::hex("#ff453a").alpha(if over { 0.85 } else { 1.0 }),
                    _ => ACCENT.alpha(if over { 0.85 } else { 1.0 }),
                };
                p.rrect(q, 18.0, c);
                p.text_in(s, q, 13.5, 600, if i == 0 { th.text() } else { C::white(1.0) }, Align::Center);
                hits.add(q, hit);
            }
        }
        Card::Coin(heads) => {
            plate(p);
            let q = R::new(r.cx() - 24.0, r.cy() - 24.0, 48.0, 48.0);
            p.gradient_rrect(q, 24.0, C::hex("#ffe08a"), C::hex("#d99a1b"));
            p.circle_stroke(q.cx(), q.cy(), 20.0, 1.2, C::hex("#a86f0c"));
            p.text_in(if *heads { l.of("G", "H") } else { l.of("P", "T") }, q, 22.0, 700, C::hex("#8a5a06"), Align::Center);
        }
        Card::Dice(v) => {
            plate(p);
            let n = v.len().min(6);
            let x0 = r.cx() - (n as f32 * 54.0 - 10.0) / 2.0;
            for (i, d) in v.iter().take(6).enumerate() {
                let q = R::new(x0 + i as f32 * 54.0, r.cy() - 22.0, 44.0, 44.0);
                p.gradient_rrect(q, 10.0, C::white(1.0), C::hex("#dcdce2"));
                if *d > 6 {
                    p.text_in(&d.to_string(), q, 18.0, 700, C::hex("#1d1d1f"), Align::Center);
                    continue;
                }
                for (k, (dx, dy)) in [(-1, -1), (1, 1), (1, -1), (-1, 1), (-1, 0), (1, 0), (0, 0)].into_iter().enumerate() {
                    let on = if k == 6 { d % 2 == 1 } else { k < (*d as usize / 2) * 2 };
                    if on {
                        p.circle(q.cx() + dx as f32 * 11.5, q.cy() + dy as f32 * 11.5, 3.9, C::hex("#1d1d1f"));
                    }
                }
            }
        }
    }
}

/// "−3°"; never "-0°"
fn deg(t: f32) -> String {
    format!("{}°", t.round() as i32).replace('-', "−")
}

fn sky(p: &mut Paint, r: R, s: &Sky, day: usize, l: Lang, plate: &dyn Fn(&mut Paint)) {
    let th = Theme { dark: p.dark };
    plate(p);
    let glyph = |p: &mut Paint, q: R, code: i32, day: bool| super::widgets::weather_glyph(p, q, code, day, th.text());
    let g = R::new(r.x + 14.0, r.y + 14.0, 42.0, 42.0);
    let of = s.days.get(day).filter(|_| day > 0);
    let (code, big) = match of {
        Some(d) => (d.2, format!("{} / {}", deg(d.0), deg(d.1))),
        None => (s.code, deg(s.temp)),
    };
    glyph(p, g, code, of.is_some() || s.day);
    p.text_in(&big, R::new(g.r() + 12.0, r.y + 10.0, 160.0, 36.0), 28.0, 300, th.text(), Align::Left);
    p.text_in(say::sky_words(code, l), R::new(g.r() + 12.0, r.y + 46.0, r.w - 80.0, 18.0), 12.0, 500, th.text2(), Align::Left);
    p.text_in(&s.place, R::new(r.x + 150.0, r.y + 12.0, r.w - 164.0, 20.0), 13.0, 600, th.text(), Align::Right);
    if s.days.len() < 2 {
        return;
    }
    p.fill(R::new(r.x + 14.0, r.y + 72.0, r.w - 28.0, 1.0), th.sep());
    let n = s.days.len().min(6);
    let w = (r.w - 16.0) / n as f32;
    let today = local_time().wDayOfWeek as i64;
    for (i, d) in s.days.iter().take(n).enumerate() {
        let q = R::new(r.x + 8.0 + i as f32 * w, r.y + 78.0, w, 74.0);
        if i == day && day > 0 {
            p.rrect(q, 9.0, if p.dark { C::white(0.1) } else { C::black(0.06) });
        }
        let name: String = if i == 0 { l.of("danas", "today").into() } else { say::day_name((today + i as i64).rem_euclid(7), l).chars().take(3).collect() };
        p.text_in(&name, R::new(q.x, q.y + 4.0, q.w, 15.0), 11.0, 500, th.text2(), Align::Center);
        glyph(p, R::new(q.cx() - 11.0, q.y + 22.0, 22.0, 22.0), d.2, true);
        p.text_in(&format!("{} {}", deg(d.0), deg(d.1)), R::new(q.x, q.y + 50.0, q.w, 16.0), 11.5, 600, th.text(), Align::Center);
    }
}

/// His orb: three ribbons of light in a ball of glass. P[0] = time, how lively, how visible, dark.
const ORB: &str = r#"
float4 fx(float2 uv, float2 p) {
    float2 q = (uv * 2 - 1) * 1.42;            // the ball has radius 1, the rest is glow
    float t = P[0].x, e = P[0].y;
    float r = length(q);
    float3 warm = float3(1.0, .56, .16), rose = float3(.95, .12, .55), blue = float3(.16, .42, 1.0);
    float3 col = lerp(float3(.07, .03, .12), float3(.16, .05, .20), saturate(.5 - q.y * .5));
    // bent like seen through a lens
    float2 b = q * (1 + .35 * r * r);
    float3 tint[3] = { warm, rose, blue };
    [unroll] for (int i = 0; i < 3; i++) {
        float a = t * (.55 + .17 * i) * (1 + .25 * e) + i * 2.094;
        float2 d = float2(cos(a), sin(a));
        float s = dot(b, d), n = dot(b, float2(-d.y, d.x));
        float wave = .34 * sin(s * 2.4 + t * (1.3 + .4 * i) + i * 1.7) * (1 + .5 * e);
        float w = abs(n - wave);
        float fade = exp(-s * s * .9);
        col += tint[i] * (exp(-w * w * 26) * 1.15 + exp(-w * 3.2) * .34) * fade * (1 + .6 * e);
    }
    col = 1 - exp(-col * 1.35);
    // glass: darker at the edge, a thin rim of light, a soft window at the top left
    float rim = smoothstep(.72, 1.0, r);
    col *= 1 - .45 * rim;
    col += .55 * pow(rim, 5) * float3(1, .86, .95) * saturate(.65 - q.y * .6);
    float2 h = q - float2(-.34, -.5);
    col += .62 * exp(-dot(h * float2(1, 1.9), h * float2(1, 1.9)) * 13);
    float aa = fwidth(r);
    float ball = 1 - smoothstep(1 - aa, 1 + aa, r);
    float3 halo = lerp(rose, r > 1 ? warm : blue, .5 + .5 * sin(atan2(q.y, q.x) + t));
    float glow = (1 - ball) * exp(-(r - 1) * 9) * (.30 + .45 * e);
    return float4(col * ball + halo * glow, ball + glow * .55) * P[0].z;
}
"#;

/// Compile it ahead of time, on a quiet thread.
pub fn warm() {
    let _ = std::thread::Builder::new().name("orb".into()).stack_size(4 << 20).spawn(|| crate::gfx::warm_effect(ORB));
}

/// `--bagley-preview <folder>`: his panel with made-up answers, on no screen.
pub fn cli(args: &[String]) -> bool {
    let Some(i) = args.iter().position(|a| a == "--bagley-preview") else { return false };
    let out = std::path::PathBuf::from(args.get(i + 1).cloned().unwrap_or_else(|| ".".into()));
    let _ = std::fs::create_dir_all(&out);
    register_class();
    let gpu = Gpu::new().expect("gpu");
    crate::gfx::warm_effect(ORB);
    let mut imgs = IconImages::new();
    let c = crate::bagley::brain::sample();
    for dark in [true, false] {
        let mut b = crate::bagley::brain::Brain::seeded(Lang::Hr, 5);
        let mut st = crate::selftest::state();
        st.dark = dark;
        let m = Mon { rc: RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, work: RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, primary: true, scale: 2.0 };
        for (n, q) in ["", "stavi tajmer 10 minuta za pizzu", "kakvo je vrijeme sutra", "koliko je 15% od 240", "ugasi kompjuter", "ne", "stavi zvuk na 30", "sta mozes", "otvori discord", "turn on dark mode", "baci kocku", "baci novčić", "koliko je sati", "zapiši kupiti kruh", "što svira"].iter().enumerate() {
            let mut w = BagleyPanel::new();
            w.show(&gpu, &m, b.ideas(&c), Lang::Hr, 100.0);
            if q.is_empty() {
                w.insert("otvori chrome i st");
            } else {
                let a = b.ask(q, &c);
                w.push_answer(q, a, 100.0);
            }
            for k in 1..90 {
                w.tick(&gpu, &b.timers, 100.0 + k as f64 / 30.0);
            }
            let f = out.join(format!("bagley-{}{n:02}.png", if dark { "" } else { "light-" }));
            if let Some(x) = &mut w.win {
                x.capture = Some(f);
            }
            w.paint(&gpu, &st, &b.timers, (c.now, c.offset), 103.0, &mut |p, r, id| match imgs.art.get(p.gpu, id.strip_prefix("art:").unwrap_or("")) {
                Some(i) => {
                    art::draw_icon(p, i, r, &Default::default());
                    true
                }
                None => false,
            });
            w.vanish();
        }
    }
    true
}
