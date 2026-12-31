// The displays' own brightness: DDC/CI (the display's cable) for monitors, WMI for a laptop's
// panel. One command takes about 60 ms and Windows lets through one at a time, so a slider
// that sends every move piles them up. One thread owns the displays here: it holds only the
// latest value for each, writes to them in turn, tries again when a display did not listen
// and reads the truth back in the end. Without work it sleeps.
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::core::*;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::*;
use windows::Win32::System::Wmi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::info::Monitor;
use crate::util::from_wide;

/// The Mac's brightness keys know 16 segments.
pub const STEPS: f32 = 16.0;

/// What a display listens to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// commands over the display's cable
    Ddc,
    /// a laptop's panel, through Windows
    Panel,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub mon: Monitor,
    /// None: this display cannot be dimmed from the PC
    pub kind: Option<Kind>,
    /// where it is on the desktop
    pub rc: RECT,
    /// it has been asked; until then `kind` means nothing
    asked: bool,
}

impl Display {
    pub fn fraction(&self) -> f32 {
        fraction(&self.mon)
    }
}

fn fraction(m: &Monitor) -> f32 {
    if m.max > m.min {
        (m.value.clamp(m.min, m.max) - m.min) as f32 / (m.max - m.min) as f32
    } else {
        0.0
    }
}
fn value(m: &Monitor, f: f32) -> u32 {
    m.min + ((m.max.saturating_sub(m.min)) as f32 * f.clamp(0.0, 1.0)).round() as u32
}
/// One key press further, on the segments' lines. A value between two lines goes to the line
/// that is nearest to a whole step, so that no press is a tiny one.
fn stepped(m: &Monitor, notches: f32) -> u32 {
    if notches == 0.0 {
        return m.value;
    }
    let one = notches.abs() / STEPS;
    let at = (fraction(m) + notches / STEPS) / one;
    // half a line up when going up, down when going down: 6 is what is left of 6.25
    let line = if notches > 0.0 { (at + 0.5).floor() } else { (at - 0.5).ceil() };
    // a display with few steps of its own: at least one of them
    let v = value(m, line * one);
    if notches > 0.0 { v.max(m.value + 1).min(m.max) } else { v.min(m.value.saturating_sub(1)).max(m.min) }
}

// ------------------------------------------------------------------ what everybody sees
pub struct Brightness {
    sh: Arc<Shared>,
}
struct Shared {
    st: Mutex<State>,
    wake: Condvar,
}
#[derive(Default)]
struct State {
    shown: Vec<Display>,
    /// the latest value for each that has not been written yet
    want: Vec<Option<u32>>,
    look: bool,
    quit: bool,
}
impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Brightness {
    /// `msg` is posted to `notify` when the displays or their values have changed otherwise
    /// than by a call from here (found, read back, switched off): call `displays` again.
    pub fn start(notify: HWND, msg: u32) -> Self {
        let to = notify.0 as isize;
        Self::with(Real::default, move || unsafe {
            let _ = PostMessageW(Some(HWND(to as *mut _)), msg, WPARAM(0), LPARAM(0));
        })
    }

    fn with<L: Layer>(make: impl FnOnce() -> L + Send + 'static, tell: impl Fn() + Send + 'static) -> Self {
        let sh = Arc::new(Shared { st: Mutex::new(State { look: true, ..Default::default() }), wake: Condvar::new() });
        let s = sh.clone();
        if let Err(e) = std::thread::Builder::new().name("brightness".into()).stack_size(512 * 1024).spawn(move || work(&s, &mut make(), &tell)) {
            crate::log!("brightness: no thread: {e}");
        }
        Self { sh }
    }

    /// The displays that can be dimmed, from left to right. `index` stays the same as long as
    /// no display is added or removed.
    pub fn displays(&self) -> Vec<Monitor> {
        self.sh.lock().shown.iter().filter(|d| d.kind.is_some()).map(|d| d.mon.clone()).collect()
    }
    /// Also those that cannot (`kind` None), but none that is still being asked.
    pub fn all(&self) -> Vec<Display> {
        self.sh.lock().shown.iter().filter(|d| d.asked).cloned().collect()
    }
    /// Brightness of the display at this place, 0 to 1; None when it cannot be dimmed.
    pub fn at(&self, rc: &RECT) -> Option<f32> {
        let (x, y) = ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
        let st = self.sh.lock();
        let d = st.shown.iter().find(|d| x >= d.rc.left && x < d.rc.right && y >= d.rc.top && y < d.rc.bottom)?;
        d.kind.map(|_| d.fraction())
    }

    /// A slider was moved. Never waits: the thread writes the latest value when it gets there.
    pub fn set(&self, index: usize, value: u32) {
        self.change(|d| (d.mon.index == index).then_some(value));
    }
    /// All displays, 0 to 1.
    pub fn set_all(&self, fraction: f32) {
        self.change(|d| Some(value(&d.mon, fraction)));
    }
    /// Brightness keys: so many of the 16 segments up or down, each display from its own
    /// value. A quarter is what Shift and Option do on a Mac. False: no display can.
    pub fn step(&self, notches: f32) -> bool {
        self.change(|d| Some(stepped(&d.mon, notches)))
    }
    fn change(&self, f: impl Fn(&Display) -> Option<u32>) -> bool {
        let mut st = self.sh.lock();
        let State { shown, want, look, .. } = &mut *st;
        let (mut any, mut deaf) = (false, false);
        for (d, w) in shown.iter_mut().zip(want) {
            let Some(v) = f(d) else { continue };
            if d.kind.is_none() {
                deaf |= d.asked;
                continue;
            }
            d.mon.value = v.clamp(d.mon.min, d.mon.max);
            *w = Some(d.mon.value);
            any = true;
        }
        // it may only have been asleep the last time
        *look |= !any && deaf;
        drop(st);
        self.sh.wake.notify_one();
        any
    }

    /// Looks for displays that are new or gone and reads the values again (somebody may have
    /// used the display's own buttons). Cheap to call: when the Control Center opens, when
    /// Windows reports another arrangement, after the PC slept.
    pub fn refresh(&self) {
        self.sh.lock().look = true;
        self.sh.wake.notify_one();
    }
}

