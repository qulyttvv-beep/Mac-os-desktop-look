// Windows of the shell: transparent, composited (DirectComposition) popups drawn with
// Direct2D. Window messages are turned into events that the app handles after dispatch,
// so no component is ever borrowed twice.
pub mod airpods;
pub mod art;
pub mod bagley;
pub mod banner;
pub mod boot;
pub mod dock;
pub mod drop;
pub mod hud;
pub mod launchpad;
pub mod lock;
pub mod menubar;
pub mod popup;
pub mod spotlight;
pub mod tip;
pub mod widgets;

use std::cell::RefCell;
use std::collections::HashMap;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::gfx::{Gpu, Image, Paint, Surface, C, R};
use crate::util::WStr;

#[derive(Debug, Clone)]
pub enum Ev {
    Move(HWND, f32, f32),
    Down(HWND, f32, f32, u8),
    Up(HWND, f32, f32, u8),
    Wheel(HWND, f32),
    Leave(HWND),
    Key(HWND, u32, bool),
    Char(HWND, char),
    Active(HWND, bool),
    Dpi(HWND, u32),
    App(u32, usize, isize),
    Display,
    Setting,
    Session(u32),
    TaskbarCreated,
    /// The middle button, down or up again.
    Middle(HWND, f32, f32, bool),
    /// The mouse no longer belongs to a window it was pressed in (after `Up`, or instead of
    /// it when something else took it away).
    Lost(HWND),
    /// Something is dragged over a window (screen px, whether it is files), left it again, or
    /// files were dropped there.
    Drag(HWND, i32, i32, bool),
    DragLeave(HWND),
    Drop(HWND, i32, i32, Vec<String>),
    /// What the taskbar hears about other windows (RegisterShellHookWindow): what, which.
    Shell(u32, isize),
    Tray(u32),
    Power,
    /// Text another process of ours sent (WM_COPYDATA): the Chrome equalizer's host.
    Copy(String),
}

#[derive(Default, Clone, Copy)]
struct Flags {
    noactivate: bool,
    tracking: bool,
}

