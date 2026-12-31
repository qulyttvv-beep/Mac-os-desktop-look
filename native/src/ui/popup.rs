// The one popup window: menu bar menus, the Dock and widget context menus, Control Center,
// the calendar, Wi-Fi and battery status, About This PC, Desktop Settings, the wallpaper
// picker and power confirmations. A glass panel inside a transparent margin (its shadow).
use super::*;
use crate::app::{Act, State};
use crate::gfx::{Align, Glass, R};
use serde_json::json;

const PAD: f32 = 26.0;
const ROW: f32 = 22.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Menu(String),
    Control,
    Clock,
    Wifi,
    Battery,
    About,
    Settings,
    Wallpaper,
    Confirm(String),
    EqSetup,
    Music,
    DockMenu(String),
    WidgetMenu(String),
}

#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    pub sc: String,
    pub act: Option<Act>,
}
fn it(label: &str, sc: &str, act: Act) -> Item {
    Item { label: label.into(), sc: sc.into(), act: Some(act) }
}
fn sep() -> Item {
    Item { label: "-".into(), sc: String::new(), act: None }
}

#[derive(Clone, Debug, PartialEq)]
enum H {
    Item(usize),
    Act(Act),
    Slider(u32, R),
    Month(i32),
}

pub struct Popup {
    pub win: Win,
    pub kind: Option<Kind>,
    items: Vec<Item>,
    hi: Option<usize>,
    hits: Hits<H>,
    anchor: (i32, i32, bool),
    size: (f32, f32),
    drag: Option<(u32, R)>,
    drag_sent: f64,
    month: i32, // months from now (calendar)
    scroll: f32,
    content_h: f32,
    hover: Option<(f32, f32)>,
    copied: u8,
}

pub const KINDS: [&str; 15] = ["Currents", "Galaxies", "Ribbons", "Petals", "Magnetic", "Circuit", "Starbursts", "Curtains", "Shapes", "Ring Bands", "Infinity", "Zigzag", "Pulse Rings", "Silk", "Interference"];

impl Popup {
    pub fn new(gpu: &Gpu) -> Popup {
        Popup { win: Win::new(gpu, Style::Popup, "Mac Desktop Popup"), kind: None, items: vec![], hi: None, hits: Hits::default(), anchor: (0, 0, false), size: (0.0, 0.0), drag: None, drag_sent: 0.0, month: 0, scroll: 0.0, content_h: 0.0, hover: None, copied: 0 }
    }
    pub fn is_open(&self) -> bool {
        self.kind.is_some() && self.win.shown
    }
    pub fn key(&self) -> String {
        match &self.kind {
            Some(Kind::Menu(k)) => k.clone(),
            Some(Kind::Control) => "control".into(),
            Some(Kind::Clock) => "clock".into(),
            Some(Kind::Wifi) => "wifi".into(),
            Some(Kind::Battery) => "battery".into(),
            _ => String::new(),
        }
    }
    pub fn animating(&self) -> bool {
        false
    }
    pub fn close(&mut self) {
        self.kind = None;
        self.drag = None;
        self.win.show(false);
        // free the swap chain memory while closed
        self.items.clear();
    }

    /// Open `kind` under (x, y) screen px (right edge at x when `right`).
    pub fn open(&mut self, gpu: &Gpu, st: &State, kind: Kind, x: i32, y: i32, right: bool, above: bool) {
        self.items = match &kind {
            Kind::Menu(k) => menu_defs(k, st),
            _ => vec![],
        };
        self.month = 0;
        self.scroll = 0.0;
        self.hi = None;
        self.copied = 0;
        self.kind = Some(kind);
        self.anchor = (x, if above { y - 4 } else { y }, right);
        self.relayout(gpu, st);
        if above {
            // tray: open above the pointer
            let h = (self.size.1 * self.win.scale) as i32;
            let nx = self.win.x;
            let ny = (y - h).max(0);
            self.win.place(gpu, nx, ny, self.size.0 + PAD * 2.0, self.size.1 + PAD * 2.0, self.win.scale);
        }
        self.win.show(true);
        self.win.dirty = true;
    }

    pub fn open_list(&mut self, gpu: &Gpu, st: &State, kind: Kind, defs: Vec<(String, String, Option<Act>)>, x: i32, y: i32) {
        self.items = defs.into_iter().map(|(label, sc, act)| Item { label, sc, act }).collect();
        self.hi = None;
        self.kind = Some(kind);
        // context menus open above the point (the Dock is at the bottom)
        self.anchor = (x, y, false);
        self.relayout(gpu, st);
        let s = self.win.scale;
        let w = ((self.size.0 + PAD * 2.0) * s) as i32;
        let h = ((self.size.1 + PAD * 2.0) * s) as i32;
        let m = monitor_rect_at(x, y);
        let nx = (x - w / 2).clamp(m.left, m.right - w);
        let ny = (y - h + (PAD * s) as i32).clamp(m.top, m.bottom - h);
        self.win.place(gpu, nx, ny, self.size.0 + PAD * 2.0, self.size.1 + PAD * 2.0, s);
        self.win.show(true);
        self.win.dirty = true;
    }

    /// Size the panel for its content and place it at the anchor.
    pub fn relayout(&mut self, gpu: &Gpu, st: &State) {
        let Some(kind) = self.kind.clone() else { return };
        let (ax, ay, right) = self.anchor;
        let scale = monitor_scale_at(ax, ay);
        let (w, h) = match &kind {
            Kind::Menu(_) | Kind::DockMenu(_) | Kind::WidgetMenu(_) => {
                let mut w: f32 = 230.0;
                let mut h = 10.0;
                for i in &self.items {
                    if i.label == "-" {
                        h += 11.0;
                    } else {
                        h += ROW;
                        let lw = gpu.measure(&i.label, 13.3, 400).0.min(420.0);
                        let sw = if i.sc.is_empty() || i.sc == HEAD { 0.0 } else { gpu.measure(&i.sc, 13.3, 400).0 + 30.0 };
                        w = w.max(lw + sw + 34.0);
                    }
                }
                (w, h)
            }
            Kind::Control => (330.0, control_height(st)),
            Kind::Clock => (282.0, 310.0),
            Kind::Wifi => (280.0, 156.0),
            Kind::Battery => (280.0, 150.0),
            Kind::About => (330.0, 388.0),
            Kind::Settings => {
                let m = monitor_rect_at(ax, ay);
                let max = ((m.bottom - ay) as f32 / scale - PAD * 2.0 - 30.0).max(300.0);
                (400.0, settings_height().min(max))
            }
            Kind::Wallpaper => (436.0, 560.0),
            Kind::Confirm(_) => (300.0, 132.0),
            Kind::EqSetup => (440.0, 384.0),
            Kind::Music => (420.0, 466.0),
        };
        self.size = (w, h);
        let m = monitor_rect_at(ax, ay);
        let (pw, ph) = (((w + PAD * 2.0) * scale) as i32, ((h + PAD * 2.0) * scale) as i32);
        let pad = (PAD * scale) as i32;
        let centred = matches!(kind, Kind::About | Kind::Settings | Kind::Wallpaper | Kind::Confirm(_) | Kind::EqSetup | Kind::Music);
        let mut x = if centred {
            ax - pw / 2
        } else if right {
            ax - pw + pad
        } else {
            ax - pad
        };
        let mut y = ay - pad + (if centred { 0.0 } else { 3.0 } * scale) as i32;
        x = x.clamp(m.left - pad, (m.right - pw + pad).max(m.left - pad));
        y = y.clamp(m.top - pad, (m.bottom - ph + pad).max(m.top - pad));
        self.win.place(gpu, x, y, w + PAD * 2.0, h + PAD * 2.0, scale);
        self.win.dirty = true;
    }

    pub fn tick(&mut self, _st: &State) {}