impl Drop for Brightness {
    fn drop(&mut self) {
        self.sh.lock().quit = true;
        self.sh.wake.notify_one();
    }
}

// ------------------------------------------------------------------ the thread
/// What the thread needs from the displays. The tests have slow, lying and vanishing ones.
trait Layer {
    /// Looks for the displays, from left to right, and holds on to them.
    fn open(&mut self) -> Vec<Found>;
    /// Are there others than at the last `open`? Cheap.
    fn changed(&mut self) -> bool;
    fn kind(&self, i: usize) -> Kind;
    /// Lowest, present and highest value.
    fn read(&mut self, i: usize) -> Option<(u32, u32, u32)>;
    fn write(&mut self, i: usize, v: u32) -> bool;
    /// How long after a write the display has made up its mind.
    fn settle(&self) -> Duration {
        Duration::from_millis(350)
    }
    /// Pause after a command that failed for the n-th time.
    fn pause(&self, n: u8) -> Duration {
        Duration::from_millis([0, 40, 120, 60, 0][n.min(4) as usize])
    }
}
#[derive(Clone, Debug)]
struct Found {
    /// the same display has the same id the next time
    id: String,
    name: String,
    rc: RECT,
}
/// So often a command is tried; before the last time everything is opened anew.
const TRIES: u8 = 4;

/// What only the thread knows about a display.
struct Own {
    id: String,
    fails: u8,
    /// nothing before this
    after: Instant,
    /// read it then
    check: Option<Instant>,
}
enum Job {
    Look,
    Write(usize, u32),
    Read(usize),
}
/// What a failure leads to.
#[derive(PartialEq)]
enum Then {
    Again,
    GiveUp,
    /// the displays are others now, and the numbers mean others
    Others,
}

/// What to do next; sleeps until there is something. None: the end.
fn next(sh: &Shared, own: &[Own], turn: &mut usize) -> Option<Job> {
    let mut st = sh.lock();
    loop {
        if st.quit {
            return None;
        }
        if std::mem::take(&mut st.look) {
            return Some(Job::Look);
        }
        let (now, n) = (Instant::now(), own.len());
        // in turn, so that a slider that keeps moving does not starve the other display
        for i in (0..n).map(|k| (*turn + k) % n) {
            if own[i].after <= now {
                if let Some(v) = st.want.get_mut(i).and_then(Option::take) {
                    *turn = i + 1;
                    return Some(Job::Write(i, v));
                }
            }
        }
        let writing = st.want.iter().any(Option::is_some);
        if !writing {
            if let Some(i) = own.iter().position(|o| o.check.is_some_and(|t| t <= now) && o.after <= now) {
                return Some(Job::Read(i));
            }
        }
        let due = own.iter().zip(&st.want).filter_map(|(o, w)| if w.is_some() { Some(o.after) } else { o.check.filter(|_| !writing).map(|t| t.max(o.after)) }).min();
        st = match due {
            Some(t) => sh.wake.wait_timeout(st, t.saturating_duration_since(now)).unwrap_or_else(|e| e.into_inner()).0,
            None => sh.wake.wait(st).unwrap_or_else(|e| e.into_inner()),
        };
    }
}

fn work<L: Layer>(sh: &Shared, l: &mut L, tell: &dyn Fn()) {
    let (mut own, mut turn): (Vec<Own>, usize) = (vec![], 0);
    while let Some(job) = next(sh, &own, &mut turn) {
        match job {
            Job::Look => {
                if l.changed() || own.iter().any(|o| o.fails >= TRIES) {
                    adopt(sh, &mut own, l.open(), tell);
                }
                let now = Instant::now();
                for o in &mut own {
                    (o.fails, o.after) = (0, now);
                    // what is being written now is read afterwards anyway
                    o.check.get_or_insert(now);
                }
            }
            Job::Write(i, v) => {
                let ok = l.write(i, v);
                let now = Instant::now();
                own[i].check = Some(now + l.settle());
                if ok {
                    own[i].fails = 0;
                } else if failed(sh, l, &mut own, i, tell) == Then::Again {
                    // once more, unless there is a newer value by now
                    if let Some(w) = sh.lock().want.get_mut(i) {
                        w.get_or_insert(v);
                    }
                }
            }
            Job::Read(i) => match l.read(i).filter(|(min, _, max)| max > min) {
                Some((min, v, max)) => {
                    (own[i].fails, own[i].check) = (0, None);
                    let mut st = sh.lock();
                    let newer = st.want.get(i).is_some_and(Option::is_some);
                    if let Some(d) = st.shown.get_mut(i) {
                        let was = d.clone();
                        (d.asked, d.kind) = (true, Some(l.kind(i)));
                        (d.mon.min, d.mon.max) = (min, max);
                        if !newer {
                            d.mon.value = v.clamp(min, max);
                        }
                        let news = was != *d;
                        drop(st);
                        if news {
                            tell();
                        }
                    }
                }
                None => {
                    if failed(sh, l, &mut own, i, tell) == Then::GiveUp {
                        // it does not answer at all: no slider that does nothing
                        own[i].check = None;
                        let mut st = sh.lock();
                        if let Some(w) = st.want.get_mut(i) {
                            *w = None;
                        }
                        if let Some(d) = st.shown.get_mut(i) {
                            let news = !d.asked || d.kind.is_some();
                            (d.asked, d.kind) = (true, None);
                            drop(st);
                            if news {
                                tell();
                            }
                        }
                    }
                }
            },
        }
    }
}