thread_local! {
    static EVENTS: RefCell<Vec<Ev>> = const { RefCell::new(Vec::new()) };
    static FLAGS: RefCell<HashMap<isize, Flags>> = RefCell::new(HashMap::new());
    static SCALES: RefCell<HashMap<isize, f32>> = RefCell::new(HashMap::new());
}
static mut TASKBAR_CREATED: u32 = 0;
static mut SHELL_HOOK: u32 = 0;
/// Self-test: windows never appear; `draw` renders into a PNG instead.
static CAPTURE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn set_capture(on: bool) {
    CAPTURE.store(on, std::sync::atomic::Ordering::Relaxed);
}
fn capturing() -> bool {
    CAPTURE.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn take_events() -> Vec<Ev> {
    EVENTS.with(|e| std::mem::take(&mut *e.borrow_mut()))
}
fn push(e: Ev) {
    EVENTS.with(|v| v.borrow_mut().push(e));
}
/// Queue an event from a callback on the UI thread (window-event hooks).
pub fn post(e: Ev) {
    push(e);
}
fn scale_of(h: HWND) -> f32 {
    SCALES.with(|s| *s.borrow().get(&(h.0 as isize)).unwrap_or(&1.0))
}

fn xy(h: HWND, l: LPARAM) -> (f32, f32) {
    let s = scale_of(h);
    let x = (l.0 & 0xffff) as i16 as f32;
    let y = ((l.0 >> 16) & 0xffff) as i16 as f32;
    (x / s, y / s)
}

pub const WM_TRAY: u32 = WM_APP + 10;
/// WM_COPYDATA tag for UTF-8 text between our processes.
pub const COPY_TEXT: usize = 0x4d44_4551;
const WM_MOUSELEAVE: u32 = 0x02A3;

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let key = h.0 as isize;
    match m {
        WM_MOUSEMOVE => {
            let tracking = FLAGS.with(|f| f.borrow().get(&key).map(|x| x.tracking).unwrap_or(false));
            if !tracking {
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
                FLAGS.with(|f| f.borrow_mut().entry(key).or_default().tracking = true);
            }
            let (x, y) = xy(h, l);
            push(Ev::Move(h, x, y));
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            FLAGS.with(|f| f.borrow_mut().entry(key).or_default().tracking = false);
            push(Ev::Leave(h));
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let (x, y) = xy(h, l);
            let _ = SetCapture(h);
            push(Ev::Down(h, x, y, if m == WM_LBUTTONDOWN { 0 } else { 1 }));
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let (x, y) = xy(h, l);
            push(Ev::Up(h, x, y, if m == WM_LBUTTONUP { 0 } else { 1 }));
            let _ = ReleaseCapture();
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            push(Ev::Lost(h));
            LRESULT(0)
        }
        WM_MBUTTONDOWN | WM_MBUTTONUP => {
            let (x, y) = xy(h, l);
            push(Ev::Middle(h, x, y, m == WM_MBUTTONDOWN));
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            SetCapture(h);
            let (x, y) = xy(h, l);
            push(Ev::Down(h, x, y, 0));
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let d = ((w.0 >> 16) & 0xffff) as i16 as f32 / 120.0;
            push(Ev::Wheel(h, d));
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            push(Ev::Key(h, w.0 as u32, true));
            if m == WM_SYSKEYDOWN && w.0 as u32 == VK_F4.0 as u32 {
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_KEYUP | WM_SYSKEYUP => {
            push(Ev::Key(h, w.0 as u32, false));
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(c) = char::from_u32(w.0 as u32) {
                push(Ev::Char(h, c));
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let on = (w.0 & 0xffff) != 0;
            // losing the focus because we hid the window ourselves is no news to the app
            if on || IsWindowVisible(h).as_bool() {
                push(Ev::Active(h, on));
            }
            DefWindowProcW(h, m, w, l)
        }
        WM_MOUSEACTIVATE => {
            let na = FLAGS.with(|f| f.borrow().get(&key).map(|x| x.noactivate).unwrap_or(false));
            if na {
                LRESULT(MA_NOACTIVATE as isize)
            } else {
                DefWindowProcW(h, m, w, l)
            }
        }
        WM_SETCURSOR => {
            let _ = SetCursor(LoadCursorW(None, IDC_ARROW).ok());
            LRESULT(1)
        }
        WM_DPICHANGED => {
            push(Ev::Dpi(h, (w.0 & 0xffff) as u32));
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_COPYDATA => {
            let cd = &*(l.0 as *const windows::Win32::System::DataExchange::COPYDATASTRUCT);
            if cd.dwData == COPY_TEXT && !cd.lpData.is_null() && cd.cbData < 65536 {
                let b = std::slice::from_raw_parts(cd.lpData as *const u8, cd.cbData as usize);
                push(Ev::Copy(String::from_utf8_lossy(b).into_owned()));
                return LRESULT(1);
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            push(Ev::Display);
            DefWindowProcW(h, m, w, l)
        }
        WM_SETTINGCHANGE => {
            push(Ev::Setting);
            DefWindowProcW(h, m, w, l)
        }
        WM_WTSSESSION_CHANGE => {
            push(Ev::Session(w.0 as u32));
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            push(Ev::Power);
            LRESULT(1)
        }
        WM_TRAY => {
            push(Ev::Tray(l.0 as u32 & 0xffff));
            LRESULT(0)
        }
        WM_CLOSE => LRESULT(0),
        WM_ENDSESSION => {
            // logging off / shutting down: no time for the event queue
            if w.0 != 0 {
                crate::sys::win::appbar_remove_all();
                let orig = crate::sys::win::TASKBAR_ORIGINAL.load(std::sync::atomic::Ordering::Relaxed);
                if orig != u32::MAX {
                    crate::sys::win::taskbar_set_state(orig);
                }
            }
            LRESULT(0)
        }
        x if x >= WM_APP && x < WM_APP + 64 => {
            push(Ev::App(x - WM_APP, w.0, l.0));
            LRESULT(0)
        }
        x if x != 0 && x == TASKBAR_CREATED => {
            push(Ev::TaskbarCreated);
            LRESULT(0)
        }
        x if x != 0 && x == SHELL_HOOK => {
            push(Ev::Shell(w.0 as u32, l.0));
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

pub fn register_class() {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let cls = WStr::new("MacDesktopUI");
        let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, style: CS_DBLCLKS, lpfnWndProc: Some(wndproc), hInstance: hinst.into(), lpszClassName: cls.pcwstr(), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassExW(&wc);
        TASKBAR_CREATED = RegisterWindowMessageW(w!("TaskbarCreated"));
        SHELL_HOOK = RegisterWindowMessageW(w!("SHELLHOOK"));
    }
}

/// The hidden top-level window that receives broadcasts and app messages.
pub fn message_window() -> HWND {
    unsafe {
        let cls = WStr::new("MacDesktopUI");
        let t = WStr::new("Mac Desktop");
        CreateWindowExW(WS_EX_TOOLWINDOW, cls.pcwstr(), t.pcwstr(), WS_POPUP, 0, 0, 0, 0, None, None, Some(GetModuleHandleW(None).unwrap_or_default().into()), None).unwrap_or_default()
    }
}

pub fn monitor_scale_at(x: i32, y: i32) -> f32 {
    unsafe {
        let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        dx as f32 / 96.0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Mon {
    pub rc: RECT,
    pub work: RECT,
    pub primary: bool,
    pub scale: f32,
}

unsafe extern "system" fn mon_cb(m: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
    let v = &mut *(lp.0 as *mut Vec<Mon>);
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if GetMonitorInfoW(m, &mut mi).as_bool() {
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        v.push(Mon { rc: mi.rcMonitor, work: mi.rcWork, primary: mi.dwFlags & 1 != 0, scale: dx as f32 / 96.0 });
    }
    TRUE
}
pub fn monitors() -> Vec<Mon> {
    let mut v = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(mon_cb), LPARAM(&mut v as *mut _ as isize));
    }
    v.sort_by_key(|m: &Mon| (!m.primary, m.rc.left));
    v
}

#[derive(Clone, Copy, PartialEq)]
pub enum Style {
    Bar,      // top-most, never takes focus
    Popup,    // top-most, takes focus (keyboard), closes when it loses it
    Desktop,  // at desktop level, never takes focus
    DesktopKb, // at desktop level, takes focus when clicked (notes)
}

pub struct Win {
    pub hwnd: HWND,
    pub surf: Option<Surface>,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale: f32,
    pub shown: bool,
    pub dirty: bool,
    pub through: bool,
    pub style: Style,
    pub capture: Option<std::path::PathBuf>,
}

impl Win {
    pub fn new(gpu: &Gpu, style: Style, title: &str) -> Win {
        unsafe {
            let mut ex = WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP;
            if matches!(style, Style::Bar | Style::Popup) {
                ex |= WS_EX_TOPMOST;
            }
            if matches!(style, Style::Bar | Style::Desktop) {
                ex |= WS_EX_NOACTIVATE;
            }
            if matches!(style, Style::Bar) {
                ex |= WS_EX_LAYERED;
            }
            let cls = WStr::new("MacDesktopUI");
            let t = WStr::new(title);
            let hwnd = CreateWindowExW(ex, cls.pcwstr(), t.pcwstr(), WS_POPUP, 0, 0, 8, 8, None, None, Some(GetModuleHandleW(None).unwrap_or_default().into()), None).unwrap_or_default();
            FLAGS.with(|f| f.borrow_mut().insert(hwnd.0 as isize, Flags { noactivate: matches!(style, Style::Bar | Style::Desktop), tracking: false }));
            if matches!(style, Style::Bar) {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            }
            let surf = gpu.surface(hwnd, 8, 8).ok();
            Win { hwnd, surf, x: 0, y: 0, w: 8, h: 8, scale: 1.0, shown: false, dirty: true, through: false, style, capture: None }
        }
    }

    /// Place at (x, y) physical px, size in DIPs at the scale of that spot.
    pub fn place(&mut self, gpu: &Gpu, x: i32, y: i32, wd: f32, hd: f32, scale: f32) {
        let (w, h) = ((wd * scale).round() as i32, (hd * scale).round() as i32);
        let changed = x != self.x || y != self.y || w != self.w || h != self.h || scale != self.scale;
        self.scale = scale;
        SCALES.with(|s| s.borrow_mut().insert(self.hwnd.0 as isize, scale));
        if !changed {
            return;
        }
        let resized = w != self.w || h != self.h;
        self.x = x;
        self.y = y;
        self.w = w.max(1);
        self.h = h.max(1);
        unsafe {
            let z = if matches!(self.style, Style::Bar | Style::Popup) { Some(HWND_TOPMOST) } else { None };
            let flags = SWP_NOACTIVATE | if z.is_none() { SWP_NOZORDER } else { SET_WINDOW_POS_FLAGS(0) };
            let _ = SetWindowPos(self.hwnd, z, x, y, self.w, self.h, flags);
        }
        if resized {
            if let Some(s) = &mut self.surf {
                s.resize(gpu, self.w as u32, self.h as u32);
            }
        }
        self.dirty = true;
    }

    pub fn show(&mut self, on: bool) {
        if on == self.shown {
            return;
        }
        self.shown = on;
        if capturing() {
            return;
        }
        unsafe {
            if on {
                let cmd = if matches!(self.style, Style::Popup) { SW_SHOW } else { SW_SHOWNA };
                let _ = ShowWindow(self.hwnd, cmd);
                if matches!(self.style, Style::Popup) {
                    crate::sys::win::focus(self.hwnd);
                    let _ = SetFocus(Some(self.hwnd));
                }
            } else {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.dirty = true;
    }

    /// Put a top-most window back above the other top-most windows (a full-screen app that
    /// keeps itself top-most covers it when it comes to the front).
    pub fn raise(&self) {
        if capturing() {
            return;
        }
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        }
    }

    /// Let clicks fall through to whatever is below (or not).
    pub fn set_through(&mut self, on: bool) {
        if on == self.through {
            return;
        }
        self.through = on;
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
            let mut nx = if on { ex | WS_EX_TRANSPARENT.0 } else { ex & !WS_EX_TRANSPARENT.0 };
            if ex & WS_EX_LAYERED.0 == 0 {
                nx |= WS_EX_LAYERED.0;
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, nx as isize);
                let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), 255, LWA_ALPHA);
            } else {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, nx as isize);
            }
        }
    }

    pub fn draw(&mut self, gpu: &Gpu, dark: bool, f: &mut dyn FnMut(&mut Paint)) {
        self.dirty = false;
        let (x, y, s) = (self.x as f32, self.y as f32, self.scale);
        if let Some(path) = self.capture.take() {
            if let Ok(off) = gpu.offscreen(self.w as u32, self.h as u32) {
                gpu.paint(&off.rt, self.w as u32, self.h as u32, (x, y), s, dark, f);
                let px = off.read(gpu);
                let _ = crate::gfx::save_png(&gpu.wic, &path, self.w as u32, self.h as u32, &px, true);
            }
            return;
        }
        if let Some(surf) = &mut self.surf {
            surf.draw(gpu, (x, y), s, dark, f);
        }
    }

    /// Screen point (physical px) -> window DIPs.
    pub fn to_local(&self, sx: i32, sy: i32) -> (f32, f32) {
        ((sx - self.x) as f32 / self.scale, (sy - self.y) as f32 / self.scale)
    }
    pub fn contains_screen(&self, sx: i32, sy: i32) -> bool {
        self.shown && sx >= self.x && sy >= self.y && sx < self.x + self.w && sy < self.y + self.h
    }
}

// ------------------------------------------------------------------ shared look
pub struct Theme {
    pub dark: bool,
}
impl Theme {
    pub fn text(&self) -> C {
        if self.dark {
            C::hex("#f5f5f7")
        } else {
            C::hex("#1d1d1f")
        }
    }
    pub fn text2(&self) -> C {
        if self.dark {
            C::white(0.6)
        } else {
            C::black(0.55)
        }
    }
    pub fn text3(&self) -> C {
        if self.dark {
            C::white(0.32)
        } else {
            C::black(0.3)
        }
    }
    pub fn sep(&self) -> C {
        if self.dark {
            C::white(0.12)
        } else {
            C::black(0.1)
        }
    }
    pub fn menu_tint(&self) -> C {
        if self.dark {
            C::rgba(38, 38, 42, 0.72)
        } else {
            C::rgba(236, 236, 240, 0.7)
        }
    }
    pub fn tile(&self) -> C {
        if self.dark {
            C::white(0.1)
        } else {
            C::white(0.55)
        }
    }
    pub fn border(&self) -> C {
        if self.dark {
            C::white(0.14)
        } else {
            C::black(0.14)
        }
    }
}

pub const MENU_HI: C = C::rgba(47, 111, 232, 1.0);

/// SVG glyphs and app icons from assets/svg.json (the Electron build's icons.js).
pub struct Svgs {
    pub app: HashMap<String, String>,
    pub glyph: HashMap<String, String>,
}
impl Svgs {
    pub fn load() -> Svgs {
        let text = std::fs::read_to_string(crate::gfx::asset("svg.json")).unwrap_or_default();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let grab = |k: &str| -> HashMap<String, String> { v[k].as_object().map(|o| o.iter().filter_map(|(a, b)| b.as_str().map(|s| (a.clone(), s.to_string()))).collect()).unwrap_or_default() };
        Svgs { app: grab("app"), glyph: grab("glyph") }
    }
    pub fn g(&self, k: &str) -> &str {
        self.glyph.get(k).map(|s| s.as_str()).unwrap_or("")
    }
}

const GENERIC: [(&str, &str); 10] = [
    ("#6ac4ff", "#0a7aff"),
    ("#8d8bff", "#5856d6"),
    ("#d58cff", "#a64fd8"),
    ("#ff7aa0", "#ff2d55"),
    ("#ff8a7a", "#f2382d"),
    ("#ffbe55", "#ff9500"),
    ("#6be38a", "#26b14c"),
    ("#5fd8d2", "#1fa6bb"),
    ("#b3b3bb", "#62626d"),
    ("#cfae88", "#9b7a55"),
];

/// A letter tile for apps without an icon (same colours as the web build).
pub fn generic_icon(p: &mut Paint, r: R, name: &str) {
    let n = name.trim();
    let mut hash: u32 = 0;
    for ch in n.to_lowercase().encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(ch as u32);
    }
    let (top, bottom) = GENERIC[(hash % GENERIC.len() as u32) as usize];
    let letter = n.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
    let inner = r.inset(r.w * 0.04);
    p.squircle_gradient(inner, C::hex(top), C::hex(bottom));
    p.text_in(&letter, inner, r.h * 0.4, 600, C::white(1.0), crate::gfx::Align::Center);
}

/// Icons by key: an app svg, or a cached PNG.
pub struct IconImages {
    pub map: HashMap<String, Option<Image>>,
    /// the shell's own icons
    pub art: art::Art,
}
impl IconImages {
    pub fn new() -> Self {
        IconImages { map: HashMap::new(), art: art::Art::new() }
    }
    /// `src`: where an app's icon comes from (sys::icons), or "art:" and one of our pictures.
    pub fn get(&mut self, gpu: &Gpu, icons: &mut crate::sys::icons::Icons, src: &str) -> Option<&Image> {
        if let Some(k) = src.strip_prefix("art:") {
            return self.art.get(gpu, k);
        }
        if !self.map.contains_key(src) {
            match icons.get(src) {
                Some(path) => {
                    let img = gpu.load_image(&path, 256);
                    self.map.insert(src.to_string(), img);
                }
                None => return None,
            }
        }
        self.map.get(src).and_then(|x| x.as_ref())
    }
    pub fn forget(&mut self, src: &str) {
        self.map.remove(src);
    }
}

/// Hit regions collected while painting (DIPs) with what they do.
pub struct Hits<A: Clone> {
    pub list: Vec<(R, A)>,
}
impl<A: Clone> Default for Hits<A> {
    fn default() -> Self {
        Hits { list: Vec::new() }
    }
}
impl<A: Clone> Hits<A> {
    pub fn clear(&mut self) {
        self.list.clear();
    }
    pub fn add(&mut self, r: R, a: A) {
        self.list.push((r, a));
    }
    pub fn at(&self, x: f32, y: f32) -> Option<A> {
        self.list.iter().rev().find(|(r, _)| r.has(x, y)).map(|(_, a)| a.clone())
    }
    pub fn rect_of(&self, f: impl Fn(&A) -> bool) -> Option<R> {
        self.list.iter().find(|(_, a)| f(a)).map(|(r, _)| *r)
    }
}

pub fn clock_text(clock24: bool, seconds: bool, date: bool) -> String {
    let t = local_time();
    let mut parts = vec![];
    if date {
        parts.push(format!("{} {} {}", WEEKDAYS[t.wDayOfWeek as usize % 7], MONTHS[(t.wMonth as usize + 11) % 12], t.wDay));
    }
    let (h, suffix) = if clock24 { (t.wHour as u32, "") } else { (((t.wHour as u32 + 11) % 12) + 1, if t.wHour < 12 { " AM" } else { " PM" }) };
    let hh = if clock24 { format!("{h:02}") } else { format!("{h}") };
    if seconds {
        parts.push(format!("{hh}:{:02}:{:02}{suffix}", t.wMinute, t.wSecond));
    } else {
        parts.push(format!("{hh}:{:02}{suffix}", t.wMinute));
    }
    parts.join(" ")
}

pub const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
pub const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
pub const MONTHS_LONG: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

pub fn local_time() -> windows::Win32::Foundation::SYSTEMTIME {
    unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }
}
