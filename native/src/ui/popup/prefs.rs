// Desktop Settings: the sections on the left, like System Settings on a Mac, and the rows of
// the chosen one in cards on the right.
use super::*;

const SIDE: f32 = 196.0;
const LINE: f32 = 38.0; // a row
const TALL: f32 = 52.0; // a row with a second line
pub(super) const SIZE: (f32, f32) = (680.0, 560.0);

enum Row {
    /// a new card, with its heading ("" = none)
    Card(&'static str),
    /// the same for a real thing, by its name
    Named(String),
    /// label, and what it is right now
    Info(&'static str, String),
    /// a device: its picture, name, second line, and how full it is
    Device(&'static str, String, String, String),
    /// label, what it means ("" = clear enough), setting, its default
    Toggle(&'static str, &'static str, &'static str, bool),
    Seg(&'static str, &'static str, &'static [(&'static str, &'static str)]),
    Slider(String, u32, f32),
    /// label, button, what it does
    Button(&'static str, &'static str, Act),
    /// small print below the card
    Note(&'static str),
}

struct Page {
    name: &'static str,
    glyph: &'static str,
    tile: (&'static str, &'static str),
    rows: Vec<Row>,
}

/// The headphones with what they can do, then everything else that has a battery.
fn devices(st: &State) -> Vec<Row> {
    use crate::sys::{airpods, gear, info};
    use Row::*;
    let yes = |b: bool| if b { "Yes" } else { "No" }.to_string();
    let mut v = vec![];
    let mut pods: Vec<&airpods::Pods> = st.info.pods.iter().filter(|p| p.shape != airpods::Shape::Speaker).collect();
    pods.sort_by_key(|p| !p.connected);
    for p in pods.into_iter().take(3) {
        let (a, b) = (airpods::about(p), gear::parts(p));
        v.push(Named(info::clean_device_name(&p.name)));
        if !a.model.is_empty() {
            v.push(Info("Model", a.model.into()));
        }
        v.push(Info("Battery", if b.is_empty() { "Shows when they are on".into() } else { b }));
        if let (Some(c), Some(t)) = (a.cancels, a.voices) {
            v.push(Info("Noise cancellation", yes(c)));
            v.push(Info("Transparency (voices come through)", yes(t)));
        }
        if a.adapts {
            v.push(Info("Adaptive Audio", yes(true)));
        }
        if !a.switch.is_empty() {
            v.push(Info("To switch between them", a.switch.into()));
            if !a.model.is_empty() {
                v.push(Note("Switched on the headphones only: Apple keeps Windows out of it."));
            }
        }
    }
    if let Some(g) = st.info.gear.iter().find(|g| g.name == gear::PULSE_3D) {
        v.extend([Named(g.name.clone()), Info("Battery", g.more.clone()), Info("Noise cancellation", "Only in its microphones".into()), Info("To hear yourself", "Press MONITOR on it".into())]);
    }
    let rest: Vec<Row> = st.info.batteries.iter().filter(|g| g.kind != gear::Kind::Headphones).map(|g| Device(g.kind.glyph(), g.name.clone(), g.more.clone(), if g.charging { format!("{}, charging", g.level()) } else { g.level() })).collect();
    v.push(Card("Controllers, mouse and keyboard"));
    if rest.is_empty() {
        v.push(Info("None that says its battery is on", String::new()));
    }
    v.extend(rest);
    v.extend([
        Toggle("Tell when one of them is low", "", "batteries.low", true),
        Card("AirPods and Beats"),
        Toggle("Show them when the case is opened nearby", "", "airpods.card", true),
        Toggle("Pause when one leaves the ear", "And go on when it is back", "airpods.earPause", true),
        Toggle("Tell when the battery is low", "", "airpods.lowBattery", true),
        Note("They have to be paired with this PC, and Bluetooth has to be on."),
    ]);
    v
}

fn pages(st: &State) -> Vec<Page> {
    use Row::*;
    let page = |name, glyph, top, bottom, rows| Page { name, glyph, tile: (top, bottom), rows };
    let open = |s: &str| Act::Open(s.into());
    let mut displays: Vec<Row> = st
        .info
        .mons
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let v = if m.max > m.min { (m.value.max(m.min) - m.min) as f32 / (m.max - m.min) as f32 } else { 0.0 };
            Slider(if st.info.mons.len() > 1 { format!("Display {}", i + 1) } else { "Brightness".into() }, 10 + m.index as u32, v)
        })
        .collect();
    if displays.is_empty() {
        displays.push(Note("No display here can be dimmed from the PC. Monitors need DDC/CI switched on in their own menu."));
    } else {
        displays.insert(0, Card("Brightness"));
        displays.push(Note("This is the display's own backlight, not a dark film over the picture."));
    }
    displays.extend([Card("Keyboard"), Toggle("Brightness keys", "Win+F1 darker, Win+F2 brighter; with Shift in small steps", "brightness.keys", true)]);
    vec![
        page("Dock", "dock", "#6e6cf0", "#4b49c8", vec![
            Card(""),
            Slider("Size".into(), 2, (st.dock_size - 24.0) / (96.0 - 24.0)),
            Toggle("Magnification", "", "dock.magnify", true),
            Slider("Magnified size".into(), 3, (st.dock_mag - 1.0) / 1.5),
            Toggle("Hide and show the Dock by itself", "", "dock.autohide", true),
            Card("Icons"),
            Toggle("Recent items in their menus", "What a program would show on its taskbar button", "dock.recent", true),
            Toggle("Windows key + number opens them", "1 is the first icon, 0 the tenth", "dock.numbers", true),
            Note("Drag an icon to move it, drop files on it to open them there, click it with the middle button for another window."),
        ]),
        page("Menu Bar", "control", "#3f9bff", "#0a6fe8", vec![
            Card(""),
            Toggle("Show on all displays", "", "menubar.allDisplays", false),
            Toggle("Keep windows below it", "Maximized windows stop at the menu bar", "menubar.reserve", true),
            Card("Clock"),
            Toggle("24-hour clock", "", "menubar.clock24", false),
            Toggle("Seconds", "", "menubar.seconds", false),
            Toggle("Date", "", "menubar.showDate", true),
            Card("On the right"),
            Toggle("Icons of other programs", "What they would show next to the Windows clock", "menubar.extras", true),
            Toggle("Keyboard language", "", "menubar.input", true),
            Toggle("Battery", "", "menubar.showBattery", true),
            Card("Keyboard"),
            Toggle("Volume keys show the Mac's read-out", "", "menubar.volumeKeys", true),
        ]),
        page("Appearance", "droplet", "#55555c", "#2c2c31", vec![
            Card(""),
            Toggle("Liquid Glass", "", "appearance.liquidGlass", true),
            Seg("Widgets", "appearance.widgetStyle", &[("Glass", "glass"), ("Classic", "classic")]),
        ]),
        page("Wallpaper", "picture", "#4fd2e8", "#1a9fc2", vec![
            Card(""),
            Toggle("Live wallpaper", "", "wallpaper.on", true),
            Button("Picture", "Choose…", open("wallpaper")),
            Seg("Quality", "wallpaper.quality", &[("Low", "low"), ("Balanced", "balanced"), ("High", "high")]),
            Seg("Frame rate", "wallpaper.fps", &[("30", "30"), ("60", "60"), ("Max", "max")]),
            Card("It reacts to"),
            Toggle("Music", "", "wallpaper.audio", true),
            Toggle("The pointer", "", "wallpaper.mouse", true),
            Button("Music and equalizer", "Open…", open("music")),
            Card("When the PC is idle"),
            Toggle("Show it over everything", "", "screensaver.on", true),
            Seg("After", "screensaver.minutes", &[("2 min", "2"), ("5 min", "5"), ("10 min", "10")]),
        ]),
        page("Desktop", "taskbar", "#ffb340", "#f08a00", vec![
            Card(""),
            Toggle("Hide the Windows taskbar", "", "hideTaskbar", true),
            Toggle("Hide desktop icons", "", "desktop.hideIcons", false),
            Toggle("Windows key opens Launchpad", "", "startMenu.winKey", true),
        ]),
        page("Start-up & Lock", "lock", "#9a9aa2", "#6a6a72", vec![
            Card("Start-up"),
            Toggle("Open at login", "", "openAtLogin", false),
            Toggle("Start-up screen", "Black with the star until the desktop is ready", "boot.on", true),
            Toggle("Start-up sound", "", "boot.sound", true),
            Card("Lock screen"),
            Toggle("Mac lock screen", "In the menu bar's first menu, or Ctrl+Win+Q", "lock.mac", true),
            Toggle("Ask for sign-in after the idle screen", "", "lock.afterIdle", false),
            Seg("Windows lock after", "lock.windowsAfter", &[("Never", "0"), ("10 min", "10"), ("30 min", "30")]),
            Toggle("Your wallpaper on the Windows lock screen", "Win+L and sleep always use that one", "lock.picture", true),
        ]),
        page("Displays", "display", "#3f9bff", "#0a6fe8", displays),
        page("Devices", "headphones", "#ff6482", "#f0284f", devices(st)),
        page("Bagley", "orb", "#ff8a4c", "#b5179e", vec![
            Card(""),
            Toggle("Bagley", "In the menu bar, or Win+B", "bagley.on", true),
            Toggle("Speaks the answers", "With the voices Windows has", "bagley.voice", true),
            Seg("Language", "bagley.lang", &[("Auto", "auto"), ("Hrvatski", "hr"), ("English", "en")]),
            Card("Conversation"),
            Toggle("Ask the model in LM Studio", "Only when it is running, only on this PC", "bagley.local", true),
            Note("Bagley itself is a small model inside Mac Desktop. What you say to it stays on this PC."),
        ]),
        page("Games", "game", "#7bd88f", "#28a745", vec![
            Card(""),
            Toggle("Keep borderless games up with the Dock", "", "games.keep", true),
            Note("Games are left alone: only the Window menu makes one borderless, and only the Windows key opens the Dock over it."),
        ]),
        page("Notifications", "bell", "#ff6961", "#e5332a", vec![Card(""), Toggle("Mac-style notifications", "", "notifications.mac", true)]),
        page("Widgets", "widgets", "#64d2ff", "#0a9bd8", vec![
            Card(""),
            Toggle("Clock", "", "widgets.clock.on", true),
            Toggle("Weather", "", "widgets.weather.on", true),
            Toggle("Calendar", "", "widgets.calendar.on", true),
            Toggle("System", "", "widgets.system.on", true),
            Toggle("Notes", "", "widgets.notes.on", true),
        ]),
    ]
}

pub(super) fn count(st: &State) -> usize {
    pages(st).len()
}
pub(super) fn name(st: &State, i: usize) -> String {
    pages(st).get(i).map(|p| p.name.to_string()).unwrap_or_default()
}
/// The section with this name (any case), to open the panel on.
pub(super) fn find(st: &State, name: &str) -> Option<usize> {
    let n = name.to_lowercase();
    pages(st).iter().position(|p| p.name.to_lowercase().starts_with(&n))
}

fn get_path<'a>(v: &'a serde_json::Value, path: &str) -> &'a serde_json::Value {
    path.split('.').fold(v, |o, k| &o[k])
}

fn note_height(p: &Paint, t: &str, w: f32) -> f32 {
    p.gpu.measure_box(t, 11.5, 400, w).1 + 10.0
}

/// Returns how tall the panel would have to be to show the whole section (for the wheel).
pub(super) fn paint(p: &mut Paint, hits: &mut Hits<H>, st: &State, panel: R, page: usize, scroll: f32, hover: Option<(f32, f32)>) -> f32 {
    let dark = st.dark;
    let th = Theme { dark };
    let list = pages(st);
    let page = page.min(list.len() - 1);
    let over = |r: R| hover.is_some_and(|(x, y)| r.has(x, y));
    // the sections
    let side = R::new(panel.x, panel.y, SIDE, panel.h);
    p.push_layer(panel, 18.0, 1.0);
    p.fill(side, if dark { C::black(0.18) } else { C::white(0.28) });
    p.pop_layer();
    p.fill(R::new(side.r(), panel.y, 1.0, panel.h), th.sep());
    p.text("Settings", panel.x + 18.0, panel.y + 17.0, 17.0, 700, th.text(), 0.0);
    let mut y = panel.y + 52.0;
    for (i, s) in list.iter().enumerate() {
        let r = R::new(side.x + 9.0, y, SIDE - 18.0, 32.0);
        let on = i == page;
        if on {
            p.rrect(r, 8.0, crate::gfx::ACCENT);
        } else if over(r) {
            p.rrect(r, 8.0, if dark { C::white(0.08) } else { C::black(0.05) });
        }
        let t = R::new(r.x + 7.0, r.y + 5.0, 22.0, 22.0);
        p.gradient_rrect(t, 6.0, C::hex(s.tile.0), C::hex(s.tile.1));
        p.rrect_stroke(t.inset(0.25), 6.0, 0.5, C::white(0.25));
        p.svg(st.svgs.g(s.glyph), t.inset(4.0), C::white(1.0));
        p.text_in(s.name, R::new(t.r() + 8.0, r.y, r.r() - t.r() - 12.0, r.h), 13.0, if on { 600 } else { 500 }, if on { C::white(1.0) } else { th.text() }, Align::Left);
        hits.add(r, H::Page(i));
        y += 34.0;
    }
    // the chosen one
    let x = side.r() + 20.0;
    let w = panel.r() - 20.0 - x;
    p.text(list[page].name, x, panel.y + 17.0, 17.0, 700, th.text(), 0.0);
    let top = panel.y + 50.0;
    let clip = R::new(side.r() + 1.0, top, panel.r() - side.r() - 1.0, panel.b() - top - 1.0);
    p.push_clip(clip);
    let mut y = top + 2.0 - scroll;
    let s = &st.settings;
    let rows = &list[page].rows;
    let height = |r: &Row| match r {
        Row::Toggle(_, more, ..) if !more.is_empty() => TALL,
        Row::Device(_, _, more, _) if !more.is_empty() => TALL,
        _ => LINE,
    };
    let mut first = true; // in its card
    for (i, row) in rows.iter().enumerate() {
        let head = match row {
            Row::Card(n) => Some(*n),
            Row::Named(n) => Some(n.as_str()),
            _ => None,
        };
        if let Some(name) = head {
            if i > 0 {
                y += 16.0;
            }
            if !name.is_empty() {
                p.text(name, x + 2.0, y, 12.0, 600, th.text2(), 0.0);
                y += 21.0;
            }
            let h: f32 = rows[i + 1..].iter().take_while(|r| !matches!(r, Row::Card(_) | Row::Named(_) | Row::Note(_))).map(height).sum();
            module(p, R::new(x, y, w, h), dark);
            first = true;
            continue;
        }
        if let Row::Note(t) = row {
            let h = note_height(p, t, w - 8.0);
            p.text_box(t, R::new(x + 4.0, y + 7.0, w - 8.0, h), 11.5, 400, th.text2(), Align::Left);
            y += h + 4.0;
            continue;
        }
        let h = height(row);
        if !std::mem::take(&mut first) {
            p.fill(R::new(x + 14.0, y, w - 14.0, 1.0), th.sep());
        }
        let r = R::new(x + 14.0, y, w - 28.0, h);
        let seen = y + h > clip.y && y < clip.b();
        let label = |p: &mut Paint, t: &str, room: f32| {
            p.text_in(t, R::new(r.x, r.y, r.w - room, LINE), 13.0, 500, th.text(), Align::Left);
        };
        match row {
            Row::Toggle(name, more, path, def) => {
                let on = get_path(s, path).as_bool().unwrap_or(*def);
                if more.is_empty() {
                    label(p, name, 50.0);
                } else {
                    p.text_in(name, R::new(r.x, r.y + 6.0, r.w - 50.0, 21.0), 13.0, 500, th.text(), Align::Left);
                    p.text_in(more, R::new(r.x, r.y + 26.0, r.w - 50.0, 17.0), 11.5, 400, th.text2(), Align::Left);
                }
                toggle(p, R::new(r.r() - 38.0, r.cy() - 11.0, 38.0, 22.0), on, dark);
                if seen {
                    hits.add(r, H::Act(Act::Set((*path).into(), json!(!on))));
                }
            }
            Row::Seg(name, path, opts) => {
                let cur = match get_path(s, path) {
                    serde_json::Value::Number(n) => n.to_string(),
                    serde_json::Value::String(s) => s.clone(),
                    _ => String::new(),
                };
                let sel = opts.iter().position(|o| o.1 == cur).unwrap_or(if matches!(*path, "wallpaper.quality" | "screensaver.minutes") { 1 } else { 0 });
                let acts: Vec<(&str, Act)> = opts.iter().map(|(l, v)| (*l, Act::Set((*path).into(), v.parse::<u32>().map(|n| json!(n)).unwrap_or_else(|_| json!(v))))).collect();
                let sw = 70.0 * opts.len() as f32;
                label(p, name, sw + 8.0);
                let mut tmp = Hits::default();
                seg(p, &mut tmp, R::new(r.r() - sw, r.cy() - 12.0, sw, 24.0), &acts, sel, dark);
                if seen {
                    hits.list.extend(tmp.list);
                }
            }
            Row::Slider(name, id, v) => {
                let v = v.clamp(0.0, 1.0);
                label(p, name, 230.0);
                let sr = R::new(r.r() - 220.0, r.cy() - 2.0, 220.0, 4.0);
                p.rrect(sr, 2.0, if dark { C::white(0.18) } else { C::black(0.12) });
                p.rrect(R::new(sr.x, sr.y, (sr.w * v).max(4.0), sr.h), 2.0, crate::gfx::ACCENT);
                let kx = sr.x + 9.0 + (sr.w - 18.0) * v;
                p.circle(kx, sr.cy() + 0.8, 9.2, C::black(0.16));
                p.circle(kx, sr.cy(), 9.0, C::white(1.0));
                if seen {
                    hits.add(R::new(sr.x - 8.0, r.y + 4.0, sr.w + 16.0, h - 8.0), H::Slider(*id, R::new(sr.x + 9.0, sr.y, sr.w - 18.0, sr.h)));
                }
            }
            Row::Button(name, text, act) => {
                let bw = p.gpu.measure(text, 12.5, 500).0 + 26.0;
                label(p, name, bw + 8.0);
                let mut tmp = Hits::default();
                button(p, &mut tmp, R::new(r.r() - bw, r.cy() - 12.5, bw, 25.0), text, act.clone(), false, hover, dark);
                if seen {
                    hits.list.extend(tmp.list);
                }
            }
            Row::Info(name, now) => {
                let room = p.gpu.measure(name, 13.0, 500).0 + 14.0;
                label(p, name, 0.0);
                p.text_in(now, R::new(r.x + room, r.y, r.w - room, LINE), 13.0, 400, th.text2(), Align::Right);
            }
            Row::Device(glyph, name, more, now) => {
                let low = now.trim_end_matches('%').parse::<u8>().is_ok_and(|n| n <= 20);
                p.svg(st.svgs.g(glyph), R::new(r.x, r.cy() - 9.0, 18.0, 18.0), th.text2());
                let dy = if more.is_empty() { 0.0 } else { 6.0 };
                p.text_in(name, R::new(r.x + 28.0, r.y + dy, r.w - 130.0, if more.is_empty() { LINE } else { 21.0 }), 13.0, 500, th.text(), Align::Left);
                if !more.is_empty() {
                    p.text_in(more, R::new(r.x + 28.0, r.y + 26.0, r.w - 28.0, 17.0), 11.5, 400, th.text2(), Align::Left);
                }
                p.text_in(now, R::new(r.r() - 110.0, r.y, 110.0, h), 13.0, 500, if low { C::hex("#ff453a") } else { th.text2() }, Align::Right);
            }
            Row::Card(_) | Row::Named(_) | Row::Note(_) => {}
        }
        y += h;
    }
    p.pop_clip();
    y + scroll - panel.y + 18.0
}