/// A command failed. The third time in a row the displays are opened anew: handles die when
/// displays come and go.
fn failed<L: Layer>(sh: &Shared, l: &mut L, own: &mut Vec<Own>, i: usize, tell: &dyn Fn()) -> Then {
    let o = &mut own[i];
    o.fails += 1;
    let n = o.fails;
    o.after = Instant::now() + l.pause(n);
    if n == TRIES - 1 {
        return if adopt(sh, own, l.open(), tell) { Then::Others } else { Then::Again };
    }
    if n < TRIES {
        return Then::Again;
    }
    crate::util::log_once("brightness: a display does not answer");
    if o.check.is_some_and(|t| t > Instant::now()) {
        // a value that could not be written: the reading that follows has tries of its own
        o.fails = 0;
    }
    Then::GiveUp
}

/// Takes over the displays that were found. True when they are others than before.
fn adopt(sh: &Shared, own: &mut Vec<Own>, found: Vec<Found>, tell: &dyn Fn()) -> bool {
    let now = Instant::now();
    let names = labels(&found);
    let mut st = sh.lock();
    let same = own.len() == found.len() && own.iter().zip(&found).all(|(o, f)| o.id == f.id);
    let was = std::mem::take(&mut st.shown);
    for (i, (f, label)) in found.iter().zip(names).enumerate() {
        // what is known of a display stays while others come and go
        let old = own.iter().position(|o| o.id == f.id).and_then(|k| was.get(k));
        let mut d = old.cloned().unwrap_or(Display { mon: Monitor { index: i, label: String::new(), min: 0, max: 100, value: 0 }, kind: None, rc: f.rc, asked: false });
        (d.mon.index, d.mon.label, d.rc) = (i, label, f.rc);
        st.shown.push(d);
    }
    let news = was != st.shown;
    if !same {
        // the numbers mean other displays now
        st.want = vec![None; found.len()];
        *own = found.into_iter().map(|f| Own { id: f.id, fails: 0, after: now, check: Some(now) }).collect();
    }
    drop(st);
    if news {
        tell();
    }
    !same
}

/// Names that tell two equal displays apart: by where they stand.
fn labels(found: &[Found]) -> Vec<String> {
    let mid = |f: &Found| ((f.rc.left + f.rc.right) / 2, (f.rc.top + f.rc.bottom) / 2);
    let name = |f: &Found| if f.name.is_empty() { "Display".to_string() } else { f.name.clone() };
    found
        .iter()
        .map(|f| {
            let twins: Vec<_> = found.iter().filter(|g| name(g) == name(f)).collect();
            if twins.len() < 2 {
                return name(f);
            }
            // side by side means more apart than half a display, in the same direction for all
            let apart = |k: fn((i32, i32)) -> i32, size: fn(&RECT) -> i32| {
                let mut at: Vec<i32> = twins.iter().map(|g| k(mid(g))).collect();
                at.sort_unstable();
                at.windows(2).all(|w| w[1] - w[0] > size(&f.rc) / 2).then(|| at.iter().filter(|&&v| v < k(mid(f))).count())
            };
            let (row, col) = (apart(|p| p.0, |r| r.right - r.left), apart(|p| p.1, |r| r.bottom - r.top));
            match (row, col, twins.len()) {
                (Some(i), _, 2) => format!("{} display", ["Left", "Right"][i.min(1)]),
                (Some(i), _, 3) => format!("{} display", ["Left", "Middle", "Right"][i.min(2)]),
                (_, Some(i), 2) => format!("{} display", ["Upper", "Lower"][i.min(1)]),
                _ => format!("{} {}", name(f), twins.iter().position(|g| std::ptr::eq(*g, f)).unwrap_or(0) + 1),
            }
        })
        .collect()
}

// ------------------------------------------------------------------ the real displays
#[derive(Default)]
struct Real {
    at: Vec<Handle>,
    /// how the desktop was at `open`
    seen: Option<Vec<(isize, [i32; 4])>>,
    wmi: Option<Wmi>,
    com: bool,
}
struct Handle {
    h: HANDLE,
    /// WMI's name for a laptop's panel
    panel: Option<String>,
    /// how it answered: the command itself, or Windows' wrapper around it
    plain: Option<bool>,
}

unsafe extern "system" fn each(m: HMONITOR, _: HDC, rc: *mut RECT, lp: LPARAM) -> BOOL {
    if let (Some(v), Some(r)) = ((lp.0 as *mut Vec<(HMONITOR, RECT)>).as_mut(), rc.as_ref()) {
        v.push((m, *r));
    }
    TRUE
}
fn desktop() -> Vec<(HMONITOR, RECT)> {
    let mut v: Vec<(HMONITOR, RECT)> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v
}
fn key(v: &[(HMONITOR, RECT)]) -> Vec<(isize, [i32; 4])> {
    v.iter().map(|(m, r)| (m.0 as isize, [r.left, r.top, r.right, r.bottom])).collect()
}

