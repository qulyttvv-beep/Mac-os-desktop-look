// A small label under what the pointer rests on in the menu bar.
use super::*;
use crate::gfx::{Align, R};
use crate::util::now;

const WAIT: f64 = 0.55;

pub struct Tip {
    pub win: Win,
    text: String,
    at: (i32, i32),
    due: Option<f64>,
}

impl Tip {
    pub fn new(gpu: &Gpu) -> Tip {
        let mut win = Win::new(gpu, Style::Bar, "Tip");
        win.set_through(true);
        Tip { win, text: String::new(), at: (0, 0), due: None }
    }

    /// Show `text` with its top centre at (x, y) screen px, after a moment.
    pub fn want(&mut self, text: &str, x: i32, y: i32) {
        // the first lines of what some programs write there
        let t: Vec<&str> = text.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).take(3).collect();
        let t = t.join("  ·  ");
        if t.is_empty() {
            return self.hide();
        }
        if t == self.text && self.at == (x, y) && (self.win.shown || self.due.is_some()) {
            return;
        }
        let up = self.win.shown;
        self.text = t;
        self.at = (x, y);
        self.due = Some(now() + if up { 0.0 } else { WAIT });
        self.win.show(false);
    }

    pub fn hide(&mut self) {
        self.due = None;
        self.win.show(false);
    }

    /// A tip is on its way.
    pub fn waiting(&self) -> bool {
        self.due.is_some()
    }

    pub fn tick(&mut self, gpu: &Gpu, m: Option<Mon>) {
        let (Some(due), Some(m)) = (self.due, m) else { return };
        if now() < due {
            return;
        }
        self.due = None;
        let (tw, _) = gpu.measure(&self.text, 12.5, 500);
        let w = tw.min(420.0).ceil() + 22.0;
        let half = (w * m.scale / 2.0) as i32;
        let x = (self.at.0 - half).clamp(m.rc.left + 4, (m.rc.right - 2 * half - 4).max(m.rc.left + 4));
        self.win.place(gpu, x, self.at.1, w, 26.0, m.scale);
        self.win.show(true);
        self.win.raise();
    }

    pub fn paint(&mut self, gpu: &Gpu, dark: bool) {
        let text = &self.text;
        self.win.draw(gpu, dark, &mut |p| {
            let r = R::new(0.5, 0.5, p.w - 1.0, 24.0);
            p.rrect(r, 7.0, if dark { C::rgba(44, 44, 50, 0.96) } else { C::rgba(248, 248, 250, 0.97) });
            p.rrect_stroke(r, 7.0, 0.5, if dark { C::white(0.22) } else { C::black(0.16) });
            p.text_in(text, r.inset2(10.0, 0.0), 12.5, 500, if dark { C::hex("#f5f5f7") } else { C::hex("#1d1d1f") }, Align::Center);
        });
    }
}
