// The app: one UI thread that owns every window, a message loop that sleeps until there is
// something to do (input, a timer, an animation frame), and the glue between the shell
// pieces (menu bar, Dock, popups, Spotlight, Launchpad, widgets), the system and the
// live wallpaper running on its own thread.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};

use serde_json::{json, Value};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

mod assist;
#[cfg(test)]
mod whole;

use crate::gfx::Gpu;
use crate::settings::Settings;
use crate::sys::apps::{self, Apps, DockItem, IndexApp};
use crate::sys::icons::Icons;
use crate::sys::{airpods, audio, brightness, games, gear, ident, info, input, jump, session, tray, win};
use crate::ui::dock::{Dock, Mode as DockMode};
use crate::ui::launchpad::Launchpad;
use crate::ui::menubar::{self, MenuBar};
use crate::ui::popup::{Kind, Popup};
use crate::ui::spotlight::Spotlight;
use crate::ui::widgets::Widgets;
use crate::ui::{self, Ev, IconImages, Mon, Svgs};
use crate::util::{log_line, now};
use crate::wall::{self, Wallpaper};

// app messages (offset from WM_APP)
pub const M_BACKDROP: u32 = 1;
pub const M_ICONS: u32 = 2;
pub const M_BG: u32 = 3;
pub const M_WINKEY: u32 = 4;
pub const M_FOREGROUND: u32 = 5;
pub const M_QUIT: u32 = 6;
pub const M_TRAY: u32 = 7; // other programs' icons changed (sys::tray)
pub const M_ELSEWHERE: u32 = 8; // a window is on another virtual desktop now (sys::ident)
pub const M_FAILED: u32 = 9; // something could not be opened (sys::win)
pub const M_RENEW: u32 = 11; // start again in place (`--renew`)
const M_HOT: u32 = 12; // a key of ours together with the Windows key
const M_BRIGHT: u32 = 13; // the displays' brightness (sys::brightness)
const M_PODS: u32 = 14; // headphones (sys::airpods)
const M_LOCK: u32 = 15; // the lock screen's own (ui::lock)

/// Live system values the Control Center and widgets show.
#[derive(Default, Clone)]
pub struct Info {
    pub vol: Option<audio::Level>,
    pub mic: Option<audio::Level>,
    pub outs: Vec<audio::Device>,
    pub bt: Option<bool>,
    pub pods: Vec<airpods::Pods>,
    pub mons: Vec<info::Monitor>,
    pub media: Option<info::Media>,
    pub about: Option<info::About>,
    pub weather: Option<info::Weather>,
    pub cpu: f32,
    pub mem: (u64, u64),
    pub disk: Option<(u64, u64)>,
    pub uptime: u64,
    pub gear: Vec<gear::Gear>,      // what the devices say about their batteries
    pub batteries: Vec<gear::Gear>, // the same with the headphones, as the panels show it
    pub eq_linked: bool,            // the Chrome equalizer is connected
}

pub struct State {
    pub dark: bool,
    pub liquid_glass: bool,
    pub svgs: Svgs,
    pub fg_name: String,
    pub fg_finder: bool,
    pub clock: String,
    pub wifi: info::Wifi,
    pub online: bool,
    pub power: win::Power,
    pub show_battery: bool,
    pub dock: Vec<DockItem>,
    pub trash_full: bool,
    pub dock_size: f32,
    pub dock_mag: f32,
    pub dock_magnify: bool,
    pub dock_autohide: bool,
    pub user: String,
    pub widget_glass: bool,
    pub clock24: bool,
    pub info: Info,
    pub settings: Value,
    pub wall_kind: Option<u32>,
    /// the music as the wallpaper hears it (kept fresh while the Music panel shows)
    pub music: crate::wall::audio::Snap,
    /// the front app's window is made to fill the screen (Window menu)
    pub fg_fills: bool,
    /// other programs' icons for the menu bar
    pub extras: Vec<tray::Extra>,
    /// the keyboard language that is on ("HR"; "" = not shown), and the ones there are
    pub input: String,
    pub layouts: Vec<input::Layout>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Open(String),
    ToggleMenu { kind: String, x: i32, y: i32, right: bool, mon: usize },
    HoverMenu { kind: String, x: i32, y: i32, right: bool, mon: usize },
    DockClick(String),
    DockMenu { id: String, x: i32, y: i32 },
    WidgetMenu { name: String, x: i32, y: i32 },
    ClosePopup,
    Uri(String),
    Keys(String),
    WinOp(String),
    AppOp(String),
    Power(String),
    Confirm(String),
    Folder(String),
    Explorer(String),
    EmptyTrash,
    Quit,
    LaunchIndex(String),
    Set(String, Value),
    Pin(String),
    Unpin(String),
    QuitApp(String),
    ShowApp(String),
    Media(String),
    Volume(f32),
    Mute(bool),
    MicVolume(f32),
    MicMute(bool),
    AudioDevice(String),
    Bluetooth(bool),
    DarkMode(bool),
    Brightness(usize, u32),
    WallKind(Option<u32>),
    WallScene(String),
    /// Equalizer set-up steps: 1 copy chrome://extensions and open Chrome, 2 copy the
    /// extension's folder, 3 show the folder in Explorer.
    EqSetup(u8),
    ArrangeWidgets,
    NotesText(String),
    WeatherCity(String),
    Refresh,
    /// The pointer on another program's icon in the menu bar (key 0: it left them).
    Extra { key: u64, button: Option<u8>, down: bool, mon: usize },
    Layout(isize),
    ForceQuit(String),
    /// An entry of the menu a program has on its icon, and the program.
    Jump(jump::Entry, String),
    /// Another window of an app, or the app again.
    NewWindow(String),
    AsAdmin(String),
    /// Files dropped on an icon in the Dock.
    DropOn(String, Vec<String>),
    /// The icon that was dragged, and the row as it is now.
    DockOrder(String, Vec<String>),
}

/// Results of slow work done on a worker thread.
pub enum Bg {
    Index(Vec<IndexApp>),
    Wifi(info::Wifi, bool),
    Bt(Option<bool>),
    Media(Option<info::Media>),
    About(info::About),
    Weather(info::Weather),
    IdleMedia(Option<info::Media>),
    Batteries(Vec<gear::Gear>),
    Pins(Vec<(Value, apps::Mend)>),
    Bagley(Box<assist::Heard>),
    Done,
}

pub struct Worker {
    tx: Sender<Bg>,
    rx: Receiver<Bg>,
    notify: isize,
}
impl Worker {
    fn new(notify: HWND) -> Worker {
        let (tx, rx) = channel();
        Worker { tx, rx, notify: notify.0 as isize }
    }
    pub fn run(&self, f: impl FnOnce() -> Bg + Send + 'static) {
        let tx = self.tx.clone();
        let n = self.notify;
        let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            let r = f();
            let _ = tx.send(r);
            unsafe {
                let _ = PostMessageW(Some(HWND(n as *mut _)), WM_APP + M_BG, WPARAM(0), LPARAM(0));
            }
        });
    }
}

// ------------------------------------------------------------------ Win key hook
static mut HOOK: HHOOK = HHOOK(std::ptr::null_mut());
static mut HOOK_NOTIFY: isize = 0;
static HOOK_ON: AtomicBool = AtomicBool::new(false);
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static COMBO: AtomicBool = AtomicBool::new(false); // another key went down with it
/// Keys that do something here, a bit for each: with the Windows key (and Shift), with Ctrl
/// and the Windows key, and alone.
static HOT: [[AtomicU32; 8]; 3] = [const { [const { AtomicU32::new(0) }; 8] }; 3];
const WITH_WIN: usize = 0;
const WITH_CTRL: usize = 1;
const ALONE: usize = 2;
/// The one that is held, and when it was last heard of (ms): a key's repeats come quickly.
static HOT_DOWN: AtomicU32 = AtomicU32::new(0);
static HOT_TIME: AtomicU32 = AtomicU32::new(0);

/// A key let go where the hook cannot see it (the lock screen above all) must not count as
/// held afterwards: "1" typed after Win+L is a 1.
fn forget_keys() {
    WIN_DOWN.store(false, Relaxed);
    COMBO.store(false, Relaxed);
    HOT_DOWN.store(0, Relaxed);
}

/// Take these keys instead of Windows.
fn set_hot(how: usize, keys: &[u32]) {
    let mut v = [0u32; 8];
    for k in keys {
        v[(k >> 5) as usize & 7] |= 1 << (k & 31);
    }
    for (a, b) in HOT[how].iter().zip(v) {
        a.store(b, Relaxed);
    }
}
fn is_hot(how: usize, vk: u32) -> bool {
    vk < 256 && HOT[how][(vk >> 5) as usize].load(Relaxed) >> (vk & 31) & 1 != 0
}
/// One of them went down: tell the app. True: it is held, this is a repeat.
unsafe fn hot_down(k: &KBDLLHOOKSTRUCT, how: usize, shift: bool) -> bool {
    let again = HOT_DOWN.swap(k.vkCode, Relaxed) == k.vkCode;
    HOT_TIME.store(k.time, Relaxed);
    let how = shift as isize | (again as isize) << 1 | (how as isize) << 2;
    let _ = PostMessageW(Some(HWND(HOOK_NOTIFY as *mut _)), WM_APP + M_HOT, WPARAM(k.vkCode as usize), LPARAM(how));
    again
}

unsafe extern "system" fn kb_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let m = w.0 as u32;
        let down = m == WM_KEYDOWN || m == WM_SYSKEYDOWN;
        // behind the lock screen nothing else happens, whoever sends the key
        if ui::lock::swallow(k.vkCode, down, false, false, false, WIN_DOWN.load(Relaxed)) {
            return LRESULT(1);
        }
        let held = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
        // (the software of some keyboards sends the volume keys)
        if down && is_hot(ALONE, k.vkCode) && !held(VK_CONTROL) && !held(VK_MENU) && !held(VK_LWIN) && !held(VK_RWIN) {
            hot_down(k, ALONE, held(VK_SHIFT));
            return LRESULT(1);
        }
        if !down && is_hot(ALONE, k.vkCode) && HOT_DOWN.compare_exchange(k.vkCode, 0, Relaxed, Relaxed).is_ok() {
            return LRESULT(1);
        }
        if k.flags.0 & 0x10 == 0 {
            if k.vkCode == 0x5b || k.vkCode == 0x5c {
                if down {
                    // (its repeats say so again; the state from before this press does not)
                    if !WIN_DOWN.swap(true, Relaxed) || !(held(VK_LWIN) || held(VK_RWIN)) {
                        COMBO.store(false, Relaxed);
                    }
                } else {
                    let lone = WIN_DOWN.swap(false, Relaxed) && !COMBO.load(Relaxed) && HOOK_ON.load(Relaxed);
                    if lone {
                        keybd_event(0xE8, 0, KEYBD_EVENT_FLAGS(0), 0);
                        keybd_event(0xE8, 0, KEYEVENTF_KEYUP, 0);
                        keybd_event(k.vkCode as u8, 0, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY, 0);
                        let _ = PostMessageW(Some(HWND(HOOK_NOTIFY as *mut _)), WM_APP + M_WINKEY, WPARAM(0), LPARAM(0));
                        return LRESULT(1);
                    }
                }
            } else if down && WIN_DOWN.load(Relaxed) && !(held(VK_LWIN) || held(VK_RWIN)) {
                // it was let go over a window of an administrator's program
                WIN_DOWN.store(false, Relaxed);
            } else if down && WIN_DOWN.load(Relaxed) {
                COMBO.store(true, Relaxed);
                games::win_combo(k.vkCode);
                let how = if held(VK_CONTROL) { WITH_CTRL } else { WITH_WIN };
                if is_hot(how, k.vkCode) && !held(VK_MENU) {
                    if !hot_down(k, how, held(VK_SHIFT)) {
                        // or Windows takes its key for pressed alone, and opens Start
                        keybd_event(0xE8, 0, KEYBD_EVENT_FLAGS(0), 0);
                        keybd_event(0xE8, 0, KEYEVENTF_KEYUP, 0);
                    }
                    return LRESULT(1);
                }
            } else if HOT_DOWN.load(Relaxed) == k.vkCode && k.vkCode != 0 {
                // the Windows key was let go first: its repeats write nothing, and Windows
                // never saw it go down
                if !down {
                    HOT_DOWN.store(0, Relaxed);
                    return LRESULT(1);
                }
                if k.time.wrapping_sub(HOT_TIME.swap(k.time, Relaxed)) < 1100 {
                    return LRESULT(1);
                }
                HOT_DOWN.store(0, Relaxed);
            }
        }
    }
    CallNextHookEx(Some(HOOK), code, w, l)
}

fn start_hook(notify: HWND) {
    unsafe {
        HOOK_NOTIFY = notify.0 as isize;
    }
    let _ = std::thread::Builder::new().name("winkey".into()).stack_size(256 * 1024).spawn(|| unsafe {
        HOOK = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook), Some(GetModuleHandleW(None).unwrap_or_default().into()), 0).unwrap_or_default();
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {}
    });
}

unsafe extern "system" fn fg_hook(_: HWINEVENTHOOK, _: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
    ui::post(Ev::App(M_FOREGROUND, h.0 as usize, 0));
}

/// The idle screen (see App::check_idle).
#[derive(Default)]
struct Idle {
    on: bool,
    pending: bool,   // a media check is on its way
    not_before: f64, // a video was playing: try again later
    t_next: f64,
    since: u32, // idle_ms when it came up
}

/// Apps whose playing media is a video someone watches (a browser playing YouTube).
fn is_video_app(app: &str) -> bool {
    let a = app.to_ascii_lowercase();
    ["chrome", "msedge", "firefox", "opera", "brave", "vivaldi", "vlc", "mpv", "potplayer", "mpc-", "netflix", "disney", "primevideo", "zunevideo", "kodi", "plex", "stremio"].iter().any(|k| a.contains(k))
}

/// Whether the middle of window `w` is on display `m`.
fn on_display(w: &RECT, m: &RECT) -> bool {
    let (x, y) = ((w.left + w.right) / 2, (w.top + w.bottom) / 2);
    x >= m.left && x < m.right && y >= m.top && y < m.bottom
}

/// A refresh-rate switch or our own app bar changing the work area is not a new layout.
fn layout_changed(before: &[Mon], after: &[Mon]) -> bool {
    before.len() != after.len() || before.iter().zip(after).any(|(a, b)| {
        a.rc != b.rc || a.primary != b.primary || a.scale != b.scale
    })
}

/// A game can still have a frame or use the previous resolution during a mode
/// switch. Ordinary maximized windows with a title bar are not fullscreen.
fn screen_mode(window: &RECT, display: &RECT, game: bool, caption: bool) -> DockMode {
    let covers = window.left <= display.left && window.top <= display.top
        && window.right >= display.right && window.bottom >= display.bottom;
    if game && (on_display(window, display) || covers) {
        DockMode::Game
    } else if covers && !caption {
        DockMode::Fullscreen
    } else {
        DockMode::Desktop
    }
}