/// What Windows knows about the connected displays.
struct Target {
    /// "\\.\DISPLAY1": the desktop it shows
    gdi: String,
    name: String,
    /// "\\?\DISPLAY#XMI23C1#5&1234&0&UID4352#{...}"
    path: String,
    inside: bool,
}
fn targets() -> Vec<Target> {
    let mut out = vec![];
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != ERROR_SUCCESS {
            return out;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None) != ERROR_SUCCESS {
            return out;
        }
        for p in paths.iter().take(np as usize) {
            let mut s = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            s.header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size: size_of_val(&s) as u32, adapterId: p.sourceInfo.adapterId, id: p.sourceInfo.id };
            let mut t = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            t.header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size: size_of_val(&t) as u32, adapterId: p.targetInfo.adapterId, id: p.targetInfo.id };
            if DisplayConfigGetDeviceInfo(&mut s.header) != 0 || DisplayConfigGetDeviceInfo(&mut t.header) != 0 {
                continue;
            }
            let inside = [DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS].contains(&t.outputTechnology);
            out.push(Target { gdi: from_wide(&s.viewGdiDeviceName), name: from_wide(&t.monitorFriendlyDeviceName).trim().to_string(), path: from_wide(&t.monitorDevicePath), inside });
        }
    }
    out
}