    pub fn event(&mut self, gpu: &Gpu, st: &State, ev: &Ev, acts: &mut Vec<Act>) {
        match *ev {
            Ev::Active(_, false) => {
                // the equalizer set-up stays while you follow its steps in Chrome
                if self.kind.is_some() && !matches!(self.kind, Some(Kind::EqSetup)) {
                    acts.push(Act::ClosePopup);
                }
            }
            Ev::Move(_, x, y) => {
                self.hover = Some((x, y));
                if let Some((id, r)) = self.drag {
                    let v = slide(id, r, x, y);
                    if crate::util::now() - self.drag_sent > 0.03 {
                        self.drag_sent = crate::util::now();
                        acts.push(slider_act(id, v, st));
                    }
                    return;
                }
                let hi = match self.hits.at(x, y) {
                    Some(H::Item(i)) => Some(i),
                    _ => None,
                };
                if hi != self.hi {
                    self.hi = hi;
                }
                self.win.dirty = true;
            }
            Ev::Leave(_) => {
                self.hover = None;
                if self.drag.is_none() {
                    self.hi = None;
                }
                self.win.dirty = true;
            }
            Ev::Down(_, x, y, 0) => {
                if x < PAD - 2.0 || y < PAD - 2.0 || x > PAD + self.size.0 + 2.0 || y > PAD + self.size.1 + 2.0 {
                    acts.push(Act::ClosePopup);
                    return;
                }
                match self.hits.at(x, y) {
                    Some(H::Slider(id, r)) => {
                        self.drag = Some((id, r));
                        let v = slide(id, r, x, y);
                        acts.push(slider_act(id, v, st));
                    }
                    Some(H::Act(a)) => {
                        if let Act::EqSetup(n @ (1 | 2)) = a {
                            self.copied = n;
                            self.win.dirty = true;
                        }
                        acts.push(a)
                    }
                    Some(H::Month(d)) => {
                        self.month += d;
                        self.win.dirty = true;
                    }
                    _ => {}
                }
            }
            Ev::Up(_, x, y, 0) => {
                if let Some((id, r)) = self.drag.take() {
                    let v = slide(id, r, x, y);
                    acts.push(slider_act(id, v, st));
                    return;
                }
                if let Some(H::Item(i)) = self.hits.at(x, y) {
                    if let Some(a) = self.items.get(i).and_then(|i| i.act.clone()) {
                        acts.push(a);
                    }
                }
            }
            Ev::Wheel(_, d) => {
                if matches!(self.kind, Some(Kind::Settings)) {
                    let max = (self.content_h - self.size.1).max(0.0);
                    self.scroll = (self.scroll - d * 60.0).clamp(0.0, max);
                    self.win.dirty = true;
                }
            }
            Ev::Key(_, vk, true) => {
                let n = self.items.len();
                match vk {
                    0x1b => acts.push(Act::ClosePopup),
                    0x28 | 0x26 if n > 0 => {
                        let mut i = self.hi.unwrap_or(if vk == 0x28 { n - 1 } else { 0 });
                        for _ in 0..n {
                            i = if vk == 0x28 { (i + 1) % n } else { (i + n - 1) % n };
                            if self.items[i].label != "-" && self.items[i].act.is_some() {
                                break;
                            }
                        }
                        self.hi = Some(i);
                        self.win.dirty = true;
                    }
                    0x0d => {
                        if let Some(a) = self.hi.and_then(|i| self.items.get(i)).and_then(|i| i.act.clone()) {
                            acts.push(a);
                        } else if let Some(Kind::Confirm(op)) = &self.kind {
                            acts.push(Act::Power(op.clone()));
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        let _ = gpu;
    }

    pub fn paint(&mut self, gpu: &Gpu, st: &State) {
        let Some(kind) = self.kind.clone() else { return };
        let dark = st.dark;
        let th = Theme { dark };
        let (w, h) = self.size;
        let panel = R::new(PAD, PAD, w, h);
        let lg = st.liquid_glass;
        let items = self.items.clone();
        let hi = self.hi;
        let month = self.month;
        let copied = self.copied;
        let scroll = self.scroll;
        let hover = self.hover;
        let mut content_h = self.content_h;
        let hits = &mut self.hits;
        self.win.draw(gpu, dark, &mut |p| {
            hits.clear();
            let radius = match kind {
                Kind::Menu(_) | Kind::DockMenu(_) | Kind::WidgetMenu(_) => 10.0,
                _ => 18.0,
            };
            let tint = th.menu_tint();
            p.glass(panel, &Glass { radius, band: 12.0, disp: if lg { 22.0 } else { 0.0 }, frost: if lg { 0.55 } else { 0.9 }, tint, rim: 1.0, shadow: 0.32, shadow_blur: 20.0, shadow_y: 10.0, opacity: 1.0, pointer: None });
            p.rrect_stroke(panel.inset(0.25), radius, 0.5, if dark { C::white(0.18) } else { C::black(0.12) });
            match &kind {
                Kind::Menu(_) | Kind::DockMenu(_) | Kind::WidgetMenu(_) => {
                    let mut y = panel.y + 5.0;
                    for (i, item) in items.iter().enumerate() {
                        if item.label == "-" {
                            p.fill(R::new(panel.x + 10.0, y + 5.0, w - 20.0, 1.0), th.sep());
                            y += 11.0;
                            continue;
                        }
                        let r = R::new(panel.x + 5.0, y, w - 10.0, ROW);
                        let enabled = item.act.is_some();
                        let on = hi == Some(i) && enabled;
                        if on {
                            p.rrect(r, 5.0, MENU_HI);
                        }
                        if item.sc == HEAD && !enabled {
                            p.text_in(&item.label, R::new(r.x + 10.0, r.y + 2.0, r.w - 20.0, r.h - 2.0), 11.5, 600, th.text2(), Align::Left);
                            y += ROW;
                            continue;
                        }
                        let c = if on { C::white(1.0) } else if enabled { th.text() } else { th.text3() };
                        p.text_in(&item.label, R::new(r.x + 10.0, r.y, r.w - 20.0, r.h), 13.3, 400, c, Align::Left);
                        if !item.sc.is_empty() {
                            let sc = if on { C::white(0.85) } else { th.text2() };
                            p.text_in(&item.sc, R::new(r.x + 10.0, r.y, r.w - 20.0, r.h), 13.3, 400, sc, Align::Right);
                        }
                        hits.add(r, H::Item(i));
                        y += ROW;
                    }
                }
                Kind::Control => paint_control(p, hits, st, panel, hover),
                Kind::Clock => paint_clock(p, hits, st, panel, month),
                Kind::Wifi => paint_wifi(p, hits, st, panel),
                Kind::Battery => paint_battery(p, hits, st, panel),
                Kind::About => paint_about(p, hits, st, panel),
                Kind::Settings => {
                    content_h = paint_settings(p, hits, st, panel, scroll);
                }
                Kind::Wallpaper => paint_wallpaper(p, hits, st, panel, hover),
                Kind::Confirm(op) => paint_confirm(p, hits, st, panel, op),
                Kind::EqSetup => paint_eqsetup(p, hits, st, panel, hover, copied),
                Kind::Music => paint_music(p, hits, st, panel, hover),
            }
        });
        self.content_h = content_h;
    }
}

/// In place of a shortcut: this row is the heading of the ones below it.
pub const HEAD: &str = "#";

fn monitor_rect_at(x: i32, y: i32) -> RECT {
    monitors().into_iter().find(|m| x >= m.rc.left && x < m.rc.right && y >= m.rc.top && y < m.rc.bottom).map(|m| m.rc).unwrap_or(RECT { left: 0, top: 0, right: 1920, bottom: 1080 })
}

/// Where along a slider (x, y) is, 0..1: the Music panel's band sliders (20..25) stand up.
fn slide(id: u32, r: R, x: f32, y: f32) -> f32 {
    if (20..25).contains(&id) {
        (1.0 - (y - r.y) / r.h).clamp(0.0, 1.0)
    } else {
        ((x - r.x) / r.w).clamp(0.0, 1.0)
    }
}

fn slider_act(id: u32, v: f32, st: &State) -> Act {
    match id {
        20..=24 => {
            // a band: 0..2, sticking at 1 (as designed) near the middle
            let mut g = music_gains(st);
            let x = v * 2.0;
            g[(id - 20) as usize] = if (x - 1.0).abs() < 0.05 { 1.0 } else { (x * 20.0).round() / 20.0 };
            Act::Set("wallpaper.music.gains".into(), json!(g))
        }
        25 => Act::Set("wallpaper.music.strength".into(), json!(((v * 2.0) * 20.0).round() / 20.0)),
        26 => Act::Set("wallpaper.music.punch".into(), json!((v * 20.0).round() / 20.0)),
        0 => Act::Volume(v),
        1 => Act::MicVolume(v),
        2 => Act::Set("dock.size".into(), json!((24.0 + v * (96.0 - 24.0)).round())),
        3 => Act::Set("dock.magnifyScale".into(), json!(((1.0 + v * 1.5) * 100.0).round() / 100.0)),
        4 => Act::Set("eq.bass".into(), json!((v * 15.0).round())),
        5 => Act::Set("eq.boost".into(), json!(((1.0 + v) * 20.0).round() / 20.0)),
        n if n >= 10 => {
            let i = (n - 10) as usize;
            let m = st.info.mons.iter().find(|m| m.index == i);
            let (mn, mx) = m.map(|m| (m.min, m.max)).unwrap_or((0, 100));
            Act::Brightness(i, mn + ((mx - mn) as f32 * v).round() as u32)
        }
        _ => Act::Refresh,
    }
}

// ------------------------------------------------------------------ menus
fn menu_defs(k: &str, st: &State) -> Vec<Item> {
    let a = st.fg_name.as_str();
    let f = st.fg_finder;
    let keys = |s: &str| Act::Keys(s.into());
    let uri = |s: &str| Act::Uri(s.into());
    let open = |s: &str| Act::Open(s.into());
    match k {
        "logo" => vec![
            it("About This PC", "", open("about")),
            sep(),
            it("Launchpad", "Win", open("launchpad")),
            it("System Settings…", "", uri("ms-settings:")),
            it("App Store…", "", uri("ms-windows-store:")),
            it("Desktop Settings…", "", open("settings")),
            it("Wallpaper…", "", open("wallpaper")),
            sep(),
            it("Force Quit…", "Ctrl+Shift+Esc", open("taskmgr")),
            sep(),
            it("Sleep", "", Act::Power("sleep".into())),
            it("Restart…", "", Act::Confirm("restart".into())),
            it("Shut Down…", "", Act::Confirm("shutdown".into())),
            sep(),
            it("Lock Screen", "Win+L", Act::Power("lock".into())),
            it(&format!("Log Out {}…", st.user), "", Act::Confirm("logout".into())),
            sep(),
            it("Quit Mac Desktop", "", Act::Quit),
        ],
        "input" => {
            let mut v: Vec<Item> = st.layouts.iter().map(|l| it(&format!("{}{}", if l.short == st.input { "✓ " } else { "    " }, l.name), &l.short, Act::Layout(l.id))).collect();
            v.push(sep());
            v.push(it("Keyboard Settings…", "", uri("ms-settings:regionlanguage")));
            v
        }
        "tray" => vec![it("Desktop Settings…", "", open("settings")), it("Wallpaper…", "", open("wallpaper")), it("Launchpad", "", open("launchpad")), sep(), it("Quit Mac Desktop", "", Act::Quit)],
        "app" if f => vec![it("Desktop Settings…", "", open("settings")), sep(), it("Empty Trash…", "", Act::EmptyTrash), sep(), it("Hide Others", "", Act::AppOp("hideOthers".into())), it("Show All", "", Act::AppOp("showAll".into()))],
        "app" => vec![
            it(&format!("Hide {a}"), "", Act::AppOp("hide".into())),
            it("Hide Others", "", Act::AppOp("hideOthers".into())),
            it("Show All", "", Act::AppOp("showAll".into())),
            sep(),
            it(&format!("Quit {a}"), "Alt+F4", Act::AppOp("quit".into())),
        ],
        "menu:File" if f => vec![
            it("New Finder Window", "Ctrl+N", Act::Explorer(String::new())),
            it("New Folder", "Ctrl+Shift+N", keys("ctrl+shift+n")),
            it("New Tab", "Ctrl+T", keys("ctrl+t")),
            sep(),
            it("Open", "Enter", keys("enter")),
            it("Rename", "F2", keys("f2")),
            it("Get Info", "Alt+Enter", keys("alt+enter")),
            sep(),
            it("Move to Trash", "Delete", keys("delete")),
            sep(),
            it("Close Window", "Ctrl+W", keys("ctrl+w")),
        ],
        "menu:File" => vec![
            it("New Window", "Ctrl+N", keys("ctrl+n")),
            it("New Tab", "Ctrl+T", keys("ctrl+t")),
            it("Open…", "Ctrl+O", keys("ctrl+o")),
            sep(),
            it("Save", "Ctrl+S", keys("ctrl+s")),
            it("Save As…", "Ctrl+Shift+S", keys("ctrl+shift+s")),
            sep(),
            it("Print…", "Ctrl+P", keys("ctrl+p")),
            sep(),
            it("Close Tab", "Ctrl+W", keys("ctrl+w")),
            it("Close Window", "Alt+F4", Act::WinOp("close".into())),
        ],
        "menu:Edit" => vec![
            it("Undo", "Ctrl+Z", keys("ctrl+z")),
            it("Redo", "Ctrl+Y", keys("ctrl+y")),
            sep(),
            it("Cut", "Ctrl+X", keys("ctrl+x")),
            it("Copy", "Ctrl+C", keys("ctrl+c")),
            it("Paste", "Ctrl+V", keys("ctrl+v")),
            it("Select All", "Ctrl+A", keys("ctrl+a")),
            sep(),
            it("Find…", "Ctrl+F", keys("ctrl+f")),
            sep(),
            it("Emoji & Symbols", "Win+.", keys("win+period")),
        ],
        "menu:View" if f => vec![
            it("as Icons", "Ctrl+Shift+2", keys("ctrl+shift+2")),
            it("as List", "Ctrl+Shift+5", keys("ctrl+shift+5")),
            it("as Details", "Ctrl+Shift+6", keys("ctrl+shift+6")),
            it("as Tiles", "Ctrl+Shift+7", keys("ctrl+shift+7")),
            sep(),
            it("Show Preview Pane", "Alt+P", keys("alt+p")),
            it("Show Details Pane", "Alt+Shift+P", keys("alt+shift+p")),
            sep(),
            it("Refresh", "F5", keys("f5")),
            sep(),
            {
                let hidden = st.settings["desktop"]["hideIcons"].as_bool().unwrap_or(false);
                it(if hidden { "Show Desktop Icons" } else { "Hide Desktop Icons" }, "", Act::Set("desktop.hideIcons".into(), json!(!hidden)))
            },
        ],
        "menu:View" => vec![
            it("Zoom In", "Ctrl +", keys("ctrl+plus")),
            it("Zoom Out", "Ctrl −", keys("ctrl+minus")),
            it("Actual Size", "Ctrl+0", keys("ctrl+0")),
            sep(),
            it("Reload", "F5", keys("f5")),
            sep(),
            it("Enter Full Screen", "F11", keys("f11")),
        ],
        "menu:Go" => vec![
            it("Back", "Alt+←", keys("alt+left")),
            it("Forward", "Alt+→", keys("alt+right")),
            it("Enclosing Folder", "Alt+↑", keys("alt+up")),
            sep(),
            it("Home", "", Act::Explorer(format!("\"{}\"", std::env::var("USERPROFILE").unwrap_or_default()))),
            it("Desktop", "", Act::Folder("desktop".into())),
            it("Documents", "", Act::Folder("documents".into())),
            it("Downloads", "", Act::Folder("downloads".into())),
            it("Pictures", "", Act::Folder("pictures".into())),
            it("Music", "", Act::Folder("music".into())),
            it("Videos", "", Act::Folder("videos".into())),
            sep(),
            it("Applications", "", open("launchpad")),
            it("Computer", "", Act::Explorer("shell:MyComputerFolder".into())),
            it("Network", "", Act::Explorer("shell:NetworkPlacesFolder".into())),
            it("Trash", "", Act::Explorer("shell:RecycleBinFolder".into())),
        ],
        "menu:Window" => vec![
            it("Minimize", "Win+↓", Act::WinOp("minimize".into())),
            it("Zoom", "", Act::WinOp("zoom".into())),
            it(if st.fg_fills { "✓ Fill Screen Without Borders" } else { "Fill Screen Without Borders" }, "", Act::WinOp("fill".into())),
            sep(),
            it("Tile Window to Left of Screen", "Win+←", keys("win+left")),
            it("Tile Window to Right of Screen", "Win+→", keys("win+right")),
            it("Snap Layouts…", "Win+Z", keys("win+z")),
            sep(),
            it("Mission Control", "Win+Tab", keys("win+tab")),
            it("Show Desktop", "Win+D", keys("win+d")),
            sep(),
            it("Close Window", "", Act::WinOp("close".into())),
        ],
        "menu:Help" => vec![
            it(&format!("{a} Help"), "", uri(&format!("https://www.google.com/search?q={}", url_q(&format!("{a} help"))))),
            it("Windows Keyboard Shortcuts", "", uri("https://www.google.com/search?q=windows+11+keyboard+shortcuts")),
            sep(),
            it("Mac Desktop Settings…", "", open("settings")),
        ],
        _ => vec![],
    }
}

pub fn url_q(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => o.push(b as char),
            b' ' => o.push('+'),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

// ------------------------------------------------------------------ shared controls
fn module(p: &mut Paint, r: R, dark: bool) {
    p.rrect(r, 14.0, if dark { C::white(0.08) } else { C::white(0.5) });
    p.rrect_stroke(r.inset(0.25), 14.0, 0.5, if dark { C::white(0.1) } else { C::black(0.06) });
}

fn round_btn(p: &mut Paint, cx: f32, cy: f32, rad: f32, on: bool, glyph: &str, dark: bool) {
    let bg = if on { crate::gfx::ACCENT } else if dark { C::white(0.16) } else { C::black(0.08) };
    p.circle(cx, cy, rad, bg);
    let fg = if on { C::white(1.0) } else if dark { C::white(0.9) } else { C::black(0.75) };
    let g = rad * 1.05;
    p.svg(glyph, R::new(cx - g / 2.0, cy - g / 2.0, g, g), fg);
}

fn toggle(p: &mut Paint, r: R, on: bool, dark: bool) {
    // r: 38 x 22
    let bg = if on { C::hex("#34c759") } else if dark { C::white(0.2) } else { C::black(0.12) };
    p.rrect(r, r.h / 2.0, bg);
    let kx = if on { r.r() - r.h / 2.0 } else { r.x + r.h / 2.0 };
    p.circle(kx, r.cy() + 0.6, r.h / 2.0 - 2.0, C::black(0.12));
    p.circle(kx, r.cy(), r.h / 2.0 - 2.0, C::white(1.0));
}

fn slider(p: &mut Paint, hits: &mut Hits<H>, id: u32, r: R, v: f32, glyph: &str, dark: bool) {
    let v = v.clamp(0.0, 1.0);
    p.rrect(r, r.h / 2.0, if dark { C::white(0.14) } else { C::black(0.08) });
    let fw = (r.h + (r.w - r.h) * v).max(r.h);
    p.rrect(R::new(r.x, r.y, fw, r.h), r.h / 2.0, C::white(if dark { 0.92 } else { 1.0 }));
    if !dark {
        p.rrect_stroke(R::new(r.x, r.y, fw, r.h).inset(0.25), r.h / 2.0, 0.5, C::black(0.1));
    }
    let g = r.h - 8.0;
    if !glyph.is_empty() {
        p.svg(glyph, R::new(r.x + 5.0, r.y + 4.0, g, g), C::black(0.55));
    }
    hits.add(R::new(r.x - 4.0, r.y - 6.0, r.w + 8.0, r.h + 12.0), H::Slider(id, r));
}

fn seg(p: &mut Paint, hits: &mut Hits<H>, r: R, opts: &[(&str, Act)], sel: usize, dark: bool) {
    p.rrect(r, 7.0, if dark { C::white(0.1) } else { C::black(0.06) });
    let w = r.w / opts.len() as f32;
    for (i, (label, a)) in opts.iter().enumerate() {
        let cr = R::new(r.x + w * i as f32 + 2.0, r.y + 2.0, w - 4.0, r.h - 4.0);
        if i == sel {
            p.rrect(cr, 5.5, if dark { C::white(0.28) } else { C::white(1.0) });
            if !dark {
                p.rrect_stroke(cr, 5.5, 0.5, C::black(0.1));
            }
        }
        let th = Theme { dark };
        p.text_in(label, cr, 12.0, if i == sel { 600 } else { 500 }, th.text(), Align::Center);
        hits.add(cr, H::Act(a.clone()));
    }
}

fn title(p: &mut Paint, s: &str, x: f32, y: f32, dark: bool) {
    p.text(s, x, y, 13.0, 700, Theme { dark }.text(), 0.0);
}

fn link_row(p: &mut Paint, hits: &mut Hits<H>, r: R, label: &str, a: Act, hover: Option<(f32, f32)>, dark: bool) {
    let th = Theme { dark };
    if hover.map(|(x, y)| r.has(x, y)).unwrap_or(false) {
        p.rrect(r, 6.0, if dark { C::white(0.1) } else { C::black(0.06) });
    }
    p.text_in(label, R::new(r.x + 10.0, r.y, r.w - 20.0, r.h), 13.0, 500, th.text(), Align::Left);
    hits.add(r, H::Act(a));
}

// ------------------------------------------------------------------ Control Center
fn control_height(st: &State) -> f32 {
    let mut h = 12.0 + 96.0 + 10.0; // connectivity
    let nm = st.info.mons.len();
    if nm > 0 {
        h += 34.0 + nm as f32 * 30.0 + 10.0;
    }
    h += 34.0 + 30.0 + st.info.outs.len().min(4) as f32 * 26.0 + 10.0; // sound
    h += 34.0 + 30.0 + 10.0; // mic
    h += 128.0 + 10.0; // equalizer
    if st.info.media.as_ref().map(|m| !m.title.is_empty()).unwrap_or(false) {
        h += 70.0 + 10.0;
    }
    let nb = st.info.batteries.len().min(5);
    if nb > 0 {
        h += 34.0 + nb as f32 * 24.0 + 6.0 + 10.0; // device batteries
    }
    h += 84.0 + 10.0; // tiles
    h += 2.0 * 28.0 + 8.0;
    h
}

fn paint_control(p: &mut Paint, hits: &mut Hits<H>, st: &State, panel: R, hover: Option<(f32, f32)>) {
    let dark = st.dark;
    let th = Theme { dark };
    let x = panel.x + 12.0;
    let w = panel.w - 24.0;
    let mut y = panel.y + 12.0;
    let s = &st.settings;
    // connectivity: Wi-Fi, Bluetooth, Dark Mode
    let r = R::new(x, y, w, 96.0);
    module(p, r, dark);
    let cols = [
        ("Wi-Fi", if st.wifi.connected { st.wifi.ssid.clone().unwrap_or("On".into()) } else if st.wifi.has_wifi { "Not Connected".into() } else if st.online { "Ethernet".into() } else { "Off".into() }, st.wifi.connected || (!st.wifi.has_wifi && st.online), st.svgs.g(if st.wifi.has_wifi { "wifi" } else { "ethernet" }).to_string(), Act::Uri("ms-settings:network".into())),
        ("Bluetooth", match st.info.bt { Some(true) => "On".into(), Some(false) => "Off".into(), None => "…".into() }, st.info.bt == Some(true), st.svgs.g("bluetooth").to_string(), Act::Bluetooth(st.info.bt != Some(true))),
        ("Dark Mode", if dark { "On".into() } else { "Off".into() }, dark, st.svgs.g("moon").to_string(), Act::DarkMode(!dark)),
    ];
    let cw = w / 3.0;
    for (i, (name, sub, on, glyph, a)) in cols.iter().enumerate() {
        let cx = x + cw * i as f32 + cw / 2.0;
        round_btn(p, cx, y + 32.0, 17.0, *on, glyph, dark);
        p.text_in(name, R::new(cx - cw / 2.0 + 4.0, y + 54.0, cw - 8.0, 16.0), 12.0, 600, th.text(), Align::Center);
        p.text_in(sub, R::new(cx - cw / 2.0 + 4.0, y + 70.0, cw - 8.0, 14.0), 11.0, 400, th.text2(), Align::Center);
        hits.add(R::new(cx - cw / 2.0, y, cw, 96.0), H::Act(a.clone()));
    }
    y += 96.0 + 10.0;
    // display brightness
    if !st.info.mons.is_empty() {
        let n = st.info.mons.len();
        let r = R::new(x, y, w, 34.0 + n as f32 * 30.0);
        module(p, r, dark);
        title(p, "Display", x + 12.0, y + 10.0, dark);
        for (i, m) in st.info.mons.iter().enumerate() {
            let v = if m.max > m.min { (m.value - m.min) as f32 / (m.max - m.min) as f32 } else { 0.0 };
            let sr = R::new(x + 12.0, y + 34.0 + i as f32 * 30.0, w - 24.0, 22.0);
            slider(p, hits, 10 + m.index as u32, sr, v, st.svgs.g("sun"), dark);
        }
        y += r.h + 10.0;
    }
    // sound
    let outs = &st.info.outs;
    let nr = outs.len().min(4);
    let r = R::new(x, y, w, 34.0 + 30.0 + nr as f32 * 26.0);
    module(p, r, dark);
    title(p, "Sound", x + 12.0, y + 10.0, dark);
    let vol = st.info.vol.map(|l| if l.muted { 0.0 } else { l.level }).unwrap_or(0.0);
    let muted = st.info.vol.map(|l| l.muted).unwrap_or(false);
    let sr = R::new(x + 12.0, y + 34.0, w - 24.0 - 30.0, 22.0);
    slider(p, hits, 0, sr, vol, st.svgs.g(if muted || vol < 0.01 { "speakerMute" } else { "speaker" }), dark);
    let mr = R::new(sr.r() + 6.0, sr.y - 1.0, 24.0, 24.0);
    p.svg(st.svgs.g(if muted { "speakerMute" } else { "speaker" }), mr.inset(4.0), if muted { C::hex("#ff453a") } else { th.text2() });
    hits.add(mr, H::Act(Act::Mute(!muted)));
    let mut ry = y + 64.0;
    for d in outs.iter().take(4) {
        let rr = R::new(x + 6.0, ry, w - 12.0, 24.0);
        if hover.map(|(hx, hy)| rr.has(hx, hy)).unwrap_or(false) {
            p.rrect(rr, 6.0, if dark { C::white(0.08) } else { C::black(0.05) });
        }
        if d.is_default {
            p.circle(rr.x + 13.0, rr.cy(), 4.0, crate::gfx::ACCENT);
        }
        p.text_in(&crate::sys::audio::short_name(&d.name), R::new(rr.x + 26.0, rr.y, rr.w - 32.0, rr.h), 12.5, if d.is_default { 600 } else { 400 }, th.text(), Align::Left);
        hits.add(rr, H::Act(Act::AudioDevice(d.id.clone())));
        ry += 26.0;
    }
    y += r.h + 10.0;
    // microphone
    let r = R::new(x, y, w, 64.0);
    module(p, r, dark);
    title(p, "Microphone", x + 12.0, y + 10.0, dark);
    let mic = st.info.mic.map(|l| if l.muted { 0.0 } else { l.level }).unwrap_or(0.0);
    let mmuted = st.info.mic.map(|l| l.muted).unwrap_or(false);
    let sr = R::new(x + 12.0, y + 34.0, w - 24.0 - 30.0, 22.0);
    slider(p, hits, 1, sr, mic, st.svgs.g("mic"), dark);
    let mr = R::new(sr.r() + 6.0, sr.y - 1.0, 24.0, 24.0);
    p.svg(st.svgs.g(if mmuted { "micOff" } else { "mic" }), mr.inset(4.0), if mmuted { C::hex("#ff453a") } else { th.text2() });
    hits.add(mr, H::Act(Act::MicMute(!mmuted)));
    y += 64.0 + 10.0;
    // the equalizer for YouTube in Chrome (the Mac Desktop Equalizer extension)
    let eq = &s["eq"];
    let on = eq["on"].as_bool().unwrap_or(true);
    let r = R::new(x, y, w, 128.0);
    module(p, r, dark);
    title(p, "Equalizer", x + 12.0, y + 10.0, dark);
    if st.info.eq_linked {
        p.text("YouTube in Chrome", x + 92.0, y + 11.5, 11.0, 400, th.text2(), 0.0);
    } else {
        // not connected: Chrome has no extension yet (or Chrome is closed)
        let lr = R::new(x + 90.0, y + 7.0, 132.0, 22.0);
        let hot = hover.map(|(hx, hy)| lr.has(hx, hy)).unwrap_or(false);
        p.rrect(lr, 11.0, crate::gfx::ACCENT.alpha(if hot { 0.34 } else { 0.2 }));
        p.text_in("Set Up in Chrome…", lr, 11.0, 600, if dark { C::hex("#64b5ff") } else { crate::gfx::ACCENT }, Align::Center);
        hits.add(lr, H::Act(Act::Open("eqsetup".into())));
    }
    let tr = R::new(x + w - 12.0 - 38.0, y + 8.0, 38.0, 22.0);
    toggle(p, tr, on, dark);
    hits.add(tr, H::Act(Act::Set("eq.on".into(), json!(!on))));
    let presets = [("Flat", "flat"), ("Bass", "bass"), ("Bass+", "bassplus"), ("Vocal", "vocal"), ("Treble", "treble")];
    let cur = eq["preset"].as_str().unwrap_or("flat");
    let sel = presets.iter().position(|q| q.1 == cur).unwrap_or(presets.len());
    let acts: Vec<(&str, Act)> = presets.iter().map(|(l, v)| (*l, Act::Set("eq.preset".into(), json!(v)))).collect();
    seg(p, hits, R::new(x + 12.0, y + 38.0, w - 24.0, 24.0), &acts, sel, dark);
    let bass = (eq["bass"].as_f64().unwrap_or(0.0) as f32 / 15.0).clamp(0.0, 1.0);
    let boost = (eq["boost"].as_f64().unwrap_or(1.0) as f32 - 1.0).clamp(0.0, 1.0);
    for (i, (label, id, v, val)) in [("Bass", 4u32, bass, format!("+{:.0} dB", bass * 15.0)), ("Volume", 5, boost, format!("{:.0}%", (1.0 + boost) * 100.0))].iter().enumerate() {
        let ry = y + 70.0 + i as f32 * 28.0;
        p.text_in(label, R::new(x + 12.0, ry, 56.0, 22.0), 12.0, 500, th.text(), Align::Left);
        p.text_in(val, R::new(x + w - 12.0 - 52.0, ry, 52.0, 22.0), 11.5, 500, th.text2(), Align::Right);
        slider(p, hits, *id, R::new(x + 68.0, ry, w - 68.0 - 12.0 - 58.0, 22.0), *v, st.svgs.g("speaker"), dark);
    }
    y += r.h + 10.0;
    // batteries of the devices that report one
    if !st.info.batteries.is_empty() {
        let n = st.info.batteries.len().min(5);
        let r = R::new(x, y, w, 34.0 + n as f32 * 24.0 + 6.0);
        module(p, r, dark);
        title(p, "Batteries", x + 12.0, y + 10.0, dark);
        for (i, (name, pct)) in st.info.batteries.iter().take(5).enumerate() {
            let ry = y + 34.0 + i as f32 * 24.0;
            p.text(name, x + 12.0, ry + 2.0, 12.5, 500, th.text(), w - 24.0 - 80.0);
            let low = *pct <= 20;
            p.text_al(&format!("{pct}%"), x + 12.0, ry + 2.0, 12.0, 600, if low { C::hex("#ff453a") } else { th.text2() }, w - 24.0 - 34.0, Align::Right);
            crate::ui::menubar::battery(p, x + w - 12.0 - 25.0, ry + 4.0, *pct as f32, false, if low { C::hex("#ff453a") } else { th.text() });
        }
        y += r.h + 10.0;
    }
    // now playing
    if let Some(m) = st.info.media.as_ref().filter(|m| !m.title.is_empty()) {
        let r = R::new(x, y, w, 70.0);
        module(p, r, dark);
        p.rrect(R::new(x + 12.0, y + 13.0, 44.0, 44.0), 9.0, if dark { C::white(0.12) } else { C::black(0.07) });
        p.svg(st.svgs.g("music"), R::new(x + 24.0, y + 25.0, 20.0, 20.0), th.text2());
        p.text(&m.title, x + 66.0, y + 16.0, 13.0, 600, th.text(), w - 66.0 - 110.0);
        p.text(&m.artist, x + 66.0, y + 35.0, 12.0, 400, th.text2(), w - 66.0 - 110.0);
        let bx = x + w - 104.0;
        for (i, (g, cmd)) in [("prev", "prev"), (if m.playing { "pause" } else { "play" }, "playpause"), ("next", "next")].iter().enumerate() {
            let br = R::new(bx + i as f32 * 32.0, y + 21.0, 28.0, 28.0);
            if hover.map(|(hx, hy)| br.has(hx, hy)).unwrap_or(false) {
                p.circle(br.cx(), br.cy(), 14.0, if dark { C::white(0.12) } else { C::black(0.06) });
            }
            p.svg(st.svgs.g(g), br.inset(6.0), th.text());
            hits.add(br, H::Act(Act::Media(cmd.to_string())));
        }
        y += 70.0 + 10.0;
    }
    // tiles
    let tiles = [
        ("Hide Dock", "dock", s["dock"]["autohide"].as_bool().unwrap_or(true), "dock.autohide"),
        ("Hide Taskbar", "taskbar", s["hideTaskbar"].as_bool().unwrap_or(true), "hideTaskbar"),
        ("Widgets", "gear", ["clock", "weather", "calendar", "system", "notes"].iter().any(|n| s["widgets"][n]["on"].as_bool().unwrap_or(false)), "widgets"),
        ("Live Wall", "play", s["wallpaper"]["on"].as_bool().unwrap_or(true), "wallpaper.on"),
    ];
    let tw = (w - 3.0 * 8.0) / 4.0;
    for (i, (name, g, on, path)) in tiles.iter().enumerate() {
        let r = R::new(x + i as f32 * (tw + 8.0), y, tw, 84.0);
        module(p, r, dark);
        if *on {
            p.rrect(r, 14.0, crate::gfx::ACCENT.alpha(if dark { 0.35 } else { 0.22 }));
        }
        round_btn(p, r.cx(), r.y + 30.0, 16.0, *on, st.svgs.g(g), dark);
        p.text_in(name, R::new(r.x + 1.0, r.y + 54.0, r.w - 2.0, 20.0), 10.5, 600, th.text(), Align::Center);
        let a = if *path == "widgets" {
            let all_off = !*on;
            // switch every widget on or off together
            Act::Set("widgets".into(), {
                let mut wv = s["widgets"].clone();
                for n in ["clock", "weather", "calendar", "system", "notes"] {
                    wv[n]["on"] = json!(all_off);
                }
                wv
            })
        } else {
            Act::Set(path.to_string(), json!(!*on))
        };
        hits.add(r, H::Act(a));
    }
    y += 84.0 + 10.0;
    link_row(p, hits, R::new(x, y, w, 26.0), "Wallpaper…", Act::Open("wallpaper".into()), hover, dark);
    link_row(p, hits, R::new(x, y + 28.0, w, 26.0), "Desktop Settings…", Act::Open("settings".into()), hover, dark);
}

// ------------------------------------------------------------------ calendar
fn days_in(y: i32, m: i32) -> i32 {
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
/// 0 = Sunday
pub fn weekday(y: i32, m: i32, d: i32) -> i32 {
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    (y + y / 4 - y / 100 + y / 400 + t[(m - 1) as usize] + d).rem_euclid(7)
}

fn paint_clock(p: &mut Paint, hits: &mut Hits<H>, st: &State, panel: R, month: i32) {
    let dark = st.dark;
    let th = Theme { dark };
    let t = local_time();
    let x = panel.x + 16.0;
    let w = panel.w - 32.0;
    let mut y = panel.y + 14.0;
    // the time, big
    let (h12, suffix) = if st.clock24 { (t.wHour as u32, String::new()) } else { (((t.wHour as u32 + 11) % 12) + 1, if t.wHour < 12 { " AM".into() } else { " PM".into() }) };
    let time = if st.clock24 { format!("{:02}:{:02}:{:02}", h12, t.wMinute, t.wSecond) } else { format!("{}:{:02}:{:02}{}", h12, t.wMinute, t.wSecond, suffix) };
    p.text(&time, x, y, 26.0, 300, th.text(), 0.0);
    y += 36.0;
    p.text(&format!("{}, {} {}, {}", ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][t.wDayOfWeek as usize % 7], MONTHS_LONG[(t.wMonth as usize + 11) % 12], t.wDay, t.wYear), x, y, 12.5, 500, th.text2(), 0.0);
    y += 28.0;
    p.fill(R::new(x, y, w, 1.0), th.sep());
    y += 10.0;
    let total = t.wYear as i32 * 12 + (t.wMonth as i32 - 1) + month;
    let (yy, mm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
    p.text(&format!("{} {}", MONTHS_LONG[(mm - 1) as usize], yy), x, y + 2.0, 14.0, 700, th.text(), 0.0);
    let lr = R::new(x + w - 52.0, y, 24.0, 22.0);
    let rr = R::new(x + w - 24.0, y, 24.0, 22.0);
    p.svg(st.svgs.g("chevL"), lr.inset(5.0), th.text2());
    p.svg(st.svgs.g("chevR"), rr.inset(5.0), th.text2());
    hits.add(lr, H::Month(-1));
    hits.add(rr, H::Month(1));
    y += 30.0;
    let cw = w / 7.0;
    for (i, d) in ["S", "M", "T", "W", "T", "F", "S"].iter().enumerate() {
        p.text_in(d, R::new(x + cw * i as f32, y, cw, 16.0), 11.0, 600, th.text3(), Align::Center);
    }
    y += 20.0;
    let first = weekday(yy, mm, 1);
    let n = days_in(yy, mm);
    for d in 1..=n {
        let k = first + d - 1;
        let (col, row) = (k % 7, k / 7);
        let cr = R::new(x + cw * col as f32, y + row as f32 * 26.0, cw, 24.0);
        let today = month == 0 && d == t.wDay as i32;
        if today {
            p.circle(cr.cx(), cr.cy(), 11.0, C::hex("#ff3b30"));
        }
        let c = if today { C::white(1.0) } else if col == 0 || col == 6 { th.text2() } else { th.text() };
        p.text_in(&d.to_string(), cr, 12.5, if today { 700 } else { 500 }, c, Align::Center);
    }
    let _ = hits;
}

// ------------------------------------------------------------------ Wi-Fi + battery
fn paint_wifi(p: &mut Paint, hits: &mut Hits<H>, st: &State, panel: R) {
    let dark = st.dark;
    let th = Theme { dark };
    let x = panel.x + 14.0;
    let w = panel.w - 28.0;
    let mut y = panel.y + 14.0;
    let w8 = &st.wifi;
    title(p, if w8.has_wifi { "Wi-Fi" } else { "Network" }, x, y, dark);
    y += 28.0;
    let (glyph, line1, line2) = if w8.has_wifi && w8.connected {
        ("wifi", w8.ssid.clone().unwrap_or("Connected".into()), w8.signal.map(|s| format!("Signal {s}%")).unwrap_or_default())
    } else if w8.has_wifi {
        ("wifiOff", "Not connected".to_string(), "Choose a network in Settings".to_string())
    } else if st.online {
        ("ethernet", "Ethernet".to_string(), "Connected".to_string())
    } else {
        ("wifiOff", "Offline".to_string(), "No network connection".to_string())
    };
    round_btn(p, x + 16.0, y + 16.0, 16.0, w8.connected || (!w8.has_wifi && st.online), st.svgs.g(glyph), dark);
    p.text(&line1, x + 42.0, y + 1.0, 13.0, 600, th.text(), w - 42.0);
    p.text(&line2, x + 42.0, y + 18.0, 12.0, 400, th.text2(), w - 42.0);
    y += 46.0;
    p.fill(R::new(x, y, w, 1.0), th.sep());
    y += 8.0;
    link_row(p, hits, R::new(x - 6.0, y, w + 12.0, 26.0), "Network & Internet Settings…", Act::Uri(if w8.has_wifi { "ms-settings:network-wifi" } else { "ms-settings:network" }.into()), None, dark);
}

fn paint_battery(p: &mut Paint, hits: &mut Hits<H>, st: &State, panel: R) {
    let dark = st.dark;
    let th = Theme { dark };
    let x = panel.x + 14.0;
    let w = panel.w - 28.0;
    let mut y = panel.y + 14.0;
    let pw = &st.power;
    title(p, "Battery", x, y, dark);
    let pct = pw.percent.unwrap_or(0);
    p.text_al(&format!("{pct}%"), x, y, 13.0, 600, th.text2(), w, Align::Right);
    y += 28.0;
    crate::ui::menubar::battery(p, x, y + 2.0, pct as f32, pw.charging || pw.plugged, th.text());
    p.text(if pw.plugged { "Power Source: Power Adapter" } else { "Power Source: Battery" }, x + 36.0, y, 12.5, 500, th.text(), 0.0);
    y += 22.0;
    p.text(if pw.charging { "Charging" } else if pw.saver { "Energy Saver is on" } else if pw.plugged { "Not charging" } else { "On battery" }, x + 36.0, y, 12.0, 400, th.text2(), 0.0);
    y += 28.0;
    p.fill(R::new(x, y, w, 1.0), th.sep());
    y += 8.0;
    link_row(p, hits, R::new(x - 6.0, y, w + 12.0, 26.0), "Battery Settings…", Act::Uri("ms-settings:batterysaver".into()), None, dark);
}

// ------------------------------------------------------------------ About
fn paint_about(p: &mut Paint, hits: &mut Hits<H>, st: &State, panel: R) {
    let dark = st.dark;
    let th = Theme { dark };
    let cx = panel.cx();
    let mut y = panel.y + 26.0;
    let lr = R::new(cx - 44.0, y, 88.0, 88.0);
    p.squircle_gradient(lr, C::hex("#5ac8fa"), C::hex("#0a5cff"));
    p.svg(st.svgs.g("logo"), lr.inset(22.0), C::white(1.0));
    y += 104.0;
    let a = st.info.about.clone().unwrap_or_default();
    p.text_in(if a.os.is_empty() { "Windows" } else { &a.os }, R::new(panel.x, y, panel.w, 26.0), 20.0, 700, th.text(), Align::Center);
    y += 26.0;
    p.text_in(&a.version, R::new(panel.x, y, panel.w, 18.0), 12.0, 400, th.text2(), Align::Center);
    y += 32.0;
    let rows = [("Name", a.host.clone()), ("Chip", a.cpu.clone()), ("Memory", a.memory.clone()), ("Graphics", a.gpu.clone()), ("Display", a.display.clone())];
    for (k, v) in rows {
        p.text_al(k, panel.x + 20.0, y, 12.0, 600, th.text(), 92.0, Align::Right);
        p.text(&v, panel.x + 122.0, y, 12.0, 400, th.text2(), panel.w - 140.0);
        y += 20.0;
    }
    y += 14.0;
    let br = R::new(cx - 60.0, y, 120.0, 26.0);
    p.rrect(br, 7.0, if dark { C::white(0.16) } else { C::white(0.9) });
    p.rrect_stroke(br.inset(0.25), 7.0, 0.5, th.border());
    p.text_in("More Info…", br, 12.5, 500, th.text(), Align::Center);
    hits.add(br, H::Act(Act::Uri("ms-settings:about".into())));
}

// ------------------------------------------------------------------ equalizer set-up
fn button(p: &mut Paint, hits: &mut Hits<H>, r: R, label: &str, a: Act, primary: bool, hover: Option<(f32, f32)>, dark: bool) {
    let th = Theme { dark };
    let hot = hover.map(|(hx, hy)| r.has(hx, hy)).unwrap_or(false);
    if primary {
        p.rrect(r, 7.0, crate::gfx::ACCENT.alpha(if hot { 0.85 } else { 1.0 }));
        p.text_in(label, r, 12.5, 600, C::white(1.0), Align::Center);
    } else {
        p.rrect(r, 7.0, if dark { C::white(if hot { 0.22 } else { 0.16 }) } else { C::white(if hot { 1.0 } else { 0.9 }) });
        p.rrect_stroke(r.inset(0.25), 7.0, 0.5, th.border());
        p.text_in(label, r, 12.5, 500, th.text(), Align::Center);
    }
    hits.add(r, H::Act(a));
}

/// Chrome lets nobody but you add an extension that is not from its store, so this walks
/// through the three clicks and turns green once Chrome has connected.
fn paint_eqsetup(p: &mut Paint, hits: &mut Hits<H>, st: &State, panel: R, hover: Option<(f32, f32)>, copied: u8) {
    let dark = st.dark;
    let th = Theme { dark };
    let x = panel.x + 22.0;
    let w = panel.w - 44.0;
    let mut y = panel.y + 20.0;
    p.text("Set Up the Equalizer", x, y, 17.0, 700, th.text(), 0.0);
    y += 30.0;
    p.text_box("Chrome only runs extensions that you add yourself. It takes a minute, once.", R::new(x, y, w, 36.0), 12.5, 400, th.text2(), Align::Left);
    y += 46.0;
    let num = |p: &mut Paint, y: f32, n: &str| {
        p.circle(x + 11.0, y + 11.0, 11.0, crate::gfx::ACCENT);
        p.text_in(n, R::new(x, y, 22.0, 22.0), 12.0, 700, C::white(1.0), Align::Center);
    };
    let tw = w - 32.0 - 132.0;
    num(p, y, "1");
    p.text("Open chrome://extensions", x + 32.0, y + 1.0, 13.5, 600, th.text(), tw);
    p.text("Paste it into Chrome's address bar.", x + 32.0, y + 21.0, 12.0, 400, th.text2(), tw);
    button(p, hits, R::new(x + w - 124.0, y + 3.0, 124.0, 28.0), if copied == 1 { "Copied ✓" } else { "Copy & Open" }, Act::EqSetup(1), true, hover, dark);
    y += 58.0;
    num(p, y, "2");
    p.text("Turn on Developer mode", x + 32.0, y + 1.0, 13.5, 600, th.text(), w - 32.0);
    p.text("The switch at the top right of that page.", x + 32.0, y + 21.0, 12.0, 400, th.text2(), w - 32.0);
    y += 52.0;
    num(p, y, "3");
    p.text("Click Load unpacked and pick this folder", x + 32.0, y + 1.0, 13.5, 600, th.text(), w - 32.0);
    y += 26.0;
    let dir = crate::gfx::asset("chrome-eq").to_string_lossy().into_owned();
    let pr = R::new(x + 32.0, y, w - 32.0, 38.0);
    p.rrect(pr, 6.0, if dark { C::black(0.25) } else { C::black(0.05) });
    p.text_box(&dir, R::new(pr.x + 8.0, pr.y + 3.0, pr.w - 16.0, pr.h - 6.0), 11.0, 400, th.text(), Align::Left);
    y += 46.0;
    button(p, hits, R::new(x + 32.0, y, 116.0, 26.0), if copied == 2 { "Copied ✓" } else { "Copy Path" }, Act::EqSetup(2), false, hover, dark);
    button(p, hits, R::new(x + 156.0, y, 116.0, 26.0), "Show Folder", Act::EqSetup(3), false, hover, dark);
    y += 44.0;
    p.fill(R::new(panel.x, y, panel.w, 1.0), th.sep());
    y += 16.0;
    let linked = st.info.eq_linked;
    p.circle(x + 5.0, y + 13.0, 5.0, if linked { C::hex("#30d158") } else { C::hex("#ff9f0a") });
    let msg = if linked { "Connected. The equalizer now works on YouTube." } else { "Waiting for Chrome…" };
    p.text_in(msg, R::new(x + 18.0, y, w - 18.0 - 96.0, 26.0), 12.5, 500, th.text(), Align::Left);
    button(p, hits, R::new(x + w - 84.0, y, 84.0, 26.0), "Done", Act::ClosePopup, linked, hover, dark);
}

// ------------------------------------------------------------------ Desktop Settings
enum Row {
    Head(&'static str),
    Toggle(&'static str, &'static str, bool),
    Seg(&'static str, &'static str, &'static [(&'static str, &'static str)]),
    Slider(&'static str, u32),
}

fn settings_rows() -> Vec<Row> {
    use Row::*;
    vec![
        Head("Dock"),
        Toggle("Automatically hide the Dock", "dock.autohide", true),
        Toggle("Magnification", "dock.magnify", true),
        Slider("Size", 2),
        Slider("Magnification size", 3),
        Toggle("Recent items in the icons' menus", "dock.recent", true),
        Toggle("Windows key + number opens its icons", "dock.numbers", true),
        Head("Menu Bar"),
        Toggle("Reserve space for the menu bar", "menubar.reserve", true),
        Toggle("Show on all displays", "menubar.allDisplays", false),
        Toggle("24-hour clock", "menubar.clock24", false),
        Toggle("Show seconds", "menubar.seconds", false),
        Toggle("Show the date", "menubar.showDate", true),
        Toggle("Show battery", "menubar.showBattery", true),
        Toggle("Show icons of other programs", "menubar.extras", true),
        Toggle("Show the keyboard language", "menubar.input", true),
        Head("Appearance"),
        Toggle("Liquid Glass", "appearance.liquidGlass", true),
        Seg("Widgets", "appearance.widgetStyle", &[("Glass", "glass"), ("Classic", "classic")]),
        Head("Wallpaper"),
        Toggle("Live wallpaper", "wallpaper.on", true),
        Seg("Quality", "wallpaper.quality", &[("Low", "low"), ("Balanced", "balanced"), ("High", "high")]),
        Seg("Frame rate", "wallpaper.fps", &[("30", "30"), ("60", "60"), ("Max", "max")]),
        Toggle("React to music", "wallpaper.audio", true),
        Toggle("React to the pointer", "wallpaper.mouse", true),
        Toggle("Show over everything when idle", "screensaver.on", true),
        Seg("Idle after", "screensaver.minutes", &[("2 min", "2"), ("5 min", "5"), ("10 min", "10")]),
        Head("Desktop"),
        Toggle("Hide the Windows taskbar", "hideTaskbar", true),
        Toggle("Hide desktop icons", "desktop.hideIcons", false),
        Toggle("Windows key opens Launchpad", "startMenu.winKey", true),
        Toggle("Open at login", "openAtLogin", false),
        Head("Games"),
        Toggle("Keep borderless games up with Dock", "games.keep", true),
        Head("Notifications"),
        Toggle("Mac-style notifications", "notifications.mac", true),
        Head("Widgets"),
        Toggle("Clock", "widgets.clock.on", true),
        Toggle("Weather", "widgets.weather.on", true),
        Toggle("Calendar", "widgets.calendar.on", true),
        Toggle("System", "widgets.system.on", true),
        Toggle("Notes", "widgets.notes.on", true),
    ]
}

fn settings_height() -> f32 {
    let mut h = 50.0;
    for r in settings_rows() {
        h += match r {
            Row::Head(_) => 34.0,
            _ => 32.0,
        };
    }
    h + 12.0
}

fn get_path<'a>(v: &'a serde_json::Value, path: &str) -> &'a serde_json::Value {
    let mut o = v;
    for k in path.split('.') {
        o = &o[k];
    }
    o
}

fn paint_settings(p: &mut Paint, hits: &mut Hits<H>, st: &State, panel: R, scroll: f32) -> f32 {
    let dark = st.dark;
    let th = Theme { dark };
    let x = panel.x + 18.0;
    let w = panel.w - 36.0;
    p.text("Desktop Settings", x, panel.y + 16.0, 16.0, 700, th.text(), 0.0);
    let top = panel.y + 50.0;
    p.fill(R::new(panel.x, top - 1.0, panel.w, 1.0), th.sep());
    p.push_clip(R::new(panel.x, top, panel.w, panel.h - (top - panel.y) - 6.0));
    let mut y = top + 4.0 - scroll;
    let s = &st.settings;
    let clip_b = panel.b() - 6.0;
    for row in settings_rows() {
        match row {
            Row::Head(t) => {
                y += 8.0;
                p.text(t, x, y + 6.0, 11.5, 700, th.text2(), 0.0);
                y += 26.0;
            }
            Row::Toggle(label, path, def) => {
                let on = get_path(s, path).as_bool().unwrap_or(def);
                p.text_in(label, R::new(x, y, w - 50.0, 30.0), 13.0, 400, th.text(), Align::Left);
                let tr = R::new(x + w - 38.0, y + 4.0, 38.0, 22.0);
                toggle(p, tr, on, dark);
                if y + 30.0 > top && y < clip_b {
                    hits.add(R::new(x, y, w, 30.0), H::Act(Act::Set(path.into(), json!(!on))));
                }
                y += 32.0;
            }
            Row::Seg(label, path, opts) => {
                let cur = get_path(s, path);
                let cur = match cur {
                    serde_json::Value::Number(n) => n.to_string(),
                    serde_json::Value::String(s) => s.clone(),
                    _ => String::new(),
                };
                let sel = opts.iter().position(|o| o.1 == cur).unwrap_or(if path == "wallpaper.quality" || path == "screensaver.minutes" { 1 } else { 0 });
                p.text_in(label, R::new(x, y, 120.0, 30.0), 13.0, 400, th.text(), Align::Left);
                let acts: Vec<(&str, Act)> = opts
                    .iter()
                    .map(|(l, v)| {
                        let val = match v.parse::<u32>() {
                            Ok(n) => json!(n),
                            Err(_) => json!(v),
                        };
                        (*l, Act::Set(path.into(), val))
                    })
                    .collect();
                let sw = 66.0 * opts.len() as f32;
                let mut tmp = Hits::default();
                seg(p, &mut tmp, R::new(x + w - sw, y + 3.0, sw, 24.0), &acts, sel, dark);
                if y + 30.0 > top && y < clip_b {
                    hits.list.extend(tmp.list);
                }
                y += 32.0;
            }
            Row::Slider(label, id) => {
                let v = match id {
                    2 => ((s["dock"]["size"].as_f64().unwrap_or(52.0) as f32 - 24.0) / 72.0).clamp(0.0, 1.0),
                    _ => ((s["dock"]["magnifyScale"].as_f64().unwrap_or(1.75) as f32 - 1.0) / 1.5).clamp(0.0, 1.0),
                };
                p.text_in(label, R::new(x, y, 140.0, 30.0), 13.0, 400, th.text(), Align::Left);
                let sr = R::new(x + w - 200.0, y + 9.0, 200.0, 12.0);
                p.rrect(sr, 6.0, if dark { C::white(0.14) } else { C::black(0.08) });
                p.rrect(R::new(sr.x, sr.y, (sr.w * v).max(sr.h), sr.h), 6.0, crate::gfx::ACCENT);
                p.circle(sr.x + 6.0 + (sr.w - 12.0) * v, sr.cy(), 9.0, C::black(0.15));
                p.circle(sr.x + 6.0 + (sr.w - 12.0) * v, sr.cy() - 0.5, 8.5, C::white(1.0));
                if y + 30.0 > top && y < clip_b {
                    hits.add(R::new(sr.x - 8.0, y, sr.w + 16.0, 30.0), H::Slider(id, sr));
                }
                y += 32.0;
            }
        }
    }
    p.pop_clip();
    y + scroll - top + 12.0 + 50.0
}

// ------------------------------------------------------------------ wallpaper picker
const SWATCH: [(&str, &str); 16] = [
    ("#7b5cff", "#ff5ca8"),
    ("#2d9cff", "#7b5cff"),
    ("#ff9f43", "#ff3d71"),
    ("#ff6fb5", "#ffd36f"),
    ("#00d2ff", "#3a47d5"),
    ("#00f5a0", "#00d9f5"),
    ("#f9d423", "#ff4e50"),
    ("#43e97b", "#38f9d7"),
    ("#fa709a", "#fee140"),
    ("#30cfd0", "#330867"),
    ("#a18cd1", "#fbc2eb"),
    ("#f093fb", "#f5576c"),
    ("#4facfe", "#00f2fe"),
    ("#c471f5", "#fa71cd"),
    ("#5ee7df", "#b490ca"),
    ("#ff9a9e", "#fad0c4"),
];

fn paint_wallpaper(p: &mut Paint, hits: &mut Hits<H>, st: &State, panel: R, hover: Option<(f32, f32)>) {
    let dark = st.dark;
    let th = Theme { dark };
    let x = panel.x + 18.0;
    let w = panel.w - 36.0;
    let mut y = panel.y + 16.0;
    p.text("Wallpaper", x, y, 16.0, 700, th.text(), 0.0);
    let on = st.settings["wallpaper"]["on"].as_bool().unwrap_or(true);
    p.text_in("Live", R::new(x + w - 90.0, y - 2.0, 44.0, 24.0), 12.5, 500, th.text2(), Align::Right);
    let tr = R::new(x + w - 38.0, y, 38.0, 22.0);
    toggle(p, tr, on, dark);
    hits.add(tr, H::Act(Act::Set("wallpaper.on".into(), json!(!on))));
    y += 34.0;
    // the scene: Flux, or one of the 3D worlds
    let scene = st.settings["wallpaper"]["scene"].as_str().unwrap_or("flux");
    let scenes: [(&str, &str, &str, &str); 7] = [
        ("flux", "Flux", "#7b5cff", "#ff5ca8"),
        ("dancers", "Dancers", "#3a0a52", "#0f6e62"),
        ("space", "Space", "#0b1026", "#5b2a86"),
        ("islands", "Islands", "#62b6f0", "#3f9b4b"),
        ("city", "Neon City", "#2a0845", "#ff2e88"),
        ("cave", "Crystal Cave", "#0f2f3a", "#7a3cff"),
        ("ocean", "Ocean", "#0a4d8c", "#5fd0e6"),
    ];
    let (sc_cols, sgap, sh) = (4, 8.0, 44.0);
    let scw = (w - sgap * (sc_cols - 1) as f32) / sc_cols as f32;
    for (i, (id, name, a, b)) in scenes.iter().enumerate() {
        let r = R::new(x + (i % sc_cols) as f32 * (scw + sgap), y + (i / sc_cols) as f32 * (sh + sgap), scw, sh);
        p.gradient_rrect(r, 10.0, C::hex(a), C::hex(b));
        p.rrect(r, 10.0, C::black(0.15));
        if *id == scene && on {
            p.rrect_stroke(r.inset(-2.0), 12.0, 2.5, crate::gfx::ACCENT);
        } else if hover.map(|(hx, hy)| r.has(hx, hy)).unwrap_or(false) {
            p.rrect_stroke(r.inset(-1.5), 11.5, 1.5, if dark { C::white(0.5) } else { C::black(0.3) });
        }
        p.text_in(name, r.inset2(6.0, 0.0), 12.5, 650, C::white(1.0), Align::Center);
        hits.add(r, H::Act(Act::WallScene(id.to_string())));
    }
    // the eighth tile: the music controls
    {
        let i = scenes.len();
        let r = R::new(x + (i % sc_cols) as f32 * (scw + sgap), y + (i / sc_cols) as f32 * (sh + sgap), scw, sh);
        let hov = hover.map(|(hx, hy)| r.has(hx, hy)).unwrap_or(false);
        p.rrect(r, 10.0, if dark { C::white(if hov { 0.16 } else { 0.1 }) } else { C::black(if hov { 0.1 } else { 0.06 }) });
        p.rrect_stroke(r.inset(0.5), 10.0, 1.0, if dark { C::white(0.2) } else { C::black(0.12) });
        // three little EQ bars
        let bx = r.x + 10.0;
        for (k, h) in [10.0f32, 18.0, 13.0].iter().enumerate() {
            p.rrect(R::new(bx + k as f32 * 5.0, r.cy() + 9.0 - h, 3.0, *h), 1.5, crate::gfx::ACCENT);
        }
        p.text_in("Music & EQ", R::new(r.x + 22.0, r.y, r.w - 26.0, r.h), 12.0, 650, th.text(), Align::Center);
        hits.add(r, H::Act(Act::Open("music".into())));
    }
    y += 2.0 * (sh + sgap) + 8.0;
    let about = match scene {
        "space" => "Space — flying between stars, nebulae and planets. A new sky every time, it never repeats.",
        "islands" => "Islands — floating islands over a sea of clouds, waterfalls, the sky of the time of day.",
        "city" => "Neon City — a rainy night up an avenue of towers, neon signs, light trails of cars.",
        "cave" => "Crystal Cave — an endless winding cave, glowing crystals mirrored in a still stream.",
        "ocean" => "Ocean — drifting over the open sea; the sun or the moon follow the time of day.",
        "dancers" => "Neon Dancers — wireframe dancers in worlds of glowing boxes, dancing to your music. Every scene is new.",
        _ => "Flux — flowing light that follows music. Pick a pattern, or Shuffle to let it change by itself.",
    };
    p.text_box(about, R::new(x, y, w, 34.0), 12.0, 400, th.text2(), Align::Left);
    y += 38.0;
    let cols = 4;
    let gap = 8.0;
    let cw = (w - gap * (cols - 1) as f32) / cols as f32;
    let ch = 50.0;
    for i in 0..16 {
        let (col, row) = (i % cols, i / cols);
        let r = R::new(x + col as f32 * (cw + gap), y + row as f32 * (ch + gap), cw, ch);
        let (a, b) = SWATCH[i];
        p.gradient_rrect(r, 10.0, C::hex(a), C::hex(b));
        p.rrect(r, 10.0, C::black(0.18));
        let kind = if i == 0 { None } else { Some(i as u32 - 1) };
        let sel = st.wall_kind == kind && on && scene == "flux";
        if sel {
            p.rrect_stroke(r.inset(-2.0), 12.0, 2.5, crate::gfx::ACCENT);
        } else if hover.map(|(hx, hy)| r.has(hx, hy)).unwrap_or(false) {
            p.rrect_stroke(r.inset(-1.5), 11.5, 1.5, if dark { C::white(0.5) } else { C::black(0.3) });
        }
        let label = if i == 0 { "Shuffle" } else { KINDS[i - 1] };
        p.text_in(label, r.inset2(6.0, 0.0), 12.0, 650, C::white(1.0), Align::Center);
        hits.add(r, H::Act(Act::WallKind(kind)));
    }
    y += 4.0 * (ch + gap) + 8.0;
    let s = &st.settings;
    let q = s["wallpaper"]["quality"].as_str().unwrap_or("balanced");
    p.text_in("Quality", R::new(x, y, 100.0, 28.0), 13.0, 400, th.text(), Align::Left);
    let qsel = ["low", "balanced", "high"].iter().position(|v| *v == q).unwrap_or(1);
    seg(p, hits, R::new(x + w - 220.0, y + 2.0, 220.0, 24.0), &[("Low", Act::Set("wallpaper.quality".into(), json!("low"))), ("Balanced", Act::Set("wallpaper.quality".into(), json!("balanced"))), ("High", Act::Set("wallpaper.quality".into(), json!("high")))], qsel, dark);
    y += 34.0;
    let fps = match &s["wallpaper"]["fps"] {
        serde_json::Value::String(s) => s.clone(),
        v => v.to_string(),
    };
    let fsel = ["30", "60", "max"].iter().position(|v| *v == fps).unwrap_or(1);
    p.text_in("Frame rate", R::new(x, y, 100.0, 28.0), 13.0, 400, th.text(), Align::Left);
    seg(p, hits, R::new(x + w - 220.0, y + 2.0, 220.0, 24.0), &[("30", Act::Set("wallpaper.fps".into(), json!(30))), ("60", Act::Set("wallpaper.fps".into(), json!(60))), ("Max", Act::Set("wallpaper.fps".into(), json!("max")))], fsel, dark);
    y += 34.0;
    let audio = s["wallpaper"]["audio"].as_bool().unwrap_or(true);
    p.text_in("React to music", R::new(x, y, 200.0, 28.0), 13.0, 400, th.text(), Align::Left);
    let tr = R::new(x + w - 38.0, y + 3.0, 38.0, 22.0);
    toggle(p, tr, audio, dark);
    hits.add(R::new(x, y, w, 28.0), H::Act(Act::Set("wallpaper.audio".into(), json!(!audio))));
}

fn paint_confirm(p: &mut Paint, hits: &mut Hits<H>, st: &State, panel: R, op: &str) {
    let dark = st.dark;
    let th = Theme { dark };
    let (q, b) = match op {
        "restart" => ("Restart your computer now?", "Restart"),
        "shutdown" => ("Shut down your computer now?", "Shut Down"),
        "logout" => ("Log out now? Unsaved work may be lost.", "Log Out"),
        _ => ("Are you sure?", "OK"),
    };
    p.text_box(q, R::new(panel.x + 20.0, panel.y + 22.0, panel.w - 40.0, 44.0), 14.0, 600, th.text(), Align::Center);
    let bw = (panel.w - 52.0) / 2.0;
    let cr = R::new(panel.x + 20.0, panel.b() - 46.0, bw, 28.0);
    let or = R::new(cr.r() + 12.0, cr.y, bw, 28.0);
    p.rrect(cr, 7.0, if dark { C::white(0.16) } else { C::white(0.9) });
    p.rrect_stroke(cr.inset(0.25), 7.0, 0.5, th.border());
    p.text_in("Cancel", cr, 13.0, 500, th.text(), Align::Center);
    p.rrect(or, 7.0, crate::gfx::ACCENT);
    p.text_in(b, or, 13.0, 600, C::white(1.0), Align::Center);
    hits.add(cr, H::Act(Act::ClosePopup));
    hits.add(or, H::Act(Act::Power(op.to_string())));
}

// ------------------------------------------------------------------ Music (the wallpaper's equalizer)
/// The five bands as set (Wallpaper > Music), 1 = as designed.
fn music_gains(st: &State) -> [f32; 5] {
    let mut g = [1.0f32; 5];
    if let Some(a) = st.settings["wallpaper"]["music"]["gains"].as_array() {
        for (i, x) in a.iter().take(5).enumerate() {
            if let Some(x) = x.as_f64() {
                g[i] = (x as f32).clamp(0.0, 2.0);
            }
        }
    }
    g
}

const BANDS: [(&str, &str); 5] = [("Sub", "Pulse"), ("Bass", "Kick"), ("Mid", "Swirl"), ("High", "Snap"), ("Air", "Glitter")];
/// name, band gains, strength, punch
const PRESETS: [(&str, [f32; 5], f32, f32); 5] = [
    ("Flat", [1.0; 5], 1.0, 0.6),
    ("Bass", [1.6, 1.5, 0.9, 0.8, 0.7], 1.1, 0.75),
    ("Vocal", [0.6, 0.8, 1.6, 1.2, 0.9], 1.0, 0.45),
    ("Bright", [0.8, 0.9, 1.0, 1.5, 1.7], 1.0, 0.6),
    ("Party", [1.4, 1.6, 1.2, 1.4, 1.3], 1.5, 0.95),
];

fn paint_music(p: &mut Paint, hits: &mut Hits<H>, st: &State, panel: R, hover: Option<(f32, f32)>) {
    let dark = st.dark;
    let th = Theme { dark };
    let x = panel.x + 18.0;
    let w = panel.w - 36.0;
    let mut y = panel.y + 16.0;
    let m = &st.settings["wallpaper"]["music"];
    let gains = music_gains(st);
    let strength = m["strength"].as_f64().map(|v| v as f32).unwrap_or(1.0).clamp(0.0, 2.0);
    let punch = m["punch"].as_f64().map(|v| v as f32).unwrap_or(0.6).clamp(0.0, 1.0);
    let audio = st.settings["wallpaper"]["audio"].as_bool().unwrap_or(true);
    let snap = &st.music;
    let live = audio && snap.playing;

    p.text("Music", x, y, 16.0, 700, th.text(), 0.0);
    p.text_in("React to music", R::new(x + w - 160.0, y - 2.0, 114.0, 24.0), 12.5, 500, th.text2(), Align::Right);
    let tr = R::new(x + w - 38.0, y, 38.0, 22.0);
    toggle(p, tr, audio, dark);
    hits.add(tr, H::Act(Act::Set("wallpaper.audio".into(), json!(!audio))));
    y += 34.0;

    // the live spectrum, through the bands as set
    let sr = R::new(x, y, w, 92.0);
    p.rrect(sr, 12.0, if dark { C::black(0.35) } else { C::black(0.78) });
    let n = snap.bars.len();
    let gap = 3.0;
    let bw = (sr.w - 20.0 - gap * (n as f32 - 1.0)) / n as f32;
    for (i, &b) in snap.bars.iter().enumerate() {
        // which band this bar sits in (bars run low to high)
        let band = (i * 5 / n).min(4);
        let v = if live { (b * gains[band] * strength.max(0.15)).clamp(0.0, 1.0) } else { 0.0 };
        let h = 4.0 + (sr.h - 30.0) * v;
        let r = R::new(sr.x + 10.0 + i as f32 * (bw + gap), sr.b() - 10.0 - h, bw, h);
        let t = i as f32 / (n - 1) as f32;
        let top = C::hex("#ff4fd8").mix(C::hex("#4fe3ff"), t);
        p.gradient_rrect(r, bw.min(4.0) / 2.0, top, top.mix(C::hex("#7b5cff"), 0.6).alpha(0.75));
    }
    let tempo = if !audio {
        "Off".to_string()
    } else if !snap.playing {
        "Waiting for music…".to_string()
    } else if snap.conf > 0.12 {
        format!("{:.0} BPM", snap.bpm)
    } else {
        "Listening…".to_string()
    };
    p.text_in(&tempo, R::new(sr.x + 12.0, sr.y + 6.0, sr.w - 24.0, 18.0), 11.5, 600, C::white(0.8), Align::Right);
    if live && snap.conf > 0.12 {
        // the beat: a dot that lights on each one
        let k = (1.0 - snap.phase).powi(3);
        p.circle(sr.x + 16.0, sr.y + 15.0, 4.0, C::hex("#ff4fd8").alpha(0.25 + 0.75 * k));
    }
    y += sr.h + 14.0;

    // the five bands, standing sliders over each band's live level
    let col = w / 5.0;
    let th_h = 132.0;
    for (i, (name, role)) in BANDS.iter().enumerate() {
        let cx = x + col * (i as f32 + 0.5);
        let g = gains[i];
        p.text_in(&format!("{:.0}%", g * 100.0), R::new(cx - col / 2.0, y, col, 16.0), 11.0, 600, th.text2(), Align::Center);
        let tr = R::new(cx - 9.0, y + 20.0, 18.0, th_h);
        p.rrect(tr, 9.0, if dark { C::white(0.12) } else { C::black(0.08) });
        let lvl = if live { (snap.band[i] * g).clamp(0.0, 1.0) } else { 0.0 };
        if lvl > 0.01 {
            let lh = (tr.h * lvl).max(tr.w);
            let t = i as f32 / 4.0;
            let c = C::hex("#ff4fd8").mix(C::hex("#4fe3ff"), t);
            p.gradient_rrect(R::new(tr.x, tr.b() - lh, tr.w, lh), 9.0, c.alpha(0.9), c.alpha(0.35));
        }
        // "as designed" mark
        p.fill(R::new(tr.x - 5.0, tr.y + tr.h * 0.5 - 0.5, tr.w + 10.0, 1.0), if dark { C::white(0.25) } else { C::black(0.2) });
        let v = g / 2.0;
        let ky = tr.b() - tr.h * v;
        let kr = R::new(cx - 15.0, ky - 7.0, 30.0, 14.0);
        p.rrect(R::new(kr.x, kr.y + 1.0, kr.w, kr.h), 7.0, C::black(0.18));
        p.rrect(kr, 7.0, C::white(1.0));
        p.rrect_stroke(kr.inset(0.25), 7.0, 0.5, C::black(0.15));
        hits.add(R::new(cx - col / 2.0 + 4.0, tr.y - 8.0, col - 8.0, tr.h + 16.0), H::Slider(20 + i as u32, tr));
        p.text_in(name, R::new(cx - col / 2.0, tr.b() + 8.0, col, 16.0), 12.0, 650, th.text(), Align::Center);
        p.text_in(role, R::new(cx - col / 2.0, tr.b() + 24.0, col, 14.0), 10.5, 500, th.text2(), Align::Center);
    }
    y += 20.0 + th_h + 46.0;

    // strength and punch
    p.text_in("Strength", R::new(x, y, 90.0, 22.0), 13.0, 400, th.text(), Align::Left);
    slider(p, hits, 25, R::new(x + 96.0, y + 3.0, w - 96.0 - 46.0, 16.0), strength / 2.0, "", dark);
    p.text_in(&format!("{:.0}%", strength * 100.0), R::new(x + w - 42.0, y, 42.0, 22.0), 11.5, 600, th.text2(), Align::Right);
    y += 32.0;
    p.text_in("Punch", R::new(x, y, 90.0, 22.0), 13.0, 400, th.text(), Align::Left);
    slider(p, hits, 26, R::new(x + 96.0, y + 3.0, w - 96.0 - 46.0, 16.0), punch, "", dark);
    p.text_in(if punch < 0.34 { "Smooth" } else if punch < 0.67 { "Even" } else { "Punchy" }, R::new(x + w - 46.0, y, 46.0, 22.0), 11.5, 600, th.text2(), Align::Right);
    y += 34.0;

    // presets
    let sel = PRESETS
        .iter()
        .position(|(_, g, s, pu)| g.iter().zip(gains.iter()).all(|(a, b)| (a - b).abs() < 0.03) && (s - strength).abs() < 0.03 && (pu - punch).abs() < 0.03)
        .unwrap_or(usize::MAX);
    let opts: Vec<(&str, Act)> = PRESETS.iter().map(|(name, g, s, pu)| (*name, Act::Set("wallpaper.music".into(), json!({ "gains": g, "strength": s, "punch": pu })))).collect();
    seg(p, hits, R::new(x, y, w, 26.0), &opts, sel, dark);
    let _ = hover;
}