/// The displays an app runs full screen on, per display: `fs` it does and has the focus;
/// `away` the focus is elsewhere; `front` the full-screen window in front there (0 = none);
/// `held` the one that had the focus last, kept up to date here. Without this the menu bar
/// came back over a game as soon as you clicked something on the other display.
fn hold_fullscreen(fs: &[bool], away: &[bool], front: &[isize], fg: isize, held: &mut [isize]) -> Vec<bool> {
    (0..fs.len())
        .map(|i| {
            if fs[i] {
                held[i] = fg;
            } else if held[i] != front[i] {
                held[i] = 0; // minimized, closed, or something covers it
            }
            fs[i] || (away[i] && held[i] != 0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_taken_one_by_one() {
        let win = |k: u32| is_hot(WITH_WIN, k);
        set_hot(WITH_WIN, &[0x31, 0x70, 0xff]);
        assert!(win(0x31) && win(0x70) && win(0xff));
        assert!(!win(0x30) && !win(0x32) && !win(0x4c) && !win(0x100 + 0x31));
        // with Ctrl as well, or alone, they are other keys
        assert!(!is_hot(WITH_CTRL, 0x31) && !is_hot(ALONE, 0x31));
        set_hot(WITH_WIN, &[]);
        assert!(!win(0x31));
    }

    #[test]
    fn a_game_keeps_its_display() {
        let mut held = [0, 0];
        let mut step = |fs: [bool; 2], away: [bool; 2], front: [isize; 2], fg: isize| hold_fullscreen(&fs, &away, &front, fg, &mut held);
        // a full-screen window that never had the focus does not hide the menu bar
        assert_eq!(step([false, false], [true, false], [7, 0], 9), [false, false]);
        // the game (7) in front with the focus, then a click on the other display
        assert_eq!(step([true, false], [false, true], [0, 0], 7), [true, false]);
        assert_eq!(step([false, false], [true, false], [7, 0], 9), [true, false]);
        // the focus nowhere or on the desktop for a moment
        assert_eq!(step([false, false], [true, true], [7, 0], 0), [true, false]);
        // one of our panels over the game: the menu bar is there, and goes again after
        assert_eq!(step([false, false], [false, true], [7, 0], 5), [false, false]);
        assert_eq!(step([false, false], [true, false], [7, 0], 9), [true, false]);
        // the game minimized or closed: the menu bar is back, and stays
        assert_eq!(step([false, false], [true, false], [0, 0], 9), [false, false]);
        assert_eq!(step([false, false], [true, false], [7, 0], 9), [false, false]);
    }

    #[test]
    fn displays() {
        let m = [RECT { left: 0, top: 0, right: 2560, bottom: 1440 }, RECT { left: 2560, top: 0, right: 5120, bottom: 1440 }];
        // a maximized window hangs 8 px over the edge of the next display
        let w = RECT { left: 2552, top: -8, right: 5128, bottom: 1448 };
        assert!(!on_display(&w, &m[0]) && on_display(&w, &m[1]));
    }

    #[test]
    fn game_switching_resolution_only_protects_its_own_display() {
        let left = RECT { left: -2560, top: 0, right: 0, bottom: 1440 };
        let right = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
        let transition = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        assert_eq!(screen_mode(&transition, &right, true, true), DockMode::Game);
        assert_eq!(screen_mode(&transition, &left, true, true), DockMode::Desktop);
        assert_eq!(screen_mode(&transition, &right, false, false), DockMode::Desktop);
        assert_eq!(screen_mode(&left, &left, false, false), DockMode::Fullscreen);
        assert_eq!(screen_mode(&left, &left, false, true), DockMode::Desktop);
        assert_eq!(screen_mode(&left, &left, true, false), DockMode::Game);
    }

    #[test]
    fn display_broadcasts_do_not_rebuild_an_unchanged_layout() {
        let rc = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
        let m = Mon { rc, work: rc, primary: true, scale: 1.0 };
        let reserved = Mon { work: RECT { top: 28, ..rc }, ..m };
        assert!(!layout_changed(&[m], &[m]));
        assert!(!layout_changed(&[m], &[reserved]));
        assert!(layout_changed(&[m], &[Mon { scale: 1.25, ..m }]));
        assert!(layout_changed(&[m], &[Mon { rc: RECT { right: 1920, ..rc }, ..m }]));
        assert!(layout_changed(&[m], &[m, reserved]));
    }

    /// `cargo test --release live_fullscreen -- --ignored --nocapture`: only looks.
    #[test]
    #[ignore]
    fn live_fullscreen() {
        unsafe {
            let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let rcs: Vec<RECT> = ui::monitors().iter().map(|m| m.rc).collect();
        for (rc, h) in rcs.iter().zip(wall::fullscreen_windows(&rcs)) {
            println!("display at {},{}: full-screen window {h:X} {}", rc.left, rc.top, win::class_name(HWND(h as *mut _)));
        }
    }
}

// ------------------------------------------------------------------ the app
pub struct App {
    pub gpu: Gpu,
    pub st: State,
    settings: Settings,
    msg: HWND,
    apps: Apps,
    icons: Icons,
    imgs: IconImages,
    bars: Vec<MenuBar>,
    docks: Vec<Dock>, // one per display, the main one first
    popup: Popup,
    spot: Spotlight,
    pad: Launchpad,
    widgets: Widgets,
    banners: ui::banner::Banners,
    low_warned: Vec<String>,
    t_devbat: f64,
    t_eqlink: f64,
    eq_done_at: f64,
    wall: Option<Wallpaper>,
    wall_cfg: Option<wall::Config>,
    mons: Vec<Mon>,
    worker: Worker,
    bright: brightness::Brightness,
    hud: ui::hud::Hud,
    pods: airpods::Airpods,
    card: ui::airpods::PodsCard,
    bagley: ui::bagley::BagleyPanel,
    brain: Option<crate::bagley::brain::Brain>,
    /// what he said when a timer went off, until he is opened
    rang: Option<(crate::bagley::brain::Answer, f64)>,
    alarm_until: f64,
    /// a window to be put somewhere as soon as it is there (until when)
    place_next: Option<(crate::bagley::parse::App, crate::bagley::brain::Side, f64)>,
    lock: ui::lock::Lock,
    /// everything else is behind the lock screen
    covered: bool,
    waiting: Vec<ui::lock::Note>, // notifications that came meanwhile
    t_media: f64,
    /// the start-up screen, until the desktop is ready
    pub cover: Option<ui::boot::Cover>,
    warmed: bool,
    /// Windows' lock screen: what it shows, and when it gets what is on the desktop now
    picture: (String, f64),
    quit: bool,
    locked: bool,
    t_clock: f64,
    t_apps: f64,
    t_power: f64,
    t_net: f64,
    t_trash: f64,
    t_stats: f64,
    t_weather: f64,
    t_fullscreen: f64,
    t_index: f64,
    t_mem: f64,
    diag_noglass: bool,
    diag: String,
    t_diag: f64,
    t_pad: f64, // the Launchpad or Spotlight was up
    fps_at: (u64, f64),
    census0: Option<crate::selftest::Census>,
    census: Option<crate::selftest::Census>,
    t_backdrop_paint: f64,
    backdrop_dirty: bool,
    last_app: HWND,
    pending_keys: Option<(f64, String)>,
    cpu: info::Cpu,
    games: games::Games,
    fullscreen_mon: Vec<bool>,
    fullscreen_win: Vec<isize>, // the app that went full screen on each display (0 = none)
    tray_added: bool,
    taskbar_hidden: bool,
    icons_hidden: bool,
    idle: Idle,
    static_wall: Option<String>,
    layout_due: Option<f64>,
    game_dock: Option<games::GameDock>,
    gaming: bool,
    t_music: f64,
    tray: Option<tray::Tray>,
    tip: ui::tip::Tip,
    explorer: isize, // its taskbar window
    t_input: f64,
    /// how many times in a row this copy had to take over from one that lost the graphics
    pub restarts: u32,
    started: f64,
    t_health: f64,
    t_fit: f64,
    fitted: Vec<isize>, // windows moved out from under the menu bar
    wall_fails: (u32, f64),      // how often its thread ended by itself, and when it last started
    wall_retry: Option<f64>,
}

/// Wallpaper > Music: band gains, strength and punch (anything missing or odd is the default).
pub fn music_of(v: &Value) -> wall::Music {
    let mut m = wall::Music::default();
    if let Some(g) = v["gains"].as_array() {
        for (i, x) in g.iter().take(5).enumerate() {
            if let Some(x) = x.as_f64() {
                m.gains[i] = (x as f32).clamp(0.0, 2.0);
            }
        }
    }
    if let Some(x) = v["strength"].as_f64() {
        m.strength = (x as f32).clamp(0.0, 2.0);
    }
    if let Some(x) = v["punch"].as_f64() {
        m.punch = (x as f32).clamp(0.0, 1.0);
    }
    m
}

fn fps_of(v: &Value) -> u32 {
    match v {
        Value::Number(n) => n.as_u64().unwrap_or(60) as u32,
        Value::String(s) if s == "max" => 0,
        Value::String(s) => s.parse().unwrap_or(60),
        _ => 60,
    }
}

impl App {
    pub fn new() -> Result<App> {
        let gpu = Gpu::new()?;
        ui::register_class();
        unsafe {
            let _ = windows::Win32::System::Ole::OleInitialize(None); // drag and drop on the Dock
        }
        ui::drop::clean_up();
        let msg = ui::message_window();
        let settings = Settings::load();
        let mut pinned = settings.get("dock.pinned").clone();
        if !pinned.is_array() || pinned.as_array().map(|a| a.is_empty()).unwrap_or(true) {
            pinned = apps::default_pinned();
        }
        let st = State {
            dark: info::dark_mode(),
            liquid_glass: settings.get("appearance.liquidGlass").as_bool().unwrap_or(true),
            svgs: Svgs::load(),
            fg_name: "Finder".into(),
            fg_finder: true,
            clock: String::new(),
            wifi: info::Wifi::default(),
            online: true,
            power: win::power_status(),
            show_battery: true,
            dock: vec![],
            trash_full: false,
            dock_size: 52.0,
            dock_mag: 1.75,
            dock_magnify: true,
            dock_autohide: true,
            user: win::user_name(),
            widget_glass: true,
            clock24: false,
            info: Info::default(),
            settings: settings.data.clone(),
            wall_kind: None,
            music: Default::default(),
            fg_fills: false,
            extras: vec![],
            input: String::new(),
            layouts: vec![],
        };
        let mut s2 = settings;
        if s2.get("dock.pinned").is_null() {
            s2.set("dock.pinned", pinned);
        }
        let icons = Icons::new(msg);
        let worker = Worker::new(msg);
        let bright = brightness::Brightness::start(msg, WM_APP + M_BRIGHT);
        let pods = airpods::Airpods::start(msg, WM_APP + M_PODS, pods_opts(&s2));
        let popup = Popup::new(&gpu);
        let spot = Spotlight::new(&gpu);
        let pad = Launchpad::new(&gpu);
        let widgets = Widgets::new();
        let banners = ui::banner::Banners::new(&gpu);
        let tip = ui::tip::Tip::new(&gpu);
        let mut app = App {
            gpu,
            st,
            settings: s2,
            msg,
            apps: Apps::new(),
            icons,
            imgs: IconImages::new(),
            bars: vec![],
            docks: vec![],
            popup,
            spot,
            pad,
            widgets,
            banners,
            low_warned: vec![],
            t_devbat: now() + 30.0,
            t_eqlink: 0.0,
            eq_done_at: 0.0,
            wall: None,
            wall_cfg: None,
            mons: vec![],
            worker,
            bright,
            hud: ui::hud::Hud::new(),
            pods,
            card: ui::airpods::PodsCard::new(),
            bagley: ui::bagley::BagleyPanel::new(),
            brain: None,
            rang: None,
            alarm_until: 0.0,
            place_next: None,
            lock: ui::lock::Lock::new(msg, M_LOCK),
            covered: false,
            waiting: vec![],
            t_media: 0.0,
            cover: None,
            warmed: false,
            picture: (String::new(), 0.0),
            quit: false,
            locked: false,
            t_clock: 0.0,
            t_apps: 0.0,
            t_power: 0.0,
            t_net: 0.0,
            t_trash: 0.0,
            t_stats: 0.0,
            t_weather: 0.0,
            t_fullscreen: 0.0,
            t_index: 0.0,
            t_mem: now() + 60.0,
            diag_noglass: false,
            diag: String::new(),
            t_diag: 0.0,
            t_pad: 0.0,
            fps_at: (0, 0.0),
            census0: None,
            census: None,
            t_backdrop_paint: 0.0,
            backdrop_dirty: false,
            last_app: HWND::default(),
            pending_keys: None,
            cpu: info::Cpu::new(),
            games: Default::default(),
            fullscreen_mon: vec![],
            fullscreen_win: vec![],
            tray_added: false,
            taskbar_hidden: false,
            icons_hidden: false,
            idle: Idle::default(),
            static_wall: None,
            layout_due: None,
            game_dock: None,
            gaming: false,
            t_music: 0.0,
            tray: None,
            tip,
            explorer: tray::explorer().map(|h| h.0 as isize).unwrap_or(0),
            t_input: 0.0,
            restarts: 0,
            started: now(),
            t_health: 0.0,
            t_fit: 0.0,
            fitted: vec![],
            wall_fails: (0, 0.0),
            wall_retry: None,
        };
        app.apply_settings(true);
        app.layout();
        unsafe {
            let _ = WTSRegisterSessionNotification(msg, NOTIFY_FOR_THIS_SESSION);
            SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(fg_hook), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        }
        start_hook(msg);
        ident::start(msg, M_ELSEWHERE);
        win::on_failure(msg, M_FAILED);
        unsafe {
            let _ = RegisterShellHookWindow(msg);
        }
        std::thread::spawn(crate::eqhost::register);
        crate::notify::spawn();
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(20));
            crate::wall::scenes::warm_cache();
        });
        app.add_tray();
        app.sync_tray();
        app.load_index();
        app.update_fg(unsafe { GetForegroundWindow() });
        app.refresh_net();
        app.t_trash = now() + 1.5;
        if !cfg!(test) {
            session::guard::start();
        }
        Ok(app)
    }

    fn pinned(&self) -> Vec<Value> {
        self.settings.get("dock.pinned").as_array().cloned().unwrap_or_default()
    }

    fn load_index(&mut self) {
        self.t_index = now();
        self.worker.run(|| Bg::Index(apps::read_index()));
    }

    fn refresh_net(&mut self) {
        self.worker.run(|| {
            let w = info::wifi();
            let mut flags = windows::Win32::Networking::WinInet::INTERNET_CONNECTION(0);
            let online = w.connected || unsafe { windows::Win32::Networking::WinInet::InternetGetConnectedState(&mut flags, None).is_ok() };
            Bg::Wifi(w, online)
        });
    }

    // ---------------------------------------------------------------- settings
    fn apply_settings(&mut self, first: bool) {
        let s = &self.settings;
        self.st.settings = s.data.clone();
        self.st.liquid_glass = s.get("appearance.liquidGlass").as_bool().unwrap_or(true);
        self.st.widget_glass = s.str("appearance.widgetStyle") != "classic";
        self.st.dock_size = s.f("dock.size", 52.0) as f32;
        self.st.dock_mag = s.f("dock.magnifyScale", 1.75) as f32;
        self.st.dock_magnify = s.get("dock.magnify").as_bool().unwrap_or(true);
        self.st.dock_autohide = s.get("dock.autohide").as_bool().unwrap_or(true);
        self.st.show_battery = s.get("menubar.showBattery").as_bool().unwrap_or(true);
        self.st.clock24 = s.bool("menubar.clock24");
        self.games.keep = s.get("games.keep").as_bool().unwrap_or(true);
        self.games.list = s.get("games.fill").as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_lowercase())).collect()).unwrap_or_default();
        self.st.wall_kind = s.get("wallpaper.fluxKind").as_u64().map(|k| k as u32);
        HOOK_ON.store(s.get("startMenu.winKey").as_bool().unwrap_or(true), Relaxed);
        self.sync_hot();
        let on = s.get("wallpaper.on").as_bool().unwrap_or(true);
        let scene = s.str("wallpaper.scene");
        let scene = if wall::known_scene(&scene) { scene } else { "flux".to_string() };
        let cfg = wall::Config { scene, quality: s.str("wallpaper.quality"), fps: fps_of(s.get("wallpaper.fps")), audio: s.get("wallpaper.audio").as_bool().unwrap_or(true), mouse: s.bool("wallpaper.mouse"), kind: self.st.wall_kind, music: music_of(s.get("wallpaper.music")) };
        let hide = s.get("hideTaskbar").as_bool().unwrap_or(true);
        let login = s.bool("openAtLogin");
        self.update_dock_model();
        for d in &mut self.docks {
            d.configure(&self.st);
        }
        // wallpaper
        if on {
            match &self.wall {
                None => {
                    let w = Wallpaper::start(cfg.clone(), self.msg);
                    w.send(wall::Cmd::Gaming(self.gaming));
                    self.wall = Some(w);
                    self.static_wall = None;
                }
                Some(w) => {
                    if self.wall_cfg.as_ref() != Some(&cfg) {
                        w.send(wall::Cmd::Config(cfg.clone()));
                    }
                }
            }
            self.wall_cfg = Some(cfg);
        } else if let Some(w) = self.wall.take() {
            w.stop();
            self.wall_cfg = None;
            self.load_static_backdrop();
        } else if first {
            self.load_static_backdrop();
        }
        // taskbar
        if hide != self.taskbar_hidden || first {
            self.set_taskbar_hidden(hide);
        }
        // desktop icons
        let hide_icons = self.settings.bool("desktop.hideIcons");
        if hide_icons != self.icons_hidden || first {
            self.icons_hidden = hide_icons;
            win::desktop_icons_show(!hide_icons);
        }
        // login item
        set_login_item(login);
        session::start_at_login(login); // (Windows holds the entry above back for a minute)
        self.pods.set(pods_opts(&self.settings));
        self.st.clock = ui::clock_text(self.st.clock24, self.settings.bool("menubar.seconds"), self.settings.get("menubar.showDate").as_bool().unwrap_or(true));
        self.widgets.configure(&self.gpu, &self.st, &self.mons);
        for b in &mut self.bars {
            b.win.dirty = true;
        }
        self.popup.win.dirty = true;
    }

    fn set(&mut self, path: &str, v: Value) {
        self.settings.set(path, v);
        let relayout = path.starts_with("menubar.") || path.starts_with("dock.size") || path == "dock.allDisplays";
        self.apply_settings(false);
        if relayout {
            self.layout();
        }
    }

    fn set_taskbar_hidden(&mut self, hide: bool) {
        self.taskbar_hidden = hide;
        if hide {
            if !self.settings.bool("_taskbar.hiddenByUs") {
                let orig = win::taskbar_get_state();
                self.settings.set("_taskbar", json!({ "hiddenByUs": true, "originalState": orig }));
                self.settings.save_now();
            }
            win::TASKBAR_ORIGINAL.store(self.settings.f("_taskbar.originalState", 2.0) as u32, std::sync::atomic::Ordering::Relaxed);
            win::taskbar_set_state(1);
            win::taskbar_show(false);
            win::taskbar_keep_hidden(true);
        } else if self.settings.bool("_taskbar.hiddenByUs") {
            win::taskbar_keep_hidden(false);
            let orig = self.settings.f("_taskbar.originalState", 2.0) as u32;
            win::taskbar_set_state(orig);
            win::taskbar_show(true);
            self.settings.set("_taskbar", json!({ "hiddenByUs": false, "originalState": orig }));
            self.settings.save_now();
        } else {
            win::taskbar_keep_hidden(false);
            win::taskbar_show(true);
        }
    }

    /// The Windows wallpaper as the backdrop of the glass when the live one is off.
    fn load_static_backdrop(&mut self) {
        let path = info::reg_string(windows::Win32::System::Registry::HKEY_CURRENT_USER, "Control Panel\\Desktop", "WallPaper").unwrap_or_default();
        if self.static_wall.as_deref() == Some(path.as_str()) {
            return;
        }
        self.static_wall = Some(path.clone());
        let (vx, vy, vw, vh) = wall::virtual_rect();
        if let Some((w, h, px)) = load_pixels(&self.gpu, &path, 480) {
            // the Windows wallpaper is "fill" per display: stretch over the primary one
            let m = self.mons.first().copied();
            let (ox, oy, sw, sh) = match m {
                Some(m) => (m.rc.left as f32, m.rc.top as f32, (m.rc.right - m.rc.left) as f32, (m.rc.bottom - m.rc.top) as f32),
                None => (vx as f32, vy as f32, vw as f32, vh as f32),
            };
            self.gpu.set_backdrop(w, h, &px, (ox, oy), (sw, sh));
        }
    }

    // ---------------------------------------------------------------- layout
    fn layout(&mut self) {
        self.layout_monitors(ui::monitors());
    }

    fn layout_monitors(&mut self, monitors: Vec<Mon>) {
        if monitors.is_empty() {
            return;
        }
        self.mons = monitors;
        self.bright.refresh();
        let all = self.settings.bool("menubar.allDisplays");
        let want = if all { self.mons.len() } else { 1 };
        while self.bars.len() > want {
            let b = self.bars.pop().unwrap();
            win::appbar_remove(b.win.hwnd);
            unsafe {
                let _ = DestroyWindow(b.win.hwnd);
            }
        }
        while self.bars.len() < want {
            self.bars.push(MenuBar::new(&self.gpu));
        }
        let reserve = self.settings.get("menubar.reserve").as_bool().unwrap_or(true);
        self.fullscreen_win.resize(self.mons.len(), 0);
        for (i, b) in self.bars.iter_mut().enumerate() {
            let m = self.mons[i];
            b.mon = i;
            b.place(&self.gpu, &m);
            if reserve {
                let h = (menubar::H * m.scale).round() as i32;
                win::appbar_set(b.win.hwnd, RECT { left: m.rc.left, top: m.rc.top, right: m.rc.right, bottom: m.rc.top + h });
            } else {
                win::appbar_remove(b.win.hwnd);
            }
        }
        // a Dock on every display (each reveals at the bottom of its own display)
        let want = if self.settings.get("dock.allDisplays").as_bool().unwrap_or(true) { self.mons.len() } else { 1 };
        while self.docks.len() > want {
            let d = self.docks.pop().unwrap();
            ui::drop::revoke(d.win.hwnd);
            unsafe {
                let _ = DestroyWindow(d.win.hwnd);
            }
        }
        while self.docks.len() < want {
            let mut d = Dock::new(&self.gpu);
            ui::drop::register(d.win.hwnd);
            d.configure(&self.st);
            self.docks.push(d);
        }
        for (i, d) in self.docks.iter_mut().enumerate() {
            d.place(&self.gpu, &self.mons[i]);
        }
        self.widgets.configure(&self.gpu, &self.st, &self.mons);
        // Never show a bar unconditionally during a game mode switch.
        self.check_fullscreen();
    }

    // ---------------------------------------------------------------- tray
    fn add_tray(&mut self) {
        unsafe {
            let mut nid = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.msg, uID: 1, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP, uCallbackMessage: ui::WM_TRAY, ..Default::default() };
            // (the exe's own icon: number 1, see build.rs)
            let (exe, sz) = (GetModuleHandleW(None).unwrap_or_default(), GetSystemMetrics(SM_CXSMICON));
            nid.hIcon = LoadImageW(Some(exe.into()), PCWSTR(1 as *const u16), IMAGE_ICON, sz, sz, LR_DEFAULTCOLOR).map(|h| HICON(h.0)).or_else(|_| LoadIconW(None, IDI_APPLICATION)).unwrap_or_default();
            let tip: Vec<u16> = "Mac Desktop".encode_utf16().collect();
            nid.szTip[..tip.len()].copy_from_slice(&tip);
            self.tray_added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
        }
    }
    fn remove_tray(&mut self) {
        if self.tray_added {
            unsafe {
                let nid = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.msg, uID: 1, ..Default::default() };
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.tray_added = false;
        }
    }

    // ---------------------------------------------------------------- the loop
    pub fn run(&mut self) {
        while !self.quit {
            self.turn();
        }
        self.shutdown();
    }

    /// Once around: wait for something to do, and do it.
    fn turn(&mut self) {
        let mut msg = MSG::default();
        let busy = self.animating();
        let timeout = if busy { 0 } else { self.next_timeout() };
        unsafe {
            if timeout > 0 {
                MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    self.quit = true;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        for e in ui::take_events() {
            self.event(e);
        }
        self.tick();
        let painted = self.paint();
        if painted && self.animating() {
            unsafe {
                let _ = DwmFlush();
            }
        }
    }

    fn animating(&self) -> bool {
        self.docks.iter().any(|d| d.animating()) || self.popup.animating() || self.spot.animating() || self.pad.animating() || self.widgets.animating() || self.banners.animating() || self.hud.animating() || self.card.animating() || self.bagley.animating() || self.lock.animating()
    }

    fn next_timeout(&self) -> u32 {
        if let Some(ms) = self.lock.wait() {
            return ms;
        }
        // the pointer is polled for the Dock (reveal at the screen edge, hover)
        let (cx, cy) = win::cursor();
        let near = self.mons.iter().zip(&self.docks).any(|(m, d)| {
            !d.blocked() && cy > m.rc.bottom - 260 && cy < m.rc.bottom && cx >= m.rc.left && cx < m.rc.right
        });
        if near || self.docks.iter().any(|d| d.menu_open) {
            16
        } else if self.game_dock.is_some() {
            16
        } else if self.popup.is_open() && matches!(self.popup.kind, Some(Kind::Music)) {
            33 // the Music panel's live spectrum
        } else if self.tip.waiting() {
            50
        } else {
            100
        }
    }

    fn shutdown(&mut self) {
        session::guard::goodbye();
        self.tray = None;
        self.settings.save_now();
        if let Some(w) = self.wall.take() {
            w.stop();
        }
        win::appbar_remove_all();
        win::taskbar_keep_hidden(false);
        if self.icons_hidden {
            win::desktop_icons_show(true);
        }
        if self.taskbar_hidden {
            let orig = self.settings.f("_taskbar.originalState", 2.0) as u32;
            win::taskbar_set_state(orig);
            win::taskbar_show(true);
            self.settings.set("_taskbar", json!({ "hiddenByUs": false, "originalState": orig }));
            self.settings.save_now();
        }
        self.remove_tray();
        log_line("quit");
    }

    /// Another copy of the program takes over, and this one ends: after a graphics driver
    /// reset nothing here can be drawn any more. The taskbar stays hidden in between; the
    /// new copy finds in the settings how to put it back.
    fn take_over(&mut self, why: &str) {
        let n = if now() - self.started > 600.0 { 1 } else { self.restarts + 1 };
        log_line(&format!("starting again: {why} ({n} in a row)"));
        self.settings.save_now();
        self.tray = None;
        win::appbar_remove_all();
        self.remove_tray();
        if session::guard::restart(&n.to_string()) {
            // (not by way of the wallpaper's thread: it may be stuck in the driver)
            unsafe {
                let _ = TerminateProcess(GetCurrentProcess(), 0);
            }
        }
        // too often, or it cannot be started: end properly, with the taskbar back
        self.quit = true;
    }

    /// The wallpaper's thread ended by itself: start it again, less and less often when that
    /// does not help.
    fn check_wall(&mut self, t: f64) {
        if !self.wall.as_ref().is_some_and(|w| w.dead()) {
            return;
        }
        match self.wall_retry {
            None => {
                let n = if t - self.wall_fails.1 < 120.0 { self.wall_fails.0 + 1 } else { 1 };
                self.wall_fails.0 = n;
                self.wall_retry = Some(t + [2.0, 10.0, 60.0, 600.0][(n as usize - 1).min(3)]);
            }
            Some(due) if t >= due => {
                log_line("the wallpaper starts again");
                self.wall_retry = None;
                self.wall_fails.1 = t;
                if let Some(w) = self.wall.take() {
                    w.stop();
                }
                self.wall_cfg = None;
                self.apply_settings(false);
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------------- events
    fn event(&mut self, e: Ev) {
        if self.lock.event(&e) {
            return;
        }
        let mut acts = vec![];
        match &e {
            Ev::App(M_BACKDROP, ..) => {
                if let Some(w) = &self.wall {
                    let b = w.shared.backdrop.lock().unwrap().take();
                    if let Some(b) = b {
                        self.gpu.set_backdrop(b.w, b.h, &b.px, (b.rect.0 as f32, b.rect.1 as f32), (b.rect.2 as f32, b.rect.3 as f32));
                        self.backdrop_dirty = true;
                    }
                }
                return;
            }
            Ev::App(M_ICONS, ..) => {
                let done = self.icons.take_done();
                if !done.is_empty() {
                    for s in &done {
                        self.imgs.forget(s);
                    }
                    for d in &mut self.docks {
                        d.win.dirty = true;
                    }
                    self.pad.win.dirty = true;
                    self.spot.win.dirty = true;
                    self.popup.win.dirty = true;
                }
                return;
            }
            Ev::App(M_BG, ..) => {
                while let Ok(r) = self.worker.rx.try_recv() {
                    self.bg_result(r);
                }
                return;
            }
            Ev::App(M_QUIT, ..) => {
                self.quit = true;
                return;
            }
            Ev::App(M_WINKEY, ..) => {
                if self.game_key() {
                    return;
                }
                acts.push(Act::Open("launchpad".into()));
            }
            Ev::App(M_HOT, vk, how) => {
                self.hot_key(*vk as u32, *how as usize >> 2, how & 1 != 0, how & 2 != 0, &mut acts);
            }
            Ev::App(M_PODS, ..) => {
                self.headphones();
                return;
            }
            Ev::App(M_BRIGHT, ..) => {
                let n = self.st.info.mons.len();
                self.st.info.mons = self.bright.displays();
                if matches!(self.popup.kind, Some(Kind::Control)) {
                    if self.st.info.mons.len() != n {
                        self.popup.relayout(&self.gpu, &self.st);
                    }
                    self.popup.win.dirty = true;
                }
                return;
            }
            Ev::App(M_RENEW, ..) => {
                self.take_over("asked to");
                return;
            }
            Ev::App(M_TRAY, ..) => {
                self.refresh_extras();
                return;
            }
            Ev::App(M_ELSEWHERE, ..) => {
                self.t_apps = 0.0;
                return;
            }
            Ev::App(M_FAILED, ..) => {
                for (what, code) in win::take_failures() {
                    let name = what.rsplit('\\').next().unwrap_or(&what).to_string();
                    log_line(&format!("could not open {name}: error {code}"));
                    let why = if code == 5 { "Windows does not allow it." } else { "It may have been moved or removed." };
                    self.banner("Mac Desktop", "", &format!("\u{201c}{name}\u{201d} can't be opened"), why);
                }
                return;
            }
            Ev::Shell(what, h) => {
                match *what {
                    // a window came, went or was replaced
                    1 | 2 | 13 => self.t_apps = self.t_apps.min(now() + 0.15),
                    // it flashes in the taskbar
                    0x8006 if !win::is_foreground(HWND(*h as *mut _)) => {
                        if self.apps.calls.insert(*h) {
                            self.update_dock_model();
                        }
                    }
                    _ => {}
                }
                return;
            }
            Ev::App(M_FOREGROUND, h, _) => {
                self.t_fit = self.t_fit.min(now() + 0.35);
                self.update_fg(HWND(*h as *mut _));
                self.t_apps = self.t_apps.min(now() + 0.3);
                // a full-screen app that just came up: hide the menu bar now, not in a second
                self.check_fullscreen();
                self.t_fullscreen = now() + 0.3;
                return;
            }
            Ev::Display | Ev::Dpi(..) => {
                // All top-level windows receive the same broadcast. Let Windows finish
                // the mode switch, then compare the actual layout once.
                self.layout_due = Some(now() + 0.12);
                return;
            }
            Ev::Setting => {
                let d = info::dark_mode();
                if d != self.st.dark {
                    self.st.dark = d;
                    self.dirty_all();
                }
                if self.wall.is_none() {
                    self.load_static_backdrop();
                    self.dirty_all();
                }
                return;
            }
            Ev::Key(h, key, true) if self.game_dock.is_some_and(|s| s.dock == *h) && win::is_foreground(*h) => {
                match *key {
                    0x1b => self.finish_game_dock(false), // Escape
                    0x28 => self.finish_game_dock(true),  // Down
                    _ => {}
                }
                return;
            }
            Ev::Session(code) => {
                if self.lock.is_up() || self.mac_lock() {
                    self.lock.session(*code as u32);
                }
                // 7 lock, 8 unlock
                if *code == 7 || *code == 8 {
                    forget_keys();
                    self.locked = *code == 7;
                    if let Some(w) = &self.wall {
                        w.send(wall::Cmd::Locked(self.locked));
                    }
                }
                return;
            }
            Ev::TaskbarCreated => {
                // (our own call to the programs with icons, see sys::tray)
                let e = tray::explorer().map(|h| h.0 as isize).unwrap_or(0);
                if tray::calling() || (e != 0 && e == self.explorer) {
                    return;
                }
                self.explorer = e;
                if let Some(t) = &self.tray {
                    t.explorer_restarted();
                }
                // Explorer restarted: our app bars, the tray icon and the hidden taskbar are gone
                win::appbar_remove_all();
                self.tray_added = false;
                self.add_tray();
                self.layout();
                if self.taskbar_hidden {
                    win::taskbar_set_state(1);
                    win::taskbar_show(false);
                    win::taskbar_keep_hidden(true); // the new Explorer process
                }
                if self.icons_hidden {
                    win::desktop_icons_show(false);
                }
                self.widgets.restack();
                return;
            }
            Ev::Tray(m) => {
                if *m == WM_RBUTTONUP || *m == WM_LBUTTONUP {
                    let (x, y) = win::cursor();
                    self.popup.open(&self.gpu, &self.st, Kind::Menu("tray".into()), x, y, true, true);
                }
                return;
            }
            Ev::Power => {
                self.st.power = win::power_status();
                self.bright.refresh(); // (a laptop dims on battery; after sleep all may differ)
                self.dirty_bars();
                return;
            }
            Ev::Copy(text) => {
                // the equalizer extension's popup changed something (through eqhost)
                if let Ok(v) = serde_json::from_str::<Value>(text) {
                    // a Windows notification (from notify.rs): a Mac banner
                    if v["notify"].is_object() {
                        let n = &v["notify"];
                        let s = |k: &str| n[k].as_str().unwrap_or("").to_string();
                        self.banner(&s("app"), &s("id"), &s("title"), &s("body"));
                        return;
                    }
                    if v["eq"].is_object() {
                        self.set("eq", v["eq"].clone());
                        if matches!(self.popup.kind, Some(Kind::Control)) {
                            self.popup.win.dirty = true;
                        }
                    }
                }
                return;
            }
            _ => {}
        }
        // A deactivation that is already over: the window was hidden and shown again before
        // this got here (one popup giving way to another, like Control Center opening
        // Settings or Wallpaper). Acting on it would close the window that just opened.
        if let Ev::Active(h, false) = &e {
            if win::is_foreground(*h) {
                return;
            }
        }
        let h = match &e {
            Ev::Move(h, ..) | Ev::Down(h, ..) | Ev::Up(h, ..) | Ev::Middle(h, ..) | Ev::Wheel(h, ..) | Ev::Leave(h) | Ev::Key(h, ..) | Ev::Char(h, ..) | Ev::Active(h, ..) | Ev::Lost(h) | Ev::Drag(h, ..) | Ev::DragLeave(h) | Ev::Drop(h, ..) => Some(*h),
            _ => None,
        };
        if let Some(h) = h {
            if let Some(b) = self.bars.iter_mut().find(|b| b.win.hwnd == h) {
                b.event(&e, &mut acts);
            } else if let Some(d) = self.docks.iter_mut().find(|d| d.win.hwnd == h) {
                d.event(&e, &mut acts);
                if let Ev::Move(_, ..) = e {
                    let (cx, cy) = win::cursor();
                    d.pointer(cx, cy, &mut acts);
                }
            } else if h == self.popup.win.hwnd {
                self.popup.event(&self.gpu, &self.st, &e, &mut acts);
            } else if h == self.spot.win.hwnd {
                self.spot.event(&e, &self.apps, &mut acts);
            } else if h == self.pad.win.hwnd {
                self.pad.event(&e, &self.apps, &mut acts);
            } else if h == self.banners.win.hwnd {
                if let Some(id) = self.banners.event(&e, now()) {
                    self.open_from(&id);
                }
            } else if self.bagley.is(h) {
                self.bagley_event(&e);
            } else if self.card.is(h) {
                if let Some(ui::airpods::CardAct::Connect(id)) = self.card.event(&e, now()) {
                    self.pods.connect(id, true);
                }
            } else if self.widgets.owns(h) {
                self.widgets.event(&self.gpu, &e, &self.mons, &mut acts);
            }
        }
        for a in acts {
            self.act(a);
        }
    }

    fn bg_result(&mut self, r: Bg) {
        match r {
            Bg::Index(idx) => {
                log_line(&format!("app index: {} apps", idx.len()));
                // pins whose program moved with an update, or is gone
                let (pins, index) = (self.pinned(), idx.clone());
                self.worker.run(move || {
                    Bg::Pins(pins.into_iter().map(|p| { let m = apps::mend(&p, &index, &apps::known_id); (p, m) }).collect())
                });
                self.apps.set_index(idx);
                self.apps.poll_running();
                self.update_dock_model();
                self.pad.set_apps(&self.apps);
            }
            Bg::Wifi(w, online) => {
                if w != self.st.wifi || online != self.st.online {
                    self.st.wifi = w;
                    self.st.online = online;
                    self.dirty_bars();
                    self.popup.win.dirty = true;
                }
            }
            Bg::Bt(b) => {
                self.st.info.bt = b;
                self.popup.win.dirty = true;
            }
            Bg::Batteries(b) => {
                // a device running low: a banner, once until it has been charged again (the
                // headphones have a warning of their own)
                let tell = self.settings.get("batteries.low").as_bool().unwrap_or(true);
                for g in &b {
                    let low = !g.charging && (g.pct.is_some_and(|p| p <= 15) || matches!(g.step, Some("Low" | "Empty")));
                    let full = g.charging || g.pct.is_some_and(|p| p >= 30) || matches!(g.step, Some("Medium" | "Full"));
                    let warned = self.low_warned.contains(&g.name);
                    if low && !warned && tell && !self.st.info.pods.iter().any(|p| gear::same(&p.name, &g.name)) {
                        self.low_warned.push(g.name.clone());
                        let left = g.pct.map_or_else(|| "Almost empty".to_string(), |p| format!("{p}% left"));
                        self.banner("Bluetooth", "", &format!("{} battery low", g.name), &format!("{left}. Charge it soon."));
                    } else if full && warned {
                        self.low_warned.retain(|n| *n != g.name);
                    }
                }
                self.st.info.gear = b;
                self.batteries();
            }
            Bg::Media(m) => {
                if m != self.st.info.media {
                    self.st.info.media = m;
                    self.popup.relayout(&self.gpu, &self.st);
                }
            }
            Bg::Bagley(h) => self.bagley_heard(*h),
            Bg::About(a) => {
                self.st.info.about = Some(a);
                self.popup.relayout(&self.gpu, &self.st);
            }
            Bg::IdleMedia(m) => {
                self.idle.pending = false;
                // a video playing in a window keeps the idle screen away (music does not)
                let video = m.map(|m| m.playing && is_video_app(&m.app)).unwrap_or(false);
                if video {
                    self.idle.not_before = now() + 60.0;
                } else if !self.idle.on && self.idle_due() {
                    self.set_idle(true);
                }
            }
            Bg::Weather(w) => {
                self.st.info.weather = Some(w);
                self.widgets.dirty("weather");
            }
            Bg::Pins(found) => {
                let mut pins = self.pinned();
                let (mut missing, mut fixed) = (std::collections::HashSet::new(), false);
                for (old, m) in found {
                    let Some(p) = pins.iter_mut().find(|p| **p == old) else { continue };
                    let id = old["id"].as_str().unwrap_or("").to_string();
                    match m {
                        apps::Mend::Fine => {}
                        apps::Mend::Fixed(new) => {
                            log_line(&format!("Dock: {id} moved, its shortcut follows"));
                            *p = new;
                            fixed = true;
                        }
                        apps::Mend::Missing => {
                            missing.insert(id);
                        }
                    }
                }
                self.apps.missing = missing;
                if fixed {
                    self.set("dock.pinned", Value::Array(pins));
                }
                self.update_dock_model();
            }
            Bg::Done => {}
        }
    }

    fn update_dock_model(&mut self) {
        let pinned = self.pinned();
        let items = self.apps.dock_model(&pinned);
        self.st.trash_full = self.apps.trash_full;
        let calls: Vec<String> = items.iter().filter(|i| i.calls && !self.st.dock.iter().any(|o| o.id == i.id && o.calls)).map(|i| i.id.clone()).collect();
        if items != self.st.dock {
            self.st.dock = items;
        }
        for d in &mut self.docks {
            d.configure(&self.st);
        }
        if let Some(d) = self.docks.first_mut() {
            for id in calls {
                d.call(&id);
            }
        }
    }

    /// Stand in for the taskbar's corner: other programs' icons come to the menu bar, what
    /// they show on their taskbar buttons to the Dock (menubar.extras).
    fn sync_tray(&mut self) {
        let on = self.settings.get("menubar.extras").as_bool().unwrap_or(true);
        if on && self.tray.is_none() {
            self.tray = Some(tray::Tray::start(self.msg, M_TRAY));
        } else if !on && self.tray.take().is_some() {
            self.st.extras.clear();
            self.apps.tasks.clear();
            self.tip.hide();
            self.update_dock_model();
            self.dirty_bars();
        }
    }

    fn refresh_extras(&mut self) {
        let Some(t) = &self.tray else { return };
        self.st.extras = t.extras();
        self.apps.tasks = t.tasks();
        self.update_dock_model();
        self.dirty_bars();
    }

    /// The keyboard language of the app in front.
    fn check_input(&mut self) {
        let fg = unsafe { GetForegroundWindow() };
        let on = self.settings.get("menubar.input").as_bool().unwrap_or(true) && self.st.layouts.len() > 1;
        let short = if on {
            if self.ours(fg) {
                return;
            }
            let id = input::current(fg);
            let l = &self.st.layouts;
            match l.iter().find(|x| x.id == id).or_else(|| l.iter().find(|x| x.id as u16 == id as u16)) {
                Some(x) => x.short.clone(),
                None => return,
            }
        } else {
            String::new()
        };
        if short != self.st.input {
            self.st.input = short;
            self.dirty_bars();
        }
    }

    /// The app a notification is from: its window, or the app itself.
    fn open_from(&mut self, id: &str) {
        if id == "bagley" {
            self.toggle_bagley();
            return;
        }
        if let Some(h) = self.apps.window_for_id(id) {
            win::focus(h);
        } else if self.apps.find_index(id).is_some() {
            win::launch_appid(id);
        }
    }

    fn ours(&self, h: HWND) -> bool {
        if h.is_invalid() {
            return true;
        }
        let pid = win::pid_of(h);
        pid == std::process::id()
    }

    fn update_fg(&mut self, h: HWND) {
        if self.ours(h) {
            return;
        }
        // whoever called for attention has it now
        let mut seen: Vec<isize> = self.apps.windows_with(h).iter().map(|w| w.hwnd.0 as isize).collect();
        seen.push(h.0 as isize);
        let n = self.apps.calls.len();
        self.apps.calls.retain(|c| !seen.contains(c));
        if self.apps.calls.len() != n {
            self.update_dock_model();
        }
        let cls = win::class_name(h);
        let (name, finder) = if matches!(cls.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "" | "MacDesktopWallpaper") {
            ("Finder".to_string(), true)
        } else {
            let w = win::describe(h);
            if w.base == "explorer.exe" {
                self.last_app = h;
                ("Finder".to_string(), true)
            } else if w.exe.is_empty() && w.title.is_empty() {
                return;
            } else {
                self.last_app = h;
                (self.apps.name_of(&w), false)
            }
        };
        if name != self.st.fg_name || finder != self.st.fg_finder {
            self.st.fg_name = name;
            self.st.fg_finder = finder;
            self.dirty_bars();
        }
        self.st.fg_fills = self.games.listed(self.last_app);
    }

    /// A Mac-style banner, unless they are off, the session is locked or a full-screen app
    /// (a game) is on the main display: nothing pops up over a game.
    /// `id` is the AppUserModelID of the app it is from ("" = nobody to open).
    fn banner(&mut self, app: &str, id: &str, title: &str, body: &str) {
        if self.covered {
            // the lock screen says from whom, never what
            let icon = self.apps.find_index(id).map(|a| a.icon_src.clone()).unwrap_or_default();
            match self.waiting.iter_mut().find(|n| n.app == app) {
                Some(n) => n.n += 1,
                None => self.waiting.push(ui::lock::Note { app: app.into(), icon, n: 1 }),
            }
            return;
        }
        // (a timer of Bagley's is wanted in any case)
        if id != "bagley" && !self.settings.get("notifications.mac").as_bool().unwrap_or(true) || self.locked || self.fullscreen_mon.first().copied().unwrap_or(false) {
            return;
        }
        let t = now();
        let icon = if id == "bagley" { Some("art:bagley".into()) } else { self.apps.find_index(id).map(|a| a.icon_src.clone()) };
        self.banners.push(app, id, icon, title, body, t);
        if let Some(m) = self.mons.first().copied() {
            self.banners.place(&self.gpu, &m, ui::menubar::H);
        }
        self.banners.tick(t);
    }

    fn dirty_bars(&mut self) {
        for b in &mut self.bars {
            b.win.dirty = true;
        }
    }
    fn dirty_all(&mut self) {
        self.dirty_bars();
        for d in &mut self.docks {
            d.win.dirty = true;
        }
        self.popup.win.dirty = true;
        self.spot.win.dirty = true;
        self.pad.win.dirty = true;
        self.widgets.dirty_all();
    }

    // ---------------------------------------------------------------- actions
    fn close_popup(&mut self) {
        self.popup.close();
        for b in &mut self.bars {
            b.set_open(None);
        }
        for d in &mut self.docks {
            d.menu_open = false;
        }
    }

    fn open_kind(&mut self, kind: Kind, x: i32, y: i32, right: bool) {
        let needs = match &kind {
            Kind::Control => {
                self.st.info.eq_linked = crate::eqhost::linked();
                self.st.info.vol = audio::volume(false);
                self.st.info.mic = audio::volume(true);
                self.st.info.outs = audio::devices(false);
                self.worker.run(|| Bg::Bt(info::bluetooth()));
                self.bright.refresh();
                self.worker.run(|| Bg::Media(info::media()));
                self.worker.run(|| Bg::Batteries(gear::read()));
                self.refresh_net();
                true
            }
            Kind::Wifi => {
                self.refresh_net();
                true
            }
            Kind::About => {
                if self.st.info.about.is_none() {
                    self.worker.run(|| Bg::About(info::about()));
                }
                true
            }
            Kind::Battery => {
                self.st.power = win::power_status();
                true
            }
            _ => true,
        };
        let _ = needs;
        self.popup.open(&self.gpu, &self.st, kind, x, y, right, false);
    }

    /// Where centred popups (About, Settings, Wallpaper) open: under the menu bar of the
    /// display with the pointer.
    fn centre_anchor(&self) -> (i32, i32) {
        let (cx, cy) = win::cursor();
        let m = self.mons.iter().find(|m| cx >= m.rc.left && cx < m.rc.right && cy >= m.rc.top && cy < m.rc.bottom).or(self.mons.first());
        match m {
            Some(m) => ((m.rc.left + m.rc.right) / 2, m.rc.top + (menubar::H * m.scale) as i32 + (60.0 * m.scale) as i32),
            None => (800, 100),
        }
    }

    fn act(&mut self, a: Act) {
        match a {
            Act::Open(what) => {
                let (what, part) = match what.split_once(':') {
                    Some((w, p)) => (w, Some(p)),
                    None => (what.as_str(), None),
                };
                let keep_popup = matches!(what, "about" | "settings" | "wallpaper" | "eqsetup" | "music");
                if !keep_popup {
                    self.close_popup();
                }
                match what {
                    "bagley" => self.toggle_bagley(),
                    "spotlight" => {
                        if self.spot.win.shown {
                            self.spot.hide();
                        } else {
                            let m = self.cursor_mon();
                            self.spot.show(&self.gpu, &m);
                        }
                    }
                    "launchpad" | "start" => {
                        if self.pad.win.shown {
                            self.pad.hide();
                        } else {
                            self.spot.hide();
                            let m = self.cursor_mon();
                            if self.pad.count() == 0 {
                                self.pad.set_apps(&self.apps);
                            }
                            self.pad.show(&self.gpu, &m);
                        }
                    }
                    "about" | "settings" | "wallpaper" | "eqsetup" | "music" => {
                        self.close_popup();
                        let (x, y) = self.centre_anchor();
                        let k = match what {
                            "about" => Kind::About,
                            "settings" => {
                                // ("settings:displays" opens that section)
                                if let Some(p) = part {
                                    self.popup.choose_page(&self.st, p);
                                }
                                self.bright.refresh();
                                self.worker.run(|| Bg::Batteries(gear::read()));
                                Kind::Settings
                            }
                            "eqsetup" => {
                                self.st.info.eq_linked = crate::eqhost::linked();
                                self.t_eqlink = 0.0;
                                Kind::EqSetup
                            }
                            "music" => Kind::Music,
                            _ => Kind::Wallpaper,
                        };
                        self.open_kind(k, x, y, false);
                    }
                    "taskmgr" => win::open_path("taskmgr.exe", ""),
                    "weather-city" => self.widgets.edit("weather"),
                    "control" => {
                        if let Some(b) = self.bars.first() {
                            let x = b.win.x + b.win.w - 10;
                            let y = b.bottom();
                            self.open_kind(Kind::Control, x, y, true);
                        }
                    }
                    _ => {}
                }
            }
            Act::ToggleMenu { kind, .. } if kind == "bagley" => self.toggle_bagley(),
            Act::HoverMenu { kind, .. } if kind == "bagley" => {}
            Act::ToggleMenu { kind, x, y, right, mon } => {
                let same = self.popup.is_open() && self.popup.key() == kind && self.bars.get(mon).map(|b| b.open.as_deref() == Some(kind.as_str())).unwrap_or(false);
                self.close_popup();
                if same {
                    return;
                }
                self.open_menu_kind(&kind, x, y, right, mon);
            }
            Act::HoverMenu { kind, x, y, right, mon } => {
                if self.popup.is_open() {
                    self.close_popup();
                    self.open_menu_kind(&kind, x, y, right, mon);
                }
            }
            Act::DockClick(id) => {
                self.close_popup();
                if let Some(game) = self.game_dock.and_then(|s| s.target()) {
                    let is_game_icon = self.apps.find_item(&self.pinned(), &id)
                        .is_some_and(|(_, groups)| groups.iter().any(|g| g.windows.iter().any(|w| w.hwnd == game)));
                    if is_game_icon {
                        self.finish_game_dock(!win::minimized(game));
                        return;
                    }
                }
                match id.as_str() {
                    "downloads" => win::explorer(&format!("\"{}\"", win::folder("downloads"))),
                    "trash" => win::explorer("shell:RecycleBinFolder"),
                    _ => {
                        let pinned = self.pinned();
                        let (launched, internal) = self.apps.activate(&pinned, &id);
                        if launched {
                            for d in &mut self.docks {
                                d.bounce(&id);
                            }
                        }
                        if let Some(i) = internal {
                            self.act(Act::Open(i));
                        }
                        self.t_apps = now() + 0.4;
                    }
                }
            }
            Act::DockMenu { id, x, y } => {
                self.close_popup();
                // the menu belongs to the Dock it was opened on
                if let Some(d) = self.docks.iter_mut().find(|d| d.on_display(x, y)) {
                    d.menu_open = true;
                }
                let mut defs = vec![];
                let pinned = self.pinned();
                if id == "trash" {
                    defs.push(("Open".to_string(), String::new(), Some(Act::Explorer("shell:RecycleBinFolder".into()))));
                    defs.push(("-".into(), String::new(), None));
                    defs.push(("Empty Trash".into(), String::new(), if self.st.trash_full { Some(Act::EmptyTrash) } else { None }));
                } else if id == "downloads" {
                    defs.push(("Open Downloads".into(), String::new(), Some(Act::Folder("downloads".into()))));
                } else if let Some((item, rs)) = self.apps.find_item(&pinned, &id) {
                    let n: usize = rs.iter().map(|r| r.windows.len()).sum();
                    // The menu bar is deliberately hidden in a game. Keep the
                    // manual borderless command accessible from its Dock icon.
                    if let Some(game) = self.game_dock.and_then(|s| s.target()) {
                        if self.last_app == game && rs.iter().any(|g| g.windows.iter().any(|w| w.hwnd == game)) {
                            let label = if self.games.listed(game) { "✓ Fill Screen Without Borders" } else { "Fill Screen Without Borders" };
                            defs.push((label.into(), String::new(), Some(Act::WinOp("fill".into()))));
                            if !win::minimized(game) {
                                defs.push(("Minimize Game".into(), String::new(), Some(Act::WinOp("minimize".into()))));
                            }
                            defs.push(("-".into(), String::new(), None));
                        }
                    }
                    for r in &rs {
                        for w in r.windows.iter().take(8) {
                            let t = if w.title.is_empty() { r.name.clone() } else { w.title.clone() };
                            defs.push((t, String::new(), Some(Act::ShowApp(format!("hwnd:{}", w.hwnd.0 as isize)))));
                        }
                    }
                    if n > 0 {
                        defs.push(("-".into(), String::new(), None));
                    }
                    // what the program itself puts there: its lists, recent documents, tasks
                    let mut tasks = false;
                    if self.st.settings["dock"]["recent"].as_bool().unwrap_or(true) {
                        let exe = self.apps.opener(&pinned, &id);
                        for g in jump::quick(self.apps.app_ids(&pinned, &id)) {
                            if !g.name.is_empty() {
                                defs.push((g.name, ui::popup::HEAD.into(), None));
                            } else {
                                tasks = true;
                            }
                            for e in g.list {
                                defs.push((e.title.clone(), String::new(), Some(Act::Jump(e, exe.clone()))));
                            }
                            defs.push(("-".into(), String::new(), None));
                        }
                    }
                    if item.is_some() {
                        defs.push(("Remove from Dock".into(), String::new(), Some(Act::Unpin(id.clone()))));
                    } else if let Some(k) = id.strip_prefix("run:") {
                        // (what runs inside Java or Python cannot always be started again by itself)
                        if self.apps.pin_running(k).is_some() {
                            defs.push(("Keep in Dock".into(), String::new(), Some(Act::Pin(k.to_string()))));
                        }
                    }
                    // (a program with tasks has "New Window" there when it makes sense)
                    if n > 0 && !tasks && self.apps.start_spec(&pinned, &id).is_some() {
                        defs.push(("Open Another Window".into(), String::new(), Some(Act::NewWindow(id.clone()))));
                    }
                    if self.apps.admin_spec(&pinned, &id).is_some() {
                        defs.push(("Open as Administrator".into(), String::new(), Some(Act::AsAdmin(id.clone()))));
                    }
                    if let Some(r) = rs.first() {
                        if !r.exe.is_empty() {
                            defs.push(("Show in Explorer".into(), String::new(), Some(Act::Explorer(format!("/select,\"{}\"", r.exe)))));
                        }
                    }
                    if n > 0 {
                        defs.push(("-".into(), String::new(), None));
                        let stuck = rs.iter().any(|r| r.windows.iter().any(|w| win::hung(w.hwnd)));
                        if stuck {
                            defs.push(("Application Not Responding".into(), String::new(), None));
                        }
                        defs.push(("Quit".into(), String::new(), Some(Act::QuitApp(id.clone()))));
                        if stuck {
                            defs.push(("Force Quit".into(), String::new(), Some(Act::ForceQuit(id.clone()))));
                        }
                    } else if item.is_some() {
                        defs.push(("-".into(), String::new(), None));
                        defs.push(("Open".into(), String::new(), Some(Act::DockClick(id.clone()))));
                    }
                }
                self.popup.open_list(&self.gpu, &self.st, Kind::DockMenu(id), defs, x, y);
            }
            Act::WidgetMenu { name, x, y } => {
                self.close_popup();
                let mut defs = vec![];
                if name == "weather" {
                    defs.push(("Change Location…".into(), String::new(), Some(Act::Open("weather-city".into()))));
                    let u = self.settings.str("widgets.weather.units");
                    defs.push((format!("{}Celsius", if u == "c" { "✓ " } else { "" }), String::new(), Some(Act::Set("widgets.weather.units".into(), json!("c")))));
                    defs.push((format!("{}Fahrenheit", if u == "f" { "✓ " } else { "" }), String::new(), Some(Act::Set("widgets.weather.units".into(), json!("f")))));
                    defs.push(("-".into(), String::new(), None));
                }
                if name == "notes" {
                    defs.push(("Clear Note".into(), String::new(), Some(Act::NotesText(String::new()))));
                    defs.push(("-".into(), String::new(), None));
                }
                let glass = self.st.widget_glass;
                defs.push((format!("{}Liquid Glass", if glass { "✓ " } else { "" }), String::new(), Some(Act::Set("appearance.widgetStyle".into(), json!("glass")))));
                defs.push((format!("{}Classic", if !glass { "✓ " } else { "" }), String::new(), Some(Act::Set("appearance.widgetStyle".into(), json!("classic")))));
                defs.push(("Arrange Widgets".into(), String::new(), Some(Act::ArrangeWidgets)));
                defs.push(("-".into(), String::new(), None));
                defs.push(("Remove Widget".into(), String::new(), Some(Act::Set(format!("widgets.{name}.on"), json!(false)))));
                self.popup.open_list(&self.gpu, &self.st, Kind::WidgetMenu(name), defs, x, y);
            }
            Act::ClosePopup => self.close_popup(),
            Act::EqSetup(n) => {
                let dir = crate::assets::chrome_eq();
                match n {
                    1 => {
                        win::set_clipboard("chrome://extensions");
                        win::open_path("chrome", "");
                    }
                    2 => {
                        win::set_clipboard(&dir.to_string_lossy());
                    }
                    _ => win::explorer(&format!("/select,\"{}\"", dir.display())),
                }
                self.popup.win.dirty = true;
            }
            Act::Uri(u) => {
                self.close_popup();
                win::open_path(&u, "");
            }
            Act::Keys(k) => {
                self.close_popup();
                if !self.last_app.is_invalid() && win::alive(self.last_app) {
                    win::focus(self.last_app);
                }
                if matches!(k.as_str(), "win+d" | "win+m" | "win+down") {
                    games::win_combo(0x44);
                }
                self.pending_keys = Some((now() + 0.08, k));
            }
            Act::WinOp(op) if op == "fill" => {
                self.close_popup();
                let h = self.last_app;
                if !h.is_invalid() && win::alive(h) {
                    let rc = self.display_of(h);
                    let l = self.games.toggle(h, rc);
                    self.set("games.fill", json!(l));
                    self.st.fg_fills = self.games.listed(h);
                    win::focus(h);
                }
            }
            Act::WinOp(op) => {
                self.close_popup();
                if !self.last_app.is_invalid() && win::alive(self.last_app) {
                    win::window_op(self.last_app, &op);
                }
            }
            Act::AppOp(op) => {
                self.close_popup();
                let target = self.last_app;
                let tpid = if target.is_invalid() { 0 } else { win::pid_of(target) };
                // the front app's windows: a Store app's belong to its frame's process, a web
                // app's to the browser's, so not simply those of one process
                let mut mine = self.apps.windows_with(target);
                if mine.is_empty() {
                    mine = win::list_app_windows().into_iter().filter(|w| w.pid == tpid).collect();
                }
                match op.as_str() {
                    "hide" => {
                        for w in &mine {
                            win::window_op(w.hwnd, "minimize");
                        }
                    }
                    "hideOthers" => {
                        for w in win::list_app_windows().iter().filter(|w| self.st.fg_finder || !mine.iter().any(|m| m.hwnd == w.hwnd)) {
                            if !self.st.fg_finder || w.hwnd != target {
                                win::window_op(w.hwnd, "minimize");
                            }
                        }
                    }
                    "showAll" => {
                        for w in win::list_app_windows().iter().filter(|w| w.minimized) {
                            win::window_op(w.hwnd, "restore");
                        }
                    }
                    "quit" => {
                        for w in &mine {
                            win::window_op(w.hwnd, "close");
                        }
                    }
                    _ => {}
                }
            }
            Act::Confirm(op) => {
                let (x, y) = self.centre_anchor();
                self.close_popup();
                self.popup.open(&self.gpu, &self.st, Kind::Confirm(op), x, y, false, false);
            }
            Act::Power(op) if op == "lock" && self.mac_lock() => {
                self.close_popup();
                self.lock.lock(ui::lock::Why::User);
            }
            Act::Power(op) => {
                self.close_popup();
                if matches!(op.as_str(), "restart" | "shutdown" | "logout") {
                    self.settings.save_now();
                }
                win::power_op(&op);
            }
            Act::Folder(which) => {
                self.close_popup();
                win::explorer(&format!("\"{}\"", win::folder(&which)));
            }
            Act::Explorer(args) => {
                self.close_popup();
                win::explorer(&args);
            }
            Act::EmptyTrash => {
                self.close_popup();
                win::empty_recycle_bin();
                self.t_trash = 0.0;
            }
            Act::Quit => {
                self.close_popup();
                self.quit = true;
            }
            Act::LaunchIndex(id) => {
                self.spot.hide();
                self.pad.hide();
                self.close_popup();
                self.apps.launch_index(&id);
                // bounce the Dock icon if it is there
                if let Some(it) = self.st.dock.iter().find(|d| d.id == format!("app:{id}")) {
                    let iid = it.id.clone();
                    for d in &mut self.docks {
                        d.bounce(&iid);
                    }
                }
                self.t_apps = now() + 1.0;
            }
            Act::Set(path, v) => {
                self.close_popup_if_menu();
                self.set(&path, v);
                if path == "widgets.weather.units" {
                    self.t_weather = 0.0;
                }
            }
            Act::Pin(key) => {
                self.close_popup();
                if let Some(v) = self.apps.pin_running(&key) {
                    let mut p = self.pinned();
                    p.push(v);
                    self.set("dock.pinned", Value::Array(p));
                }
            }
            Act::Unpin(id) => {
                self.close_popup();
                let p: Vec<Value> = self.pinned().into_iter().filter(|v| v["id"].as_str() != Some(id.as_str())).collect();
                self.set("dock.pinned", Value::Array(p));
            }
            Act::Jump(e, app) => {
                self.close_popup();
                jump::open(&e, &app);
                self.t_apps = now() + 0.6;
            }
            Act::NewWindow(id) => {
                self.close_popup();
                let pinned = self.pinned();
                match self.apps.start_spec(&pinned, &id) {
                    Some(l) => {
                        apps::launch(&l);
                        for d in &mut self.docks {
                            d.bounce(&id);
                        }
                        self.t_apps = now() + 0.4;
                    }
                    None => self.act(Act::DockClick(id)),
                }
            }
            Act::AsAdmin(id) => {
                self.close_popup();
                if let Some((target, args)) = self.apps.admin_spec(&self.pinned(), &id) {
                    win::open_as_admin(&target, &args);
                }
            }
            Act::DropOn(id, files) => match id.as_str() {
                "trash" => {
                    win::put_files(files, None, true);
                    self.t_trash = now() + 1.0;
                }
                "downloads" => win::put_files(files, Some(win::folder("downloads")), ui::drop::may_move()),
                _ => {
                    let pinned = self.pinned();
                    if self.apps.open_with(&pinned, &id, &files) {
                        for d in &mut self.docks {
                            d.bounce(&id);
                        }
                    }
                }
            },
            Act::DockOrder(moved, row) => {
                let new = moved.strip_prefix("run:").and_then(|k| self.apps.pin_running(k));
                let pins = apps::order_pins(self.pinned(), &row, &moved, new);
                self.set("dock.pinned", Value::Array(pins));
            }
            Act::ForceQuit(id) => {
                self.close_popup();
                let pinned = self.pinned();
                for pid in self.apps.pids(&pinned, &id) {
                    win::kill(pid);
                }
                self.t_apps = now() + 0.5;
            }
            Act::Layout(id) => {
                self.close_popup();
                input::switch(self.last_app, id);
                self.t_input = now() + 0.15;
            }
            Act::Extra { key, button, down, mon } => {
                if button.is_some() || key == 0 {
                    self.tip.hide();
                }
                if button.is_some() && down {
                    self.close_popup();
                }
                let Some(t) = &mut self.tray else { return };
                if key == 0 {
                    t.leave();
                    return;
                }
                let (x, y) = win::cursor();
                let at = self.bars.iter().find(|b| b.mon == mon).and_then(|b| b.places(&self.st.extras).into_iter().find(|p| p.0 == key));
                t.pointer(key, button, down, x, y, at.map(|a| a.1));
                if button.is_none() {
                    if let Some((_, r)) = at {
                        self.tip.want(&t.tip(key), (r.left + r.right) / 2, r.bottom + 3);
                    }
                }
            }
            Act::QuitApp(id) => {
                self.close_popup();
                let pinned = self.pinned();
                if let Some((_, rs)) = self.apps.find_item(&pinned, &id) {
                    for r in rs {
                        for w in r.windows {
                            win::window_op(w.hwnd, "close");
                        }
                    }
                }
                self.t_apps = now() + 0.8;
            }
            Act::ShowApp(spec) => {
                self.close_popup();
                if let Some(h) = spec.strip_prefix("hwnd:").and_then(|s| s.parse::<isize>().ok()) {
                    let h = HWND(h as *mut _);
                    win::focus(h);
                }
            }
            Act::Media(cmd) => {
                self.worker.run(move || {
                    info::media_cmd(&cmd);
                    std::thread::sleep(std::time::Duration::from_millis(350));
                    Bg::Media(info::media())
                });
            }
            Act::Volume(v) => {
                audio::set_volume(false, v);
                self.st.info.vol = audio::volume(false);
                self.popup.win.dirty = true;
            }
            Act::Mute(m) => {
                audio::set_mute(false, m);
                self.st.info.vol = audio::volume(false);
                self.popup.win.dirty = true;
            }
            Act::MicVolume(v) => {
                audio::set_volume(true, v);
                self.st.info.mic = audio::volume(true);
                self.popup.win.dirty = true;
            }
            Act::MicMute(m) => {
                audio::set_mute(true, m);
                self.st.info.mic = audio::volume(true);
                self.popup.win.dirty = true;
            }
            Act::AudioDevice(id) => {
                audio::set_default(&id);
                self.st.info.outs = audio::devices(false);
                self.st.info.vol = audio::volume(false);
                self.popup.win.dirty = true;
            }
            Act::Bluetooth(on) => {
                self.st.info.bt = Some(on);
                self.popup.win.dirty = true;
                self.worker.run(move || {
                    info::set_bluetooth(on);
                    Bg::Bt(info::bluetooth())
                });
            }
            Act::DarkMode(d) => {
                info::set_dark_mode(d);
                self.st.dark = d;
                self.dirty_all();
            }
            Act::Brightness(i, v) => {
                self.bright.set(i, v);
                self.st.info.mons = self.bright.displays();
                self.popup.win.dirty = true;
            }
            Act::WallKind(k) => {
                self.st.wall_kind = k;
                self.set("wallpaper.fluxKind", k.map(|k| json!(k)).unwrap_or(Value::Null));
                // a Flux pattern brings Flux back
                if self.settings.str("wallpaper.scene") != "flux" {
                    self.set("wallpaper.scene", json!("flux"));
                }
                if !self.settings.get("wallpaper.on").as_bool().unwrap_or(true) {
                    self.set("wallpaper.on", json!(true));
                }
                self.popup.win.dirty = true;
            }
            Act::WallScene(id) => {
                self.set("wallpaper.scene", json!(id));
                if !self.settings.get("wallpaper.on").as_bool().unwrap_or(true) {
                    self.set("wallpaper.on", json!(true));
                }
                self.popup.win.dirty = true;
            }
            Act::ArrangeWidgets => {
                self.close_popup();
                let pos = self.widgets.arrange(&self.mons, &self.settings.data);
                for (n, x, y) in pos {
                    self.settings.set(&format!("widgets.{n}.x"), json!(x));
                    self.settings.set(&format!("widgets.{n}.y"), json!(y));
                }
                self.apply_settings(false);
            }
            Act::NotesText(t) => {
                self.close_popup_if_menu();
                self.settings.set("widgets.notes.text", json!(t));
                self.st.settings["widgets"]["notes"]["text"] = json!(t);
                self.widgets.set_notes(&t);
            }
            Act::WeatherCity(c) => {
                self.settings.set("widgets.weather.city", json!(c));
                self.st.settings["widgets"]["weather"]["city"] = json!(c);
                self.t_weather = 0.0;
            }
            Act::Refresh => {
                self.popup.win.dirty = true;
            }
        }
    }

    fn close_popup_if_menu(&mut self) {
        if matches!(self.popup.kind, Some(Kind::Menu(_)) | Some(Kind::DockMenu(_)) | Some(Kind::WidgetMenu(_))) {
            self.close_popup();
        }
    }

    fn cursor_mon(&self) -> Mon {
        let (cx, cy) = win::cursor();
        self.mons.iter().find(|m| cx >= m.rc.left && cx < m.rc.right && cy >= m.rc.top && cy < m.rc.bottom).or(self.mons.first()).copied().unwrap_or(Mon { rc: RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, work: RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, primary: true, scale: 1.0 })
    }

    fn open_menu_kind(&mut self, kind: &str, x: i32, y: i32, right: bool, mon: usize) {
        let k = match kind {
            "control" => Kind::Control,
            "clock" => Kind::Clock,
            "wifi" => Kind::Wifi,
            "battery" => Kind::Battery,
            other => Kind::Menu(other.to_string()),
        };
        if let Some(b) = self.bars.get_mut(mon) {
            b.set_open(Some(kind.to_string()));
        }
        self.open_kind(k, x, y, right);
    }

    // ---------------------------------------------------------------- timers
    fn tick(&mut self) {
        let t = now();
        self.settings.tick();
        if t >= self.t_health {
            self.t_health = t + 1.0;
            session::guard::watch();
            self.bagley_second();
            self.lock_picture(t);
            if self.gpu.is_lost() {
                self.take_over("the graphics driver was reset");
                return;
            }
            self.check_wall(t);
        }
        if let Some((due, _)) = &self.pending_keys {
            if t >= *due {
                let (_, k) = self.pending_keys.take().unwrap();
                win::send_keys(&k);
            }
        }
        if self.layout_due.is_some_and(|due| t >= due) {
            self.layout_due = None;
            let monitors = ui::monitors();
            if layout_changed(&self.mons, &monitors) {
                self.layout_monitors(monitors);
            }
        }
        if let Some(session) = &mut self.game_dock {
            if !session.update(t, unsafe { GetForegroundWindow() }) {
                self.game_dock = None;
                self.check_fullscreen();
            }
        }
        // the pointer, for the Dock
        let (cx, cy) = win::cursor();
        let mut acts = vec![];
        let mut spring = None;
        for d in self.docks.iter_mut().filter(|_| !self.covered) {
            d.pointer(cx, cy, &mut acts);
            d.tick();
            spring = spring.or(d.spring());
        }
        if let Some(id) = spring {
            if let Some((_, rs)) = self.apps.find_item(&self.pinned(), &id) {
                if let Some(w) = rs.iter().flat_map(|r| &r.windows).find(|w| !w.elsewhere) {
                    win::to_front(w.hwnd);
                }
            }
        }
        if self.popup.is_open() && matches!(self.popup.kind, Some(Kind::Music)) {
            if let Some(w) = &self.wall {
                self.st.music = w.shared.levels.get();
            }
            if t - self.t_music >= 1.0 / 30.0 {
                self.t_music = t;
                self.popup.win.dirty = true;
            }
        }
        self.popup.tick(&self.st);
        self.tick_cover(t);
        self.tick_lock(t);
        self.hud.tick(t);
        self.tick_bagley(t);
        if self.card.animating() {
            // above the Dock while that is there
            if let Some(m) = self.mons.first() {
                let dock = self.docks.first().filter(|d| d.visible()).map(|d| d.win.y + (d.shelf().y * d.win.scale) as i32);
                self.card.stand_on(dock.unwrap_or(m.work.bottom));
            }
            self.card.tick(t);
        }
        for b in &mut self.bars {
            b.tick();
        }
        self.tip.tick(&self.gpu, self.mons.iter().copied().find(|m| cx >= m.rc.left && cx < m.rc.right && cy >= m.rc.top && cy < m.rc.bottom));
        if t >= self.t_fit {
            self.t_fit = t + 3.0;
            self.clear_title();
        }
        if t >= self.t_input {
            self.t_input = t + 0.5;
            self.check_input();
        }
        // fades and page slides draw a new frame every time round
        if self.spot.animating() {
            self.spot.win.dirty = true;
        }
        if self.pad.animating() {
            self.pad.win.dirty = true;
        }
        if !self.popup.is_open() {
            if self.bars.iter().any(|b| b.open.is_some()) {
                for b in &mut self.bars {
                    b.set_open(None);
                }
            }
            for d in &mut self.docks {
                if d.menu_open {
                    d.menu_open = false;
                    d.win.dirty = true;
                }
            }
        }
        if t >= self.t_clock {
            let c = ui::clock_text(self.st.clock24, self.settings.bool("menubar.seconds"), self.settings.get("menubar.showDate").as_bool().unwrap_or(true));
            if c != self.st.clock {
                self.st.clock = c;
                self.dirty_bars();
            }
            self.widgets.second(&self.st);
            let ms = unsafe { windows::Win32::System::SystemInformation::GetLocalTime().wMilliseconds } as f64;
            self.t_clock = t + (1000.0 - ms) / 1000.0 + 0.005;
            if matches!(self.popup.kind, Some(Kind::Clock)) {
                self.popup.win.dirty = true;
            }
        }
        if t >= self.t_apps {
            self.t_apps = t + 2.0;
            self.sync_tray();
            self.st.layouts = input::layouts();
            if self.apps.poll_running() {
                self.update_dock_model();
            }
            // programs in Java or Python and web apps: the icon their window has
            for (src, h) in std::mem::take(&mut self.apps.want_icons) {
                self.worker.run(move || {
                    if let Some((w, ht, px)) = win::window_icon(HWND(h as *mut _)) {
                        crate::sys::icons::store(&src, w, ht, &px);
                    }
                    Bg::Done
                });
            }
        }
        if t >= self.t_trash {
            self.t_trash = t + 3.0;
            if self.apps.refresh_trash() {
                self.update_dock_model();
            }
            // Explorer shows its taskbar again now and then, and may drop our reserved strip
            if self.taskbar_hidden {
                win::taskbar_show(false);
            }
            if self.icons_hidden {
                win::desktop_icons_show(false);
            }
            self.check_reserve();
        }
        if t >= self.t_devbat {
            self.t_devbat = t + 5.0 * 60.0;
            self.worker.run(|| Bg::Batteries(gear::read()));
        }
        // the Chrome equalizer's link: often while a panel shows it, now and then otherwise
        if t >= self.t_eqlink {
            let shown = self.popup.win.shown && matches!(self.popup.kind, Some(Kind::Control) | Some(Kind::EqSetup));
            self.t_eqlink = t + if shown { 1.0 } else { 10.0 };
            let l = crate::eqhost::linked();
            if l != self.st.info.eq_linked {
                self.st.info.eq_linked = l;
                self.popup.win.dirty = true;
                if l && matches!(self.popup.kind, Some(Kind::EqSetup)) {
                    self.eq_done_at = t + 4.0;
                }
            }
        }
        if self.eq_done_at > 0.0 && t >= self.eq_done_at {
            self.eq_done_at = 0.0;
            if matches!(self.popup.kind, Some(Kind::EqSetup)) {
                self.close_popup();
            }
        }
        if self.banners.animating() || self.banners.win.shown {
            self.banners.tick(t);
            if let Some(m) = self.mons.first().copied() {
                self.banners.place(&self.gpu, &m, ui::menubar::H);
            }
        }
        if t >= self.t_power {
            self.t_power = t + 20.0;
            let p = win::power_status();
            if p != self.st.power {
                self.st.power = p;
                self.dirty_bars();
                self.widgets.dirty("system");
            }
        }
        if t >= self.t_net {
            self.t_net = t + 15.0;
            self.refresh_net();
        }
        if t >= self.t_stats {
            self.t_stats = t + 2.0;
            if self.widgets.is_on("system") {
                self.cpu.sample();
                self.st.info.cpu = self.cpu.pct;
                self.st.info.mem = info::memory();
                if self.st.info.disk.is_none() || (t as u64) % 60 < 2 {
                    self.st.info.disk = info::disk();
                }
                self.st.info.uptime = info::uptime();
                self.widgets.dirty("system");
            }
            if matches!(self.popup.kind, Some(Kind::Control)) {
                let v = audio::volume(false);
                if v != self.st.info.vol {
                    self.st.info.vol = v;
                    self.popup.win.dirty = true;
                }
                self.worker.run(|| Bg::Media(info::media()));
                self.worker.run(|| Bg::Batteries(gear::read()));
            }
        }
        if t >= self.t_weather {
            self.t_weather = t + 15.0 * 60.0;
            if self.widgets.is_on("weather") {
                let city = self.settings.str("widgets.weather.city");
                let units = self.settings.str("widgets.weather.units");
                let f = units == "f";
                if city.trim().is_empty() {
                    self.st.info.weather = Some(info::Weather { error: Some("no-city".into()), ..Default::default() });
                    self.widgets.dirty("weather");
                } else {
                    self.worker.run(move || {
                        let w = info::weather(&city, f);
                        Bg::Weather(w)
                    });
                }
            }
        }
        if t >= self.t_fullscreen {
            self.t_fullscreen = t + 1.0;
            self.check_fullscreen();
        }
        self.check_idle(t);
        if t >= self.t_diag {
            self.t_diag = t + 3.0;
            self.apply_diag();
            self.shed_icons(t);
        }
        if t >= self.t_mem {
            self.t_mem = t + if self.diag.split_whitespace().any(|w| w == "census") { 120.0 } else { 600.0 };
            self.memory_report();
        }
        if t - self.t_index > 600.0 {
            self.load_index();
        }
        if self.backdrop_dirty && t - self.t_backdrop_paint > 0.05 {
            self.backdrop_dirty = false;
            self.t_backdrop_paint = t;
            // glass refracts the moving wallpaper: repaint what shows glass
            for d in &mut self.docks {
                if d.visible() {
                    d.win.dirty = true;
                }
            }
            if self.popup.is_open() {
                self.popup.win.dirty = true;
            }
            if self.spot.win.shown {
                self.spot.win.dirty = true;
            }
            self.widgets.backdrop_changed(self.st.widget_glass && self.st.liquid_glass && !self.diag_noglass);
            // the menu bar only cares about light / dark under it
            for b in &mut self.bars {
                let lum = self.gpu.backdrop_luma(b.win.x as f32, b.win.y as f32, b.win.w as f32, b.win.h as f32 * 1.4);
                let on_light = lum.map(|l| l > 0.62).unwrap_or(!self.st.dark);
                if on_light != b.on_light {
                    b.win.dirty = true;
                }
            }
        }
        for a in acts {
            self.act(a);
        }
    }

    /// The Launchpad loads a picture for every app of the PC. Some time after it is gone only
    /// its first page's stay (it comes back at once), and the Dock's.
    fn shed_icons(&mut self, t: f64) {
        if self.pad.win.shown || self.spot.win.shown {
            self.t_pad = t;
        } else if t - self.t_pad > 20.0 && self.imgs.map.len() > 60 {
            let keep: std::collections::HashSet<&String> = self.docks.iter().flat_map(|d| d.pictures()).chain(self.pad.first_page()).collect();
            self.imgs.map.retain(|src, _| keep.contains(src));
        }
    }

    /// Diagnostics switches from diag.txt next to settings.json (read every few seconds).
    fn apply_diag(&mut self) {
        let diag = std::fs::read_to_string(crate::util::data_dir().join("diag.txt")).unwrap_or_default();
        if diag != self.diag {
            log_line(&format!("[mem] diag now [{}]", diag.trim()));
        }
        let has = |k: &str| diag.split_whitespace().any(|w| w == k);
        crate::gfx::PRESENT_INTERVAL.store(if has("present1") { 1 } else { 0 }, std::sync::atomic::Ordering::Relaxed);
        if let Some(w) = &self.wall {
            w.shared.want_backdrop.store(!has("nofeed"), std::sync::atomic::Ordering::Relaxed);
            w.shared.diag_fps.store(if has("fps60") { 60 } else { 0 }, std::sync::atomic::Ordering::Relaxed);
            w.shared.diag_pause.store(has("wallpause"), std::sync::atomic::Ordering::Relaxed);
            let bits = (has("noaudio") as u32) | (has("noflux") as u32) << 1 | (has("nopresent") as u32) << 2;
            w.shared.diag_bits.store(bits, std::sync::atomic::Ordering::Relaxed);
            let mode = if has("wallblt") { 1 } else { 0 };
            w.shared.mode.store(mode, std::sync::atomic::Ordering::Relaxed);
        }
        self.diag_noglass = has("noglass");
        if has("trace") && !self.diag.split_whitespace().any(|w| w == "trace") {
            for l in crate::trace::start() {
                log_line(&format!("[mem] trace hooks: {l}"));
            }
        } else if !has("trace") {
            crate::trace::stop();
        }
        self.diag = diag;
    }

    /// Every 10 minutes: one memory line in debug.log. With `census` in diag.txt, every
    /// 2 minutes, plus what grew in the process heap (a walk of the heap: not for every day).
    fn memory_report(&mut self) {
        let diag = self.diag.clone();
        let (pm, ws) = crate::selftest::mem_mb();
        let (lay, svg) = self.gpu.cache_sizes();
        let frames = self.wall.as_ref().map(|w| w.shared.frames.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or(0);
        let t = now();
        let fps = if t > self.fps_at.1 { (frames.saturating_sub(self.fps_at.0)) as f64 / (t - self.fps_at.1) } else { 0.0 };
        self.fps_at = (frames, t);
        log_line(&format!("[mem] private {pm:.1} MB, working set {ws:.1} MB, rust {:.1} MB, layouts {lay}, svgs {svg}, icons {}, wallpaper {fps:.0} fps, diag [{}]", crate::rust_live_mb(), self.imgs.map.len(), diag.trim()));
        if diag.split_whitespace().any(|w| w == "trace") {
            for l in crate::trace::report(8) {
                log_line(&format!("[mem] {l}"));
            }
        }
        if !diag.split_whitespace().any(|w| w == "census") {
            self.census0 = None;
            self.census = None;
            return;
        }
        let c = crate::selftest::heap_census();
        if let Some(prev) = &self.census {
            for l in crate::selftest::census_diff(prev, &c) {
                log_line(&format!("[mem] {l}"));
            }
        }
        if self.census0.is_none() {
            self.census0 = Some(c.clone());
        } else if let Some(first) = &self.census0 {
            for l in crate::selftest::census_diff(first, &c) {
                log_line(&format!("[mem] since start: {l}"));
            }
        }
        self.census = Some(c);
    }

    /// Minutes of no input after which the live wallpaper comes up over everything.
    fn idle_due(&self) -> bool {
        let on = self.settings.get("screensaver.on").as_bool().unwrap_or(true);
        let mins = self.settings.f("screensaver.minutes", 5.0).max(1.0);
        on && self.wall.is_some() && !self.locked && win::idle_ms() as f64 >= mins * 60_000.0 && !self.fullscreen_mon.iter().any(|&f| f)
    }

    /// The idle screen: up after the idle time (not over a full-screen app or game, nor
    /// while a video plays), down at the next key or pointer move.
    fn check_idle(&mut self, t: f64) {
        if self.idle.on {
            if win::idle_ms() < self.idle.since || self.locked {
                self.set_idle(false);
            }
            return;
        }
        if t < self.idle.t_next {
            return;
        }
        self.idle.t_next = t + 1.0;
        if self.idle.pending || t < self.idle.not_before || !self.idle_due() {
            return;
        }
        if self.lock.is_up() {
            return;
        }
        self.idle.pending = true;
        self.worker.run(|| Bg::IdleMedia(info::media()));
    }

    fn set_idle(&mut self, on: bool) {
        if on && self.mac_lock() && self.settings.bool("lock.afterIdle") {
            // the same picture, but it opens only for the user
            self.lock.lock(ui::lock::Why::Idle);
            return;
        }
        self.idle.on = on;
        self.idle.since = win::idle_ms();
        if let Some(w) = &self.wall {
            w.send(wall::Cmd::Spotlight(on));
        }
        if on {
            self.close_popup();
        }
        log_line(&format!("idle screen {}", if on { "on" } else { "off" }));
    }

    /// Keep the strip under each menu bar reserved (maximized windows stop below it).
    fn check_reserve(&mut self) {
        if !self.settings.get("menubar.reserve").as_bool().unwrap_or(true) {
            return;
        }
        let now_mons = ui::monitors();
        for b in &self.bars {
            let Some(m) = self.mons.get(b.mon) else { continue };
            let h = (menubar::H * m.scale).round() as i32;
            let cur = now_mons.iter().find(|x| x.rc.left == m.rc.left && x.rc.top == m.rc.top);
            if let Some(c) = cur {
                if !self.fullscreen_mon[b.mon] && c.work.top < m.rc.top + h - 1 {
                    win::appbar_set(b.win.hwnd, RECT { left: m.rc.left, top: m.rc.top, right: m.rc.right, bottom: m.rc.top + h });
                }
            }
        }
    }

    /// The display the middle of `h` is on.
    fn display_of(&self, h: HWND) -> RECT {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(h, &mut r);
        }
        self.mons.iter().find(|m| on_display(&r, &m.rc)).map(|m| m.rc).unwrap_or_default()
    }

    /// The keys taken together with the Windows key. In a game they stay Windows' own.
    fn sync_hot(&self) {
        let on = |k: &str| self.settings.get(k).as_bool().unwrap_or(true);
        set_hot(WITH_CTRL, if self.mac_lock() && !self.gaming { &[b'Q' as u32] } else { &[] }); // as on a Mac
        set_hot(ALONE, if on("menubar.volumeKeys") && !self.gaming { &[VK_VOLUME_MUTE.0 as u32, VK_VOLUME_DOWN.0 as u32, VK_VOLUME_UP.0 as u32] } else { &[] });
        let mut keys = vec![];
        if !self.gaming && self.settings.get("dock.numbers").as_bool().unwrap_or(true) {
            keys.extend(0x30..=0x39); // 1 to 9 and 0, like the taskbar's buttons
        }
        if self.settings.get("brightness.keys").as_bool().unwrap_or(true) {
            keys.extend([VK_F1.0 as u32, VK_F2.0 as u32]); // where a Mac has them
        }
        if on("bagley.on") && !self.gaming {
            keys.push(b'B' as u32);
        }
        set_hot(WITH_WIN, &keys);
    }

    /// The small panel that says how bright or loud it is now. Not over a game.
    fn show_level(&mut self, kind: ui::hud::Kind, value: f32) {
        if self.gaming {
            return;
        }
        let m = self.cursor_mon();
        self.hud.show(&self.gpu, kind, value, &m, now());
        if let (true, Some(h)) = (self.lock.is_up(), self.hud.window()) {
            self.lock.above(h);
        }
    }
    fn show_brightness(&mut self) {
        let m = self.cursor_mon();
        match self.bright.at(&m.rc) {
            Some(v) => self.show_level(ui::hud::Kind::Brightness, v),
            // (nothing is said while the displays are still being asked)
            None if !self.bright.all().is_empty() => self.show_level(ui::hud::Kind::Fixed, 0.0),
            None => {}
        }
    }
    fn show_volume(&mut self) {
        if let Some(l) = self.st.info.vol {
            self.show_level(if l.muted { ui::hud::Kind::Muted } else { ui::hud::Kind::Volume }, l.level);
        }
        self.popup.win.dirty |= matches!(self.popup.kind, Some(Kind::Control));
    }

    // -------------------------------------------------------------- the lock screen
    /// Lock Screen means the Mac's (else Windows' own).
    fn mac_lock(&self) -> bool {
        self.settings.get("lock.mac").as_bool().unwrap_or(true)
    }

    /// Windows' own lock screen (Win+L, sleep) shows what the desktop shows: taken when a
    /// wallpaper has settled. Off: the user's own picture comes back.
    fn lock_picture(&mut self, t: f64) {
        if !self.settings.get("lock.picture").as_bool().unwrap_or(true) {
            if self.picture.0 != "own" {
                self.picture = ("own".into(), 0.0);
                session::restore_lock_picture();
            }
            return;
        }
        let Some(w) = self.wall.as_ref().filter(|_| !self.gaming && !self.locked && !self.covered) else { return };
        let what = format!("{} {}", self.settings.str("wallpaper.scene"), self.settings.get("wallpaper.fluxKind"));
        if what != self.picture.0 {
            self.picture = (what, t + 40.0);
        }
        if self.picture.1 > 0.0 && t > self.picture.1 {
            self.picture.1 = 0.0;
            w.shared.want_picture.store(true, Relaxed);
        }
        if let Some((px, pw, ph)) = w.shared.picture.lock().unwrap().take() {
            session::set_lock_picture(px, pw, ph);
        }
    }

    fn tick_lock(&mut self, t: f64) {
        if !self.lock.is_up() && !self.covered {
            return;
        }
        if t >= self.t_media {
            self.t_media = t + 3.0;
            self.worker.run(|| Bg::Media(info::media()));
        }
        let info = ui::lock::Info {
            user: self.st.user.clone(),
            clock24: self.st.clock24,
            glass: self.st.liquid_glass,
            media: self.st.info.media.clone(),
            notes: self.waiting.clone(),
            timers: self.lock_timers(),
            battery: self.st.power.percent.filter(|_| self.st.power.has_battery).map(|p| (p as u32, self.st.power.charging)),
            live: self.wall.is_some() && !self.gaming,
            windows_after: self.settings.f("lock.windowsAfter", 0.0) as u32,
        };
        for a in self.lock.tick(t, &info) {
            use ui::lock::LockAct::*;
            match a {
                Locked => {
                    self.covered = true;
                    self.close_popup();
                    self.spot.hide();
                    self.pad.hide();
                    self.card.hide();
                    self.bagley.vanish();
                    crate::bagley::voice::hush();
                    self.idle.on = false;
                }
                Unlocked => {
                    self.covered = false;
                    self.waiting.clear();
                    self.dirty_bars();
                    for d in &mut self.docks {
                        d.win.dirty = true;
                    }
                    self.t_apps = 0.0;
                }
                WallpaperUp(on) => {
                    if let Some(w) = &self.wall {
                        w.send(wall::Cmd::Spotlight(on));
                    }
                }
                WindowsLock(why) => log_line(&format!("Windows locks: {why}")),
                Media(cmd) => self.act(Act::Media(cmd.into())),
            }
        }
        if !self.lock.is_up() {
            self.covered = false;
        }
    }

    // -------------------------------------------------------------- the start-up screen
    fn tick_cover(&mut self, t: f64) {
        let Some(c) = &self.cover else {
            // once, when all is quiet: what these draw with is compiled before it is needed
            if !self.warmed && t - self.started > 25.0 && !self.gaming {
                self.warmed = true;
                ui::boot::warm();
                ui::lock::warm();
                ui::airpods::warm();
            }
            return;
        };
        let apps = !self.apps.index.is_empty();
        let wall = self.wall.as_ref().is_none_or(|w| w.dead() || w.shared.frames.load(Relaxed) > 3);
        c.progress(0.4 + if apps { 0.25 } else { 0.0 } + if wall { 0.25 } else { 0.0 });
        if (apps && wall) || c.gone() || t - self.started > 20.0 {
            log_line(&format!("start-up screen: ready after {:.1} s", t - self.started));
            self.cover = None; // (it finishes)
        }
    }

    // -------------------------------------------------------------- headphones
    fn headphones(&mut self) {
        use airpods::PodsEvent::*;
        let t = now();
        for e in self.pods.events() {
            match e {
                Near(p) | Connected(p) => {
                    if self.settings.get("airpods.card").as_bool().unwrap_or(true) && !self.gaming && !self.locked && !self.lock.is_up() && !self.fullscreen_mon.first().copied().unwrap_or(false) {
                        if let Some(m) = self.mons.first().copied() {
                            self.card.show(&self.gpu, &m, p, t);
                        }
                    }
                    self.t_devbat = t + 2.0;
                }
                Update(p) | Disconnected(p) | EarOut(p) | EarIn(p) => self.card.update(p, t),
                Gone(id) => {
                    if self.card.shows() == Some(id) {
                        self.card.hide();
                    }
                }
                ConnectFailed(p) => self.card.failed(p.id, t),
                Low(p, n) => self.banner("Bluetooth", "", &format!("{} battery low", p.name), &format!("{n}% left. Charge them soon.")),
                Press(k) => airpods::press(k),
            }
        }
        let pods = self.pods.pods();
        if pods != self.st.info.pods {
            self.st.info.pods = pods;
            if matches!(self.popup.kind, Some(Kind::Control | Kind::Settings)) {
                self.popup.relayout(&self.gpu, &self.st);
            }
            self.batteries();
        }
    }

    /// The headphones or another device said something new about its battery.
    fn batteries(&mut self) {
        let l = gear::list(&self.st.info.pods, &self.st.info.gear);
        if l != self.st.info.batteries {
            self.st.info.batteries = l;
            self.popup.relayout(&self.gpu, &self.st);
        }
    }

    /// One of those keys went down (`again`: it is held).
    fn hot_key(&mut self, vk: u32, how: usize, shift: bool, again: bool, acts: &mut Vec<Act>) {
        if how == ALONE {
            if vk == VK_VOLUME_MUTE.0 as u32 {
                if again {
                    return;
                }
                audio::set_mute(false, !audio::volume(false).is_some_and(|l| l.muted));
                self.st.info.vol = audio::volume(false);
            } else {
                self.st.info.vol = audio::step_volume(vk == VK_VOLUME_UP.0 as u32);
            }
            self.show_volume();
            return;
        }
        if how == WITH_CTRL {
            if !again {
                acts.push(Act::Power("lock".into()));
            }
            return;
        }
        if vk == b'B' as u32 {
            if !again {
                acts.push(Act::Open("bagley".into()));
            }
            return;
        }
        if vk == VK_F1.0 as u32 || vk == VK_F2.0 as u32 {
            // Shift: in quarters, like on a Mac
            let n = if shift { 0.25 } else { 1.0 };
            if self.bright.step(if vk == VK_F1.0 as u32 { -n } else { n }) {
                self.st.info.mons = self.bright.displays();
                self.popup.win.dirty |= matches!(self.popup.kind, Some(Kind::Control));
            }
            self.show_brightness();
            return;
        }
        if let (0x30..=0x39, false) = (vk, again) {
            let n = if vk == 0x30 { 9 } else { vk as usize - 0x31 };
            if let Some(i) = self.st.dock.get(n) {
                acts.push(if shift { Act::NewWindow(i.id.clone()) } else { Act::DockClick(i.id.clone()) });
            }
        }
    }

    /// A window that opened at the very top of the screen has its title and buttons under the
    /// menu bar: like on a Mac it goes below. Only the window in front, a few times at most
    /// (some put themselves back), and never a game.
    fn clear_title(&mut self) {
        let h = unsafe { GetForegroundWindow() };
        if !self.settings.get("menubar.reserve").as_bool().unwrap_or(true) || win::any_button_down() || self.ours(h) || win::minimized(h) {
            return;
        }
        let rc = self.display_of(h);
        let Some((i, m)) = self.mons.iter().enumerate().find(|(_, m)| m.rc == rc) else { return };
        if self.fullscreen_mon.get(i).copied().unwrap_or(true) || !self.bars.iter().any(|b| b.mon == i && b.win.shown) {
            return;
        }
        let bar = m.rc.top + (menubar::H * m.scale).round() as i32;
        let Some(to) = win::out_from_under(h, &m.rc, bar) else { return };
        let key = h.0 as isize;
        let tries = self.fitted.iter().filter(|x| **x == key).count();
        if tries >= 3 || self.games.is_game(h) {
            return;
        }
        if self.fitted.len() > 60 {
            self.fitted.drain(..30);
        }
        self.fitted.push(key);
        win::put(h, &to);
    }

    /// Only a deliberate Win press can put the Dock in front of a game. The Dock
    /// itself takes keyboard focus, so the game lets go of its pointer naturally.
    fn game_key(&mut self) -> bool {
        let fg = unsafe { GetForegroundWindow() };
        if self.game_dock.is_some_and(|s| s.dock == fg) {
            self.finish_game_dock(false);
            return true;
        }
        if !self.game_window(fg) || self.docks.is_empty() {
            return false;
        }
        if self.apps.poll_running() {
            self.update_dock_model();
        }
        // The player may have switched apps while the running list was refreshed.
        if !win::is_foreground(fg) {
            return true;
        }
        let rc = self.display_of(fg);
        let i = self.mons.iter().position(|m| m.rc == rc).filter(|&i| i < self.docks.len()).unwrap_or(0);
        let dock = &mut self.docks[i];
        let h = dock.win.hwnd;
        let keep = self.games.keep && self.games.is_filled(fg)
            && unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s != QUNS_RUNNING_D3D_FULL_SCREEN);
        self.game_dock = Some(games::GameDock::new(fg, h, keep));
        dock.set_mode(DockMode::Invoked);
        if win::focus(h) {
            unsafe { let _ = SetFocus(Some(h)); }
        }
        self.check_fullscreen();
        true
    }

    fn finish_game_dock(&mut self, minimize: bool) {
        if let Some(game) = self.game_dock.take().and_then(|s| s.target()) {
            if minimize {
                if !win::minimized(game) {
                    win::window_op(game, "minimize");
                }
            } else {
                win::focus(game);
            }
        }
        self.check_fullscreen();
    }

    fn game_window(&mut self, h: HWND) -> bool {
        if self.ours(h) || win::minimized(h) || !unsafe { IsWindowVisible(h) }.as_bool() {
            return false;
        }
        let ex = unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32;
        ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0
            && win::class_name(h) != "#32770" && self.games.is_game(h)
    }

    fn check_fullscreen(&mut self) {
        let fg = unsafe { GetForegroundWindow() };
        let mut fs = vec![false; self.mons.len()];
        let mut playing = vec![false; self.mons.len()];
        let mut fg_rc = None;
        let session = self.game_dock.filter(|s| s.dock == fg || fg.is_invalid());
        if !self.ours(fg) && !win::minimized(fg)
            && !matches!(win::class_name(fg).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
        {
            let mut r = RECT::default();
            if unsafe { GetWindowRect(fg, &mut r) }.is_ok() {
                fg_rc = Some(r);
                if !self.games.list.is_empty() {
                    self.games.dress(fg, self.display_of(fg));
                }
                let game = self.game_window(fg);
                let style = unsafe { GetWindowLongW(fg, GWL_STYLE) } as u32;
                for (i, m) in self.mons.iter().enumerate() {
                    let mode = screen_mode(&r, &m.rc, game, style & WS_CAPTION.0 == WS_CAPTION.0);
                    playing[i] = mode == DockMode::Game;
                    fs[i] = mode != DockMode::Desktop;
                }
            }
        }
        let away: Vec<bool> = self.mons.iter().map(|m| fg_rc.map(|r| !on_display(&r, &m.rc)).unwrap_or(true)).collect();
        let held = (0..fs.len()).any(|i| !fs[i] && self.fullscreen_win[i] != 0);
        let front = if held {
            let rcs: Vec<RECT> = self.mons.iter().map(|m| m.rc).collect();
            wall::fullscreen_windows(&rcs)
        } else {
            vec![0; fs.len()]
        };
        let mut full = hold_fullscreen(&fs, &away, &front, fg.0 as isize, &mut self.fullscreen_win);
        for i in 0..full.len() {
            if full[i] && !fs[i] {
                playing[i] = self.game_window(HWND(front[i] as *mut _));
            }
            if self.docks.get(i).is_some_and(|d| session.is_some_and(|s| s.dock == d.win.hwnd)) {
                full[i] = true;
            }
        }
        let gaming = session.is_some() || playing.iter().any(|&p| p);
        if self.gaming != gaming {
            self.gaming = gaming;
            self.sync_hot();
            if gaming && self.idle.on {
                self.set_idle(false);
            }
            if let Some(w) = &self.wall {
                w.send(wall::Cmd::Gaming(gaming));
            }
        }
        for (i, b) in self.bars.iter_mut().enumerate() {
            b.win.show(!full[i]);
        }
        if full.first() == Some(&true) {
            self.banners.dismiss_all();
        }
        for (i, d) in self.docks.iter_mut().enumerate() {
            let mode = if session.is_some_and(|s| s.dock == d.win.hwnd) {
                DockMode::Invoked
            } else if playing[i] {
                DockMode::Game
            } else if full[i] {
                DockMode::Fullscreen
            } else {
                DockMode::Desktop
            };
            d.set_mode(mode);
        }
        self.fullscreen_mon = full;
    }

    fn paint(&mut self) -> bool {
        let mut painted = false;
        if self.lock.is_up() {
            let (imgs, icons) = (&mut self.imgs, &mut self.icons);
            self.lock.paint(&self.gpu, &self.st.svgs, &mut |p, r, k| match imgs.get(p.gpu, icons, k) {
                Some(i) => {
                    ui::art::draw_icon(p, i, r, &Default::default());
                    true
                }
                None => false,
            });
            painted = true;
        }
        painted |= self.hud.paint(&self.gpu, &self.st);
        if self.covered {
            if painted {
                self.gpu.end_frame();
            }
            return painted;
        }
        painted |= self.card.paint(&self.gpu, &self.st);
        painted |= self.paint_bagley();
        for b in &mut self.bars {
            if b.win.dirty && b.win.shown {
                b.paint(&self.gpu, &self.st);
                if let (0, Some(t), Some(m)) = (b.mon, &self.tray, self.mons.first()) {
                    t.set_bar(RECT { bottom: b.bottom(), ..m.rc });
                    t.placed(&b.places(&self.st.extras));
                }
                painted = true;
            }
        }
        for d in &mut self.docks {
            if d.win.dirty && d.win.shown {
                d.paint(&self.gpu, &self.st, &mut self.imgs, &mut self.icons);
                painted = true;
            }
        }
        if self.popup.win.dirty && self.popup.win.shown {
            self.popup.paint(&self.gpu, &self.st);
            painted = true;
        }
        if self.spot.win.dirty && self.spot.win.shown {
            self.spot.paint(&self.gpu, &self.st, &self.apps, &mut self.imgs, &mut self.icons);
            painted = true;
        }
        if self.pad.win.dirty && self.pad.win.shown {
            self.pad.paint(&self.gpu, &self.st, &mut self.imgs, &mut self.icons);
            painted = true;
        }
        if self.tip.win.dirty && self.tip.win.shown {
            self.tip.paint(&self.gpu, self.st.dark);
            painted = true;
        }
        if self.widgets.paint(&self.gpu, &self.st) {
            painted = true;
        }
        if self.banners.win.dirty && self.banners.win.shown {
            self.banners.paint(&self.gpu, &self.st, &mut self.imgs, &mut self.icons, now());
            painted = true;
        }
        if painted {
            self.gpu.end_frame();
        }
        painted
    }
}

/// Read an image file into small BGRA pixels (for the glass backdrop).
pub fn load_pixels(gpu: &Gpu, path: &str, max_w: u32) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Graphics::Imaging::*;
    if path.is_empty() {
        return None;
    }
    unsafe {
        let p = crate::util::WStr::new(path);
        let dec = gpu.wic.CreateDecoderFromFilename(p.pcwstr(), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).ok()?;
        let tw = w.min(max_w).max(1);
        let th = ((h as f32 * tw as f32 / w as f32).round() as u32).max(1);
        let sc = gpu.wic.CreateBitmapScaler().ok()?;
        sc.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant).ok()?;
        let conv = gpu.wic.CreateFormatConverter().ok()?;
        conv.Initialize(&sc, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
        let mut px = vec![0u8; (tw * th * 4) as usize];
        conv.CopyPixels(std::ptr::null(), tw * 4, &mut px).ok()?;
        Some((tw, th, px))
    }
}

fn pods_opts(s: &Settings) -> airpods::Opts {
    let on = |k: &str| s.get(k).as_bool().unwrap_or(true);
    airpods::Opts { card: on("airpods.card"), ear_pause: on("airpods.earPause"), low_battery: on("airpods.lowBattery") }
}

fn set_login_item(on: bool) {
    use windows::Win32::System::Registry::*;
    if session::sandbox() {
        return;
    }
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"), Some(0), KEY_READ | KEY_WRITE, &mut key).is_err() {
            return;
        }
        let name = w!("Mac Desktop (native)");
        if on {
            let exe = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
            let val = crate::util::wide(&format!("\"{exe}\" --login"));
            let bytes = std::slice::from_raw_parts(val.as_ptr() as *const u8, val.len() * 2);
            let _ = RegSetValueExW(key, name, Some(0), REG_SZ, Some(bytes));
        } else {
            let _ = RegDeleteValueW(key, name);
        }
        let _ = RegCloseKey(key);
    }
}

/// The taskbar as it was before the program hid it, when it could not start (after a
/// driver reset its predecessor left it hidden).
pub fn give_back_taskbar() {
    let mut s = Settings::load();
    if s.bool("_taskbar.hiddenByUs") {
        let orig = s.f("_taskbar.originalState", 2.0) as u32;
        win::taskbar_set_state(orig);
        win::taskbar_show(true);
        s.set("_taskbar", json!({ "hiddenByUs": false, "originalState": orig }));
        s.save_now();
    }
}

/// Send the running copy a message.
pub fn tell(msg: u32) -> bool {
    unsafe {
        match FindWindowW(w!("MacDesktopUI"), w!("Mac Desktop")) {
            Ok(h) => PostMessageW(Some(h), WM_APP + msg, WPARAM(0), LPARAM(0)).is_ok(),
            _ => false,
        }
    }
}

/// One copy at a time: a second start just opens Launchpad in the first. (At the sign-in
/// Windows starts us in two ways, and the later one has nothing to do.)
pub fn single_instance(quit: bool, login: bool) -> bool {
    unsafe {
        let _ = CreateMutexW(None, true, w!("Local\\MacDesktopNative"));
        if GetLastError() == ERROR_ALREADY_EXISTS || quit {
            if quit || !login {
                tell(if quit { M_QUIT } else { M_WINKEY });
            }
            return false;
        }
    }
    true
}