/// Is WMI's panel "DISPLAY\LGD0469\4&1d6e4a3&0&UID265988_0" the display with this path?
fn same_panel(instance: &str, path: &str) -> bool {
    let p = path.trim_start_matches(r"\\?\").split("#{").next().unwrap_or("").replace('#', "\\").to_lowercase();
    let i = instance.to_lowercase();
    let i = i.rsplit_once('_').map_or(i.as_str(), |(a, _)| a);
    !p.is_empty() && p == i
}

impl Real {
    fn close(&mut self) {
        for h in self.at.drain(..) {
            if !h.h.is_invalid() {
                unsafe {
                    let _ = DestroyPhysicalMonitor(h.h);
                }
            }
        }
    }
}
impl Drop for Real {
    fn drop(&mut self) {
        self.close();
        self.wmi = None;
        if self.com {
            unsafe { CoUninitialize() };
        }
    }
}

impl Layer for Real {
    fn open(&mut self) -> Vec<Found> {
        self.close();
        let desk = desktop();
        self.seen = Some(key(&desk));
        let known = targets();
        // WMI only for a laptop: it starts a service
        let mut panels = vec![];
        if known.iter().any(|t| t.inside) {
            if !self.com {
                self.com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
            }
            if self.wmi.is_none() {
                self.wmi = Wmi::connect().ok();
            }
            panels = self.wmi.as_ref().and_then(|w| w.panels().ok()).unwrap_or_default();
        }
        let mut out: Vec<(Found, Handle)> = vec![];
        for (m, rc) in desk {
            let mut mi = MONITORINFOEXW::default();
            mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            let gdi = if unsafe { GetMonitorInfoW(m, &mut mi.monitorInfo) }.as_bool() { from_wide(&mi.szDevice) } else { String::new() };
            let mut mine = known.iter().filter(|t| t.gdi == gdi);
            // two when one picture is shown on two displays
            let mut n = 0u32;
            let mut v = vec![];
            unsafe {
                if GetNumberOfPhysicalMonitorsFromHMONITOR(m, &mut n).is_ok() && n > 0 {
                    v = vec![PHYSICAL_MONITOR::default(); n as usize];
                    if GetPhysicalMonitorsFromHMONITOR(m, &mut v).is_err() {
                        v.clear();
                    }
                }
            }
            for (i, h) in v.iter().map(|p| { p.hPhysicalMonitor }).chain(std::iter::repeat(HANDLE::default())).take(v.len().max(1)).enumerate() {
                let t = mine.next();
                let panel = t.filter(|t| t.inside).and_then(|t| panels.iter().find(|(p, _)| same_panel(p, &t.path)).or(panels.first())).map(|p| p.0.clone());
                let name = match t {
                    Some(t) if t.inside => "Built-in display".to_string(),
                    Some(t) => t.name.clone(),
                    None => String::new(),
                };
                let id = t.map(|t| t.path.clone()).filter(|p| !p.is_empty()).unwrap_or(format!("{gdi} {i}"));
                out.push((Found { id, name, rc }, Handle { h, panel, plain: None }));
            }
        }
        out.sort_by_key(|(f, _)| (f.rc.left, f.rc.top));
        let (found, at): (Vec<_>, Vec<_>) = out.into_iter().unzip();
        self.at = at;
        found
    }

    fn changed(&mut self) -> bool {
        self.seen.as_ref() != Some(&key(&desktop()))
    }

    fn kind(&self, i: usize) -> Kind {
        if self.at.get(i).is_some_and(|h| h.panel.is_some()) { Kind::Panel } else { Kind::Ddc }
    }

    fn read(&mut self, i: usize) -> Option<(u32, u32, u32)> {
        let h = self.at.get_mut(i)?;
        if let Some(p) = &h.panel {
            let all = self.wmi.as_ref()?.panels().ok()?;
            return all.iter().find(|(n, _)| n == p).map(|(_, v)| (0, *v as u32, 100));
        }
        if h.h.is_invalid() {
            return None;
        }
        let (mut min, mut v, mut max) = (0u32, 0u32, 0u32);
        // 0x10 is the brightness. Some displays do not tell what they can, then only this
        // works; others do not know it, then Windows may know another way
        if h.plain != Some(false) && unsafe { GetVCPFeatureAndVCPFeatureReply(h.h, 0x10, None, &mut v, Some(&mut max)) } != 0 && max > 0 && v <= max {
            h.plain = Some(true);
            return Some((0, v, max));
        }
        if h.plain != Some(true) && unsafe { GetMonitorBrightness(h.h, &mut min, &mut v, &mut max) } != 0 && max > min {
            h.plain = Some(false);
            return Some((min, v, max));
        }
        None
    }

    fn write(&mut self, i: usize, v: u32) -> bool {
        let Some(h) = self.at.get(i) else { return false };
        if let Some(p) = &h.panel {
            return self.wmi.as_ref().is_some_and(|w| w.set(p, v.min(100) as u8).is_ok());
        }
        !h.h.is_invalid() && unsafe { if h.plain == Some(false) { SetMonitorBrightness(h.h, v) } else { SetVCPFeature(h.h, 0x10, v) } } != 0
    }
}

/// A laptop's panel answers through root\wmi.
struct Wmi {
    svc: IWbemServices,
}
impl Wmi {
    fn connect() -> Result<Self> {
        unsafe {
            let loc: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let none = BSTR::new();
            let svc = loc.ConnectServer(&BSTR::from(r"root\wmi"), &none, &none, &none, WBEM_FLAG_CONNECT_USE_MAX_WAIT.0, &none, None)?;
            CoSetProxyBlanket(&svc, 10, 0, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
            Ok(Self { svc })
        }
    }
    fn query(&self, q: &str, mut f: impl FnMut(&IWbemClassObject) -> Result<()>) -> Result<()> {
        unsafe {
            let e = self.svc.ExecQuery(&BSTR::from("WQL"), &BSTR::from(q), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)?;
            CoSetProxyBlanket(&e, 10, 0, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
            loop {
                let (mut o, mut n) = ([None], 0u32);
                let r = e.Next(3000, &mut o, &mut n);
                r.ok()?;
                match o[0].take() {
                    Some(o) if n > 0 => f(&o)?,
                    _ => return Ok(()),
                }
            }
        }
    }
    fn get(o: &IWbemClassObject, name: PCWSTR) -> Result<VARIANT> {
        let mut v = VARIANT::default();
        unsafe { o.Get(name, 0, &mut v, None, None)? };
        Ok(v)
    }
    /// Name and percent of each panel.
    fn panels(&self) -> Result<Vec<(String, u8)>> {
        let mut out = vec![];
        self.query("SELECT InstanceName, CurrentBrightness FROM WmiMonitorBrightness WHERE Active = TRUE", |o| {
            let v = Self::get(o, w!("CurrentBrightness"))?;
            let pct = unsafe { VariantToUInt32(&v)? };
            out.push((BSTR::try_from(&Self::get(o, w!("InstanceName"))?)?.to_string(), pct.min(100) as u8));
            Ok(())
        })?;
        Ok(out)
    }
    /// The arguments of WmiSetBrightness.
    fn order(&self, v: u8) -> Result<IWbemClassObject> {
        unsafe {
            let (mut class, mut sig) = (None, None);
            self.svc.GetObject(&BSTR::from("WmiMonitorBrightnessMethods"), WBEM_FLAG_RETURN_WBEM_COMPLETE, None, Some(&mut class), None)?;
            class.ok_or(Error::from(E_POINTER))?.GetMethod(w!("WmiSetBrightness"), 0, &mut sig, std::ptr::null_mut())?;
            let args = sig.ok_or(Error::from(E_POINTER))?.SpawnInstance(0)?;
            args.Put(w!("Timeout"), 0, &VARIANT::from(1i32), 0)?;
            args.Put(w!("Brightness"), 0, &VARIANT::from(v), 0)?;
            Ok(args)
        }
    }
    fn set(&self, instance: &str, v: u8) -> Result<()> {
        let args = self.order(v)?;
        let mut path = None;
        self.query("SELECT * FROM WmiMonitorBrightnessMethods WHERE Active = TRUE", |o| {
            if BSTR::try_from(&Self::get(o, w!("InstanceName"))?)?.to_string() == instance {
                path = Some(BSTR::try_from(&Self::get(o, w!("__PATH"))?)?);
            }
            Ok(())
        })?;
        let path = path.ok_or(Error::from(E_FAIL))?;
        unsafe { self.svc.ExecMethod(&path, &BSTR::from("WmiSetBrightness"), WBEM_FLAG_RETURN_WBEM_COMPLETE, None, &args, None, None) }
    }
}

// ------------------------------------------------------------------ test switches
/// `--brightness-probe` only reads. `--brightness-time` writes the value that is already set,
/// a hundred times as fast as a mouse moves a slider: nothing to see, but the way is timed.
pub fn cli(args: &[String]) -> bool {
    let probe = args.iter().any(|a| a == "--brightness-probe");
    if probe {
        look_at_displays();
    } else if args.iter().any(|a| a == "--brightness-time") {
        hundred_moves();
    } else {
        return false;
    }
    true
}

fn look_at_displays() {
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let mut l = Real::default();
    let t = Instant::now();
    let found = l.open();
    println!("{} displays, opened in {:.1} ms", found.len(), ms(t));
    let names = labels(&found);
    for (i, (f, n)) in found.iter().zip(&names).enumerate() {
        let t = Instant::now();
        let r = l.read(i);
        let first = ms(t);
        let t = Instant::now();
        let ok = (0..5).filter(|_| l.read(i) == r).count();
        println!("  {n} ({}) {}x{} at {},{}: {:?}, {r:?}, first answer after {first:.0} ms, then {ok}/5 the same, {:.0} ms each", f.name, f.rc.right - f.rc.left, f.rc.bottom - f.rc.top, f.rc.left, f.rc.top, r.map(|_| l.kind(i)), ms(t) / 5.0);
    }
    let t = Instant::now();
    println!("others than before: {} ({:.2} ms)", l.changed(), ms(t));
    l.com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
    let t = Instant::now();
    match Wmi::connect() {
        Ok(w) => {
            println!("WMI after {:.0} ms", ms(t));
            println!("  laptop panels: {:?}", w.panels().map(|p| p.len()).map_err(|e| format!("{:08x}", e.code().0)));
            println!("  arguments for setting one: {:?}", w.order(50).and_then(|o| Ok((unsafe { VariantToUInt32(&Wmi::get(&o, w!("Brightness"))?)? }, unsafe { VariantToUInt32(&Wmi::get(&o, w!("Timeout"))?)? }))).map_err(|e| format!("{:08x}", e.code().0)));
        }
        Err(e) => println!("WMI: {:08x}", e.code().0),
    }
}

/// The real displays with a stopwatch, and with a lock on the value: only what was read first
/// may be written.
struct Timed {
    l: Real,
    first: Vec<Option<u32>>,
    done: Arc<Mutex<Vec<(usize, u32, Instant, bool)>>>,
}
impl Layer for Timed {
    fn open(&mut self) -> Vec<Found> {
        let f = self.l.open();
        self.first.resize(f.len(), None);
        f
    }
    fn changed(&mut self) -> bool {
        self.l.changed()
    }
    fn kind(&self, i: usize) -> Kind {
        self.l.kind(i)
    }
    fn read(&mut self, i: usize) -> Option<(u32, u32, u32)> {
        let r = self.l.read(i);
        if let (Some((_, v, _)), Some(f @ None)) = (r, self.first.get_mut(i)) {
            *f = Some(v);
        }
        r
    }
    fn write(&mut self, i: usize, v: u32) -> bool {
        let ok = self.first.get(i) == Some(&Some(v)) && self.l.write(i, v);
        if let Ok(mut d) = self.done.lock() {
            d.push((i, v, Instant::now(), ok));
        }
        ok
    }
}

fn hundred_moves() {
    let done = Arc::new(Mutex::new(vec![]));
    let (d, (tx, rx)) = (done.clone(), std::sync::mpsc::channel());
    let t = Instant::now();
    let b = Brightness::with(move || Timed { l: Real::default(), first: vec![], done: d }, move || { let _ = tx.send(()); });
    while b.all().is_empty() || b.sh.lock().shown.iter().any(|d| !d.asked) {
        if rx.recv_timeout(Duration::from_secs(5)).is_err() {
            println!("no display answered");
            return;
        }
    }
    let mons = b.displays();
    println!("{} displays known {:.0} ms after the start", mons.len(), t.elapsed().as_secs_f64() * 1000.0);
    for (what, both) in [("one slider", false), ("both at once", true)] {
        if let Ok(mut d) = done.lock() {
            d.clear();
        }
        let t = Instant::now();
        let mut slowest = 0.0f64;
        for _ in 0..100 {
            let c = Instant::now();
            for m in mons.iter().take(if both { mons.len() } else { 1 }) {
                b.set(m.index, m.value);
            }
            slowest = slowest.max(c.elapsed().as_secs_f64() * 1000.0);
            std::thread::sleep(Duration::from_millis(8));
        }
        let last = Instant::now();
        std::thread::sleep(Duration::from_millis(900));
        let d = done.lock().map(|d| d.clone()).unwrap_or_default();
        let end = d.last().map(|d| d.2).unwrap_or(last);
        println!("{what}: 100 moves in {:.0} ms, {} writes ({} failed), the last one done {:.0} ms after the last move; a move kept the caller {:.3} ms at most", last.duration_since(t).as_secs_f64() * 1000.0, d.len(), d.iter().filter(|d| !d.3).count(), end.saturating_duration_since(last).as_secs_f64() * 1000.0, slowest);
    }
    println!("values as before: {}", b.displays() == mons);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Displays on a table: each takes its time, some lie, fail or are pulled out.
    #[derive(Default)]
    struct Lab {
        mons: Vec<Toy>,
        lag: u64,
        log: Vec<(String, Option<u32>)>,
        opened: usize,
        /// the handles are dead until the next `open`
        stale: bool,
        open: Vec<String>,
        news: usize,
    }
    #[derive(Clone, Default)]
    struct Toy {
        id: &'static str,
        name: &'static str,
        x: i32,
        value: u32,
        /// so many commands fail
        fail: u32,
        /// takes only multiples of this
        grain: u32,
    }
    type Table = Arc<Mutex<Lab>>;
    struct Fake(Table);

    fn rc(x: i32, y: i32) -> RECT {
        RECT { left: x, top: y, right: x + 2560, bottom: y + 1440 }
    }
    fn toy(id: &'static str, x: i32, value: u32) -> Toy {
        Toy { id, name: "Mi Monitor", x, value, fail: 0, grain: 1 }
    }

    impl Fake {
        fn command(&mut self, i: usize, v: Option<u32>) -> Option<u32> {
            let lag = self.0.lock().unwrap().lag;
            std::thread::sleep(Duration::from_millis(lag));
            let mut l = self.0.lock().unwrap();
            let id = l.open.get(i)?.clone();
            l.log.push((id.clone(), v));
            if l.stale {
                return None;
            }
            let m = l.mons.iter_mut().find(|m| m.id == id)?;
            if m.fail > 0 {
                m.fail -= 1;
                return None;
            }
            if let Some(v) = v {
                m.value = v / m.grain * m.grain;
            }
            Some(m.value)
        }
    }
    impl Layer for Fake {
        fn open(&mut self) -> Vec<Found> {
            let mut l = self.0.lock().unwrap();
            (l.opened, l.stale) = (l.opened + 1, false);
            l.open = l.mons.iter().map(|m| m.id.to_string()).collect();
            l.mons.iter().map(|m| Found { id: m.id.into(), name: m.name.into(), rc: rc(m.x, 0) }).collect()
        }
        fn changed(&mut self) -> bool {
            let l = self.0.lock().unwrap();
            l.opened == 0 || !l.open.iter().eq(l.mons.iter().map(|m| m.id))
        }
        fn kind(&self, _: usize) -> Kind {
            Kind::Ddc
        }
        fn read(&mut self, i: usize) -> Option<(u32, u32, u32)> {
            self.command(i, None).map(|v| (0, v, 100))
        }
        fn write(&mut self, i: usize, v: u32) -> bool {
            self.command(i, Some(v)).is_some()
        }
        fn settle(&self) -> Duration {
            Duration::from_millis(25)
        }
        fn pause(&self, n: u8) -> Duration {
            Duration::from_millis(n as u64 * 2)
        }
    }

    fn start(lag: u64, mons: Vec<Toy>) -> (Table, Brightness) {
        let t: Table = Arc::new(Mutex::new(Lab { mons, lag, ..Default::default() }));
        let (a, b) = (t.clone(), t.clone());
        let br = Brightness::with(move || Fake(a), move || b.lock().unwrap().news += 1);
        (t, br)
    }
    fn until(what: &str, mut f: impl FnMut() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(10), "{what}: did not happen");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    /// Known, and everything read.
    fn ready(b: &Brightness, n: usize) {
        until("all displays asked", || b.all().len() == n);
        std::thread::sleep(Duration::from_millis(10));
    }
    fn values(b: &Brightness) -> Vec<u32> {
        b.displays().iter().map(|m| m.value).collect()
    }
    fn writes(t: &Table, id: &str) -> Vec<u32> {
        t.lock().unwrap().log.iter().filter(|l| l.0 == id).filter_map(|l| l.1).collect()
    }
    fn real(t: &Table, id: &str) -> u32 {
        t.lock().unwrap().mons.iter().find(|m| m.id == id).unwrap().value
    }

    #[test]
    fn a_hundred_quick_moves() {
        let (t, b) = start(12, vec![toy("a", 0, 50), toy("b", 2560, 70)]);
        ready(&b, 2);
        assert_eq!(values(&b), [50, 70]);
        t.lock().unwrap().log.clear();
        let s = Instant::now();
        for v in 0..100 {
            b.set(0, v);
            assert_eq!(values(&b)[0], v, "seen at once");
        }
        assert!(s.elapsed() < Duration::from_millis(300), "the caller waits for nothing");
        until("the last value", || real(&t, "a") == 99);
        // the command that was on its way, and the last value
        assert!(writes(&t, "a").len() <= 3, "{:?}", writes(&t, "a"));
        assert!(s.elapsed() < Duration::from_millis(500), "one after the other would be 1200");
        until("read back", || t.lock().unwrap().log.last() == Some(&("a".into(), None)));
        assert!(writes(&t, "b").is_empty(), "the other display is left alone");
        // and then nothing: not one command while nobody moves anything
        std::thread::sleep(Duration::from_millis(60));
        let n = t.lock().unwrap().log.len();
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(t.lock().unwrap().log.len(), n);
        assert_eq!(values(&b), [99, 70]);
    }

    #[test]
    fn both_in_turn() {
        let (t, b) = start(3, vec![toy("a", 0, 50), toy("b", 2560, 50)]);
        ready(&b, 2);
        for v in 0..60 {
            b.set(0, v);
            b.set(1, 100 - v);
            std::thread::sleep(Duration::from_millis(1));
        }
        until("both", || (real(&t, "a"), real(&t, "b")) == (59, 41));
        let (a, c) = (writes(&t, "a").len(), writes(&t, "b").len());
        assert!(a > 3 && a.abs_diff(c) <= 2, "{a} and {c}");
        // one slider that never rests does not starve the other
        b.set(1, 5);
        for v in 0..40 {
            b.set(0, v);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(real(&t, "b"), 5);
    }

    #[test]
    fn tries_again() {
        let (t, b) = start(1, vec![toy("a", 0, 50)]);
        ready(&b, 1);
        let news = t.lock().unwrap().news;
        t.lock().unwrap().mons[0].fail = 2;
        b.set(0, 30);
        until("the third time", || real(&t, "a") == 30);
        assert_eq!(writes(&t, "a"), [30, 30, 30]);
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!((values(&b), t.lock().unwrap().news), (vec![30], news), "as shown: nothing to tell");
        // it never takes it: the slider goes back to the truth
        t.lock().unwrap().mons[0].fail = TRIES as u32;
        b.set(0, 90);
        assert_eq!(values(&b), [90]);
        until("the truth", || values(&b) == [30]);
        assert!(t.lock().unwrap().news > news);
    }

    #[test]
    fn a_newer_value_beats_a_second_try() {
        let (t, b) = start(5, vec![toy("a", 0, 50)]);
        ready(&b, 1);
        t.lock().unwrap().mons[0].fail = 1;
        b.set(0, 10);
        std::thread::sleep(Duration::from_millis(2));
        b.set(0, 80);
        until("80", || real(&t, "a") == 80);
        assert_eq!(writes(&t, "a"), [10, 80]);
    }

    #[test]
    fn the_display_has_the_last_word() {
        let (t, b) = start(1, vec![Toy { grain: 10, ..toy("a", 0, 50) }]);
        ready(&b, 1);
        b.set(0, 47);
        assert_eq!(values(&b), [47]);
        until("40", || values(&b) == [40]);
        // somebody uses the display's own buttons
        t.lock().unwrap().mons[0].value = 20;
        b.refresh();
        until("20", || values(&b) == [20]);
    }

    #[test]
    fn a_display_that_does_not_listen() {
        let (t, b) = start(1, vec![Toy { fail: 10_000, ..toy("a", 0, 50) }, toy("b", 2560, 70)]);
        ready(&b, 2);
        assert_eq!((b.displays().len(), b.displays()[0].index), (1, 1), "no slider that does nothing");
        assert_eq!(b.all().iter().map(|d| d.kind).collect::<Vec<_>>(), [None, Some(Kind::Ddc)]);
        assert_eq!((b.at(&rc(0, 0)), b.at(&rc(2560, 0))), (None, Some(0.7)));
        b.set(0, 10);
        b.set_all(0.5);
        until("the other one", || real(&t, "b") == 50);
        assert!(writes(&t, "a").is_empty());
        // nobody listens: the keys say so, and look again
        t.lock().unwrap().mons[1].fail = 10_000;
        b.refresh();
        until("both are deaf", || b.displays().is_empty());
        assert!(!b.step(1.0));
        // they were only asleep
        t.lock().unwrap().mons.iter_mut().for_each(|m| m.fail = 0);
        assert!(!b.step(1.0));
        until("awake", || b.displays().len() == 2);
        assert!(b.step(1.0));
        until("one step", || (real(&t, "a"), real(&t, "b")) == (56, 56));
    }

    #[test]
    fn dead_handles_are_renewed() {
        let (t, b) = start(1, vec![toy("a", 0, 50)]);
        ready(&b, 1);
        t.lock().unwrap().stale = true;
        b.set(0, 25);
        until("25", || real(&t, "a") == 25);
        assert_eq!((t.lock().unwrap().opened, values(&b)), (2, vec![25]));
    }

    #[test]
    fn displays_come_and_go() {
        let (t, b) = start(1, vec![toy("a", 0, 50), toy("b", 2560, 70)]);
        ready(&b, 2);
        // the left one is pulled out while it is being set
        t.lock().unwrap().mons.remove(0);
        b.set(0, 10);
        until("one is left", || b.all().len() == 1);
        let d = b.displays();
        assert_eq!((d[0].index, d[0].value, d[0].label.as_str()), (0, 70, "Mi Monitor"));
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(real(&t, "b"), 70, "the order for the other one does not reach it");
        // another one comes: known ones stay on screen meanwhile
        t.lock().unwrap().mons.insert(0, Toy { name: "", ..toy("c", -2560, 5) });
        b.refresh();
        until("two again", || b.all().len() == 2);
        assert_eq!(b.displays().iter().map(|m| (m.index, m.value, m.label.clone())).collect::<Vec<_>>(), [(0, 5, "Display".into()), (1, 70, "Mi Monitor".into())]);
        b.set_all(1.0);
        until("all bright", || (real(&t, "b"), real(&t, "c")) == (100, 100));
    }

    #[test]
    fn stops() {
        let (t, b) = start(5, vec![toy("a", 0, 50)]);
        ready(&b, 1);
        b.set(0, 60);
        drop(b);
        // the thread held the last two
        until("the thread ended", || Arc::strong_count(&t) == 1);
    }

    #[test]
    fn sixteen_steps() {
        let m = |value, max| Monitor { index: 0, label: String::new(), min: 0, max, value };
        let mut v = vec![0];
        while *v.last().unwrap() < 100 {
            v.push(stepped(&m(*v.last().unwrap(), 100), 1.0));
        }
        assert_eq!(v, [0, 6, 13, 19, 25, 31, 38, 44, 50, 56, 63, 69, 75, 81, 88, 94, 100]);
        for w in v.windows(2) {
            assert_eq!(stepped(&m(w[1], 100), -1.0), w[0], "the same way back");
        }
        assert_eq!((stepped(&m(100, 100), 1.0), stepped(&m(0, 100), -1.0)), (100, 0));
        // between two lines: at least half a step
        for x in 0..=100u32 {
            let (up, down) = (stepped(&m(x, 100), 1.0), stepped(&m(x, 100), -1.0));
            assert!((x >= 97 && up == 100) || (3..=10).contains(&(up - x)), "{x} -> {up}");
            assert!((x <= 3 && down == 0) || (3..=10).contains(&(x - down)), "{x} -> {down}");
            assert!(x == 100 || stepped(&m(x, 100), 0.25) > x);
        }
        // few steps of its own, many steps of its own, another lowest value
        assert_eq!((0..10).map(|x| stepped(&m(x, 10), 1.0)).collect::<Vec<_>>(), (1..=10).collect::<Vec<_>>());
        assert_eq!(stepped(&m(512, 1024), 1.0), 576);
        assert_eq!(stepped(&Monitor { min: 20, ..m(20, 100) }, 1.0), 25);
        assert_eq!(stepped(&m(33, 100), 0.0), 33);
    }

    #[test]
    fn names_tell_twins_apart() {
        let f = |name: &str, x, y| Found { id: String::new(), name: name.into(), rc: rc(x, y) };
        let l = |v: &[Found]| labels(v).join(", ");
        assert_eq!(l(&[f("Mi Monitor", 0, 0), f("Mi Monitor", 2560, 0)]), "Left display, Right display");
        assert_eq!(l(&[f("Mi Monitor", 0, 0), f("Mi Monitor", 300, 1440)]), "Upper display, Lower display");
        assert_eq!(l(&[f("", 0, 0), f("", 2560, 0), f("", 5120, 0)]), "Left display, Middle display, Right display");
        assert_eq!(l(&[f("Built-in display", 0, 0), f("DELL U2723QE", 2560, 0)]), "Built-in display, DELL U2723QE");
        // the same picture on both
        assert_eq!(l(&[f("Mi Monitor", 0, 0), f("Mi Monitor", 0, 0)]), "Mi Monitor 1, Mi Monitor 2");
        assert_eq!(l(&[f("", 0, 0)]), "Display");
    }

    #[test]
    fn panels_are_found_by_their_path() {
        let p = r"\\?\DISPLAY#LGD0469#4&1d6e4a3&0&UID265988#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        assert!(same_panel(r"DISPLAY\LGD0469\4&1D6E4A3&0&UID265988_0", p));
        assert!(!same_panel(r"DISPLAY\LGD0469\4&1d6e4a3&0&UID265989_0", p));
        assert!(!same_panel("", ""));
    }
}
