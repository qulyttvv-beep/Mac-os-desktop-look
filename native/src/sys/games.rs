// Games that stay on their display while you use another window ("Keep games on screen").
// All from outside: window styles, the focus and the pointer's limits. Nothing is put into
// the game, so anti-cheat has nothing to find.
//
//  - A windowed game as big as its display loses its frame and fills it (full screen to the
//    eye, but an ordinary window: nothing happens to it when another app gets the focus).
//  - A game that minimizes itself when it loses the focus comes back, behind the window you
//    went to. Not one in exclusive full screen: it cannot draw then, so you are told which
//    setting to change.
//  - The Windows key in a game lets go of the mouse and goes to the app on the other
//    display. A click on the game goes back.
use std::path::Path;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::win;
use crate::util::now;

/// When something was last minimized on purpose (ms), and the window (0 = all of them).
/// A game that was stays down.
static DOWN_AT: AtomicU64 = AtomicU64::new(0);
static DOWN: AtomicIsize = AtomicIsize::new(0);
/// `h` is being minimized from the Dock or a menu.
pub fn minimizing(h: HWND) {
    DOWN.store(h.0 as isize, Ordering::Relaxed);
    DOWN_AT.store((now() * 1000.0) as u64, Ordering::Relaxed);
}
/// The key `vk` went down with the Windows key: D, M and Down minimize. The others (Win+Tab,
/// Win+1...) only go to another window.
pub fn win_combo(vk: u32) {
    if matches!(vk, 0x44 | 0x4d | 0x28) {
        minimizing(HWND::default());
    }
}
fn minimized_on_purpose(h: HWND) -> bool {
    let (d, at) = (DOWN.load(Ordering::Relaxed), DOWN_AT.load(Ordering::Relaxed) as f64 / 1000.0);
    at > 0.0 && now() - at < 1.5 && (d == 0 || d == h.0 as isize)
}

/// Folders games are installed in, lower case.
const LIBRARIES: [&str; 8] = ["\\steamapps\\common\\", "\\epic games\\", "\\gog games\\", "\\gog galaxy\\games\\", "\\xboxgames\\", "\\ubisoft game launcher\\games\\", "\\ea games\\", "\\riot games\\"];

/// Not the launchers and game-making tools that live in the same folders (Unreal Editor is
/// in ...\Epic Games\UE_5.x\Engine\Binaries; a game made with it is in its own Binaries).
fn in_library(exe: &str) -> bool {
    let e = exe.to_lowercase();
    LIBRARIES.iter().any(|l| e.contains(l)) && !["\\launcher\\", "\\engine\\binaries\\", "\\launcher.exe"].iter().any(|n| e.contains(n))
}

/// Online games that watch for tampering: their windows are only touched when asked to.
const GUARDED: [&str; 6] = ["cs2.exe", "valorant-win64-shipping.exe", "league of legends.exe", "r5apex.exe", "rainbowsix.exe", "fortniteclient-win64-shipping.exe"];

/// What to do with the pointer in a game we made fill its display.
#[derive(Debug, PartialEq)]
enum Pointer {
    Keep, // hold it on the display
    Free, // let it go again
    Leave,
}
/// A hidden pointer steers the game and must not wander onto the other display, where a
/// click would take the focus away. A visible one (a menu) may go there.
fn pointer(hidden: bool, held_by_us: bool, held: bool) -> Pointer {
    match (hidden, held) {
        (true, false) => Pointer::Keep,
        (false, _) if held_by_us => Pointer::Free,
        _ => Pointer::Leave,
    }
}

fn base(exe: &str) -> String {
    exe.rsplit('\\').next().unwrap_or("").to_lowercase()
}

/// A framed window this size on a display `mw` x `mh` was meant to be full screen: the frame
/// and Windows' own limit cost it a little height.
fn meant_to_fill(cw: i32, ch: i32, mw: i32, mh: i32) -> bool {
    cw as f32 >= mw as f32 * 0.97 && ch as f32 >= mh as f32 * 0.92
}

fn window_rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    r
}

/// The middle of `r` is on the display `d`.
fn middle_on(r: &RECT, d: &RECT) -> bool {
    let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    x >= d.left && x < d.right && y >= d.top && y < d.bottom
}

/// `since` seconds after the focus left the game: is a pointer held on its display still the
/// game's doing? With the window in use on another display it is. On the same one it may be
/// that program's own (Unreal Editor playing, another game), which must keep it.
fn games_hold(since: f64, fg_beside: bool) -> bool {
    fg_beside || since < 0.5
}

fn inside(a: &RECT, b: &RECT) -> bool {
    a.left >= b.left && a.top >= b.top && a.right <= b.right && a.bottom <= b.bottom
}

/// Take the frame off `h` and lay it over `rc`. On its own thread: a game busy loading
/// answers late, and these calls wait for it.
fn fill(h: HWND, rc: RECT) {
    let h = h.0 as isize;
    let _ = std::thread::Builder::new().name("fill".into()).stack_size(256 * 1024).spawn(move || unsafe {
        let h = HWND(h as *mut _);
        let st = GetWindowLongPtrW(h, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        SetWindowLongPtrW(h, GWL_STYLE, (st & !(WS_CAPTION.0 | WS_THICKFRAME.0 | WS_MAXIMIZE.0)) as isize);
        SetWindowLongPtrW(h, GWL_EXSTYLE, (ex & !(WS_EX_DLGMODALFRAME.0 | WS_EX_CLIENTEDGE.0 | WS_EX_STATICEDGE.0 | WS_EX_WINDOWEDGE.0)) as isize);
        let _ = SetWindowPos(h, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    });
}

fn unfill(f: &Filled) {
    let (h, st, ex, r) = (f.h, f.style, f.ex, f.rect);
    let _ = std::thread::Builder::new().name("unfill".into()).stack_size(256 * 1024).spawn(move || unsafe {
        let h = HWND(h as *mut _);
        SetWindowLongPtrW(h, GWL_STYLE, st);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
        let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    });
}

/// Put `g` right behind `fg`, the window in use. Not behind the desktop (it would be gone),
/// nor behind one that is always on top, such as the Dock (it would become one too).
fn put_behind(g: HWND, fg: HWND) {
    unsafe {
        if fg.is_invalid() || GetWindowLongPtrW(fg, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 || matches!(win::class_name(fg).as_str(), "Progman" | "WorkerW") {
            return;
        }
        let _ = SetWindowPos(g, Some(fg), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS);
    }
}

struct Filled {
    h: isize,
    style: isize,
    ex: isize,
    rect: RECT,
    times: u32,
    last: f64,
}

#[derive(Default)]
pub struct Games {
    pub keep: bool,
    /// programs (exe names) whose window fills the display whatever its size
    pub list: Vec<String>,
    game: isize, // the game: the last one that was full screen with the focus
    rc: RECT,    // its display
    exclusive: bool,
    left_at: Option<f64>, // when the focus went elsewhere
    tries: u32,
    back_at: f64,
    let_go: bool, // minimized on purpose, or not ours to bring back
    back: bool,   // brought back, still to go behind the window in use
    held: bool,   // the pointer is held on the display by us
    clip_at: f64,
    filled: Vec<Filled>,
    known: Vec<(String, bool)>,
    told: Vec<String>,
    no_clip: bool, // tests: leave the real pointer alone
}

impl Games {
    pub fn game(&self) -> isize {
        self.game
    }
    pub fn is_filled(&self, h: HWND) -> bool {
        self.filled.iter().any(|f| f.h == h.0 as isize)
    }
    pub fn listed(&self, h: HWND) -> bool {
        let b = base(&win::proc_info(win::pid_of(h)).0);
        !b.is_empty() && self.list.contains(&b)
    }

    /// Whether `h` belongs to a game: from a game library, made with Unity, or on the list.
    pub fn is_game(&mut self, h: HWND) -> bool {
        let exe = win::proc_info(win::pid_of(h)).0;
        if exe.is_empty() {
            return false;
        }
        if self.list.contains(&base(&exe)) {
            return true;
        }
        if let Some(k) = self.known.iter().find(|k| k.0 == exe) {
            return k.1;
        }
        let g = in_library(&exe) || Path::new(&exe).parent().map(|d| d.join("UnityPlayer.dll").exists()).unwrap_or(false);
        self.known.push((exe, g));
        g
    }

    /// `h`, the front window, on the display `rc`: take its frame off if it is a game that
    /// should fill the display.
    pub fn dress(&mut self, h: HWND, rc: RECT) {
        let listed = self.listed(h);
        if !(self.keep || listed) || rc.right <= rc.left {
            return;
        }
        self.filled.retain(|f| win::alive(HWND(f.h as *mut _)));
        unsafe {
            let st = GetWindowLongPtrW(h, GWL_STYLE) as u32;
            if st & WS_CAPTION.0 != WS_CAPTION.0 || st & WS_VISIBLE.0 == 0 || IsIconic(h).as_bool() || (IsZoomed(h).as_bool() && !listed) || IsHungAppWindow(h).as_bool() {
                return;
            }
            let mut c = RECT::default();
            let _ = GetClientRect(h, &mut c);
            // not a launcher's little window
            let yes = if listed {
                c.right >= 640 && c.bottom >= 360
            } else {
                meant_to_fill(c.right, c.bottom, rc.right - rc.left, rc.bottom - rc.top) && self.is_game(h) && !GUARDED.contains(&base(&win::proc_info(win::pid_of(h)).0).as_str())
            };
            if !yes {
                return;
            }
            let t = now();
            if let Some(f) = self.filled.iter_mut().find(|f| f.h == h.0 as isize) {
                // some games put the frame back when they change the resolution; not forever
                if f.times >= 8 || t - f.last < 1.0 {
                    return;
                }
                f.times += 1;
                f.last = t;
            } else {
                self.filled.push(Filled { h: h.0 as isize, style: st as isize, ex: GetWindowLongPtrW(h, GWL_EXSTYLE), rect: window_rect(h), times: 1, last: t });
            }
        }
        fill(h, rc);
    }

    /// The menu's "Fill Screen Without Borders" for `h`: on (now and whenever the program
    /// runs) or off again. Returns the new list.
    pub fn toggle(&mut self, h: HWND, rc: RECT) -> Vec<String> {
        let b = base(&win::proc_info(win::pid_of(h)).0);
        if b.is_empty() || b == "explorer.exe" {
            return self.list.clone();
        }
        if let Some(i) = self.list.iter().position(|x| *x == b) {
            self.list.remove(i);
            if let Some(i) = self.filled.iter().position(|f| f.h == h.0 as isize) {
                unfill(&self.filled.remove(i));
            }
        } else {
            self.list.push(b);
            self.filled.retain(|f| f.h != h.0 as isize);
            self.dress(h, rc);
        }
        self.list.clone()
    }

    /// `h` is full screen on the display `rc` and has the focus (asked once a second).
    pub fn playing(&mut self, h: HWND, rc: RECT) {
        if !self.keep || !self.is_game(h) {
            return;
        }
        self.game = h.0 as isize;
        self.rc = rc;
        self.exclusive = unsafe { SHQueryUserNotificationState() }.map(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN).unwrap_or(false);
    }

    /// The game runs on and something else has the focus: look often enough.
    pub fn busy(&self, t: f64) -> bool {
        self.game != 0 && (t - self.clip_at < 2.0 || self.left_at.map(|l| t - l < 3.0).unwrap_or(false))
    }

    /// Every time round. `fg` has the focus now. Returns the game's name if it left the
    /// screen because it runs in exclusive full screen (once per game).
    pub fn tick(&mut self, t: f64, fg: HWND) -> Option<String> {
        if self.game == 0 {
            return None;
        }
        let g = HWND(self.game as *mut _);
        if !self.keep || !win::alive(g) {
            if self.held {
                self.release(t);
            }
            self.game = 0;
            self.filled.retain(|f| win::alive(HWND(f.h as *mut _)));
            return None;
        }
        if fg == g {
            self.left_at = None;
            self.tries = 0;
            self.let_go = false;
            self.back = false;
            if self.is_filled(g) {
                self.confine();
            }
            return None;
        }
        // the focus is nowhere for a moment while windows change places
        if fg.is_invalid() && self.left_at.is_none() {
            return None;
        }
        let left = *self.left_at.get_or_insert(t);
        if games_hold(t - left, !fg.is_invalid() && !middle_on(&window_rect(fg), &self.rc)) {
            self.release(t);
        }
        if !win::minimized(g) {
            // coming back put it in front of everything
            if std::mem::take(&mut self.back) {
                put_behind(g, fg);
            }
            return None;
        }
        if self.let_go {
            return None;
        }
        if t - left > 3.0 || minimized_on_purpose(g) || self.tries >= 2 {
            self.let_go = true;
            return None;
        }
        if self.exclusive {
            self.let_go = true;
            let exe = base(&win::proc_info(win::pid_of(g)).0);
            if self.told.contains(&exe) {
                return None;
            }
            self.told.push(exe.clone());
            let name = win::title(g);
            return Some(if name.is_empty() { exe } else { name });
        }
        if !self.back {
            self.back = true;
            self.back_at = t;
            self.tries += 1;
            unsafe {
                let _ = ShowWindowAsync(g, SW_SHOWNOACTIVATE);
            }
            put_behind(g, fg);
        } else if t - self.back_at > 0.5 {
            self.back = false; // it did not come, or went down again: once more
        }
        None
    }

    fn confine(&mut self) {
        if self.no_clip {
            return;
        }
        unsafe {
            let mut c = RECT::default();
            if GetClipCursor(&mut c).is_err() {
                return;
            }
            match pointer(win::pointer_hidden(), self.held, inside(&c, &self.rc)) {
                Pointer::Keep => self.held = ClipCursor(Some(&self.rc)).is_ok(),
                Pointer::Free => {
                    let _ = ClipCursor(None);
                    self.held = false;
                }
                Pointer::Leave => {}
            }
        }
    }

    /// Let the pointer off the game's display; some games lock it again without the focus.
    fn release(&mut self, t: f64) {
        self.held = false;
        if self.no_clip {
            return;
        }
        unsafe {
            let mut c = RECT::default();
            if GetClipCursor(&mut c).is_ok() && inside(&c, &self.rc) {
                let _ = ClipCursor(None);
                self.clip_at = t;
            }
        }
    }

    /// The Windows key in the game: the mouse is free, and the app in front on another
    /// display has the focus (the desktop if there is none).
    pub fn leave(&mut self) {
        let g = HWND(self.game as *mut _);
        let pid = win::pid_of(g);
        let to = win::list_app_windows().into_iter().find(|w| w.pid != pid && !w.minimized && !middle_on(&window_rect(w.hwnd), &self.rc));
        let to = to.map(|w| w.hwnd).or_else(|| unsafe { FindWindowW(windows::core::w!("Progman"), windows::core::PCWSTR::null()).ok() });
        if let Some(h) = to {
            win::focus(h);
        }
        self.release(now());
    }

    /// Quitting: the pointer is nobody's prisoner.
    pub fn stop(&mut self) {
        if self.held {
            self.release(now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_games() {
        assert!(in_library(r"C:\Program Files (x86)\Steam\steamapps\common\Resident Evil 5\re5dx9.exe"));
        assert!(!in_library(r"C:\Program Files\Google\Chrome\Application\chrome.exe"));
        assert!(!in_library(r"C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe"));
        assert!(!in_library(r"C:\Program Files\Epic Games\UE_5.6\Engine\Binaries\Win64\UnrealEditor.exe"));
        assert!(!in_library(r"C:\Program Files (x86)\Steam\steamapps\common\Resident Evil 5\Launcher.exe"));
        assert!(in_library(r"D:\SteamLibrary\steamapps\common\Some Game\SomeGame\Binaries\Win64\SomeGame-Win64-Shipping.exe"));
        // 2560x1440 asked for, cut by the frame and Windows' limit; a 1080p window; maximized-like
        assert!(meant_to_fill(2560, 1440, 2560, 1440) && meant_to_fill(2560, 1421, 2560, 1440));
        assert!(!meant_to_fill(1920, 1080, 2560, 1440) && !meant_to_fill(2560, 1300, 2560, 1440));
    }

    #[test]
    fn holds_only_a_hidden_pointer() {
        assert_eq!(pointer(true, false, false), Pointer::Keep); // playing, nobody holds it
        assert_eq!(pointer(true, true, true), Pointer::Leave); // already held
        assert_eq!(pointer(true, true, false), Pointer::Keep); // the game let it go
        assert_eq!(pointer(false, true, true), Pointer::Free); // a menu came up
        assert_eq!(pointer(false, false, true), Pointer::Leave); // the game's own hold
        assert_eq!(pointer(false, false, false), Pointer::Leave);
    }

    #[test]
    fn leaves_other_programs_their_pointer() {
        let left = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
        let beside = |r: &RECT| !middle_on(r, &left);
        let editor = RECT { left: 472, top: 253, right: 2088, bottom: 1192 };
        let chat = RECT { left: 2560, top: 28, right: 5120, bottom: 1440 };
        assert!(games_hold(0.1, beside(&editor)) && !games_hold(5.0, beside(&editor)));
        assert!(games_hold(0.1, beside(&chat)) && games_hold(60.0, beside(&chat)));
    }

    unsafe extern "system" fn wp(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        DefWindowProcW(h, m, w, l)
    }

    /// The whole life of a game window, on a desktop of its own that is never on screen.
    #[test]
    fn keeps_a_game_on_screen() {
        use windows::core::w;
        use windows::Win32::System::StationsAndDesktops::*;
        unsafe {
            let d = CreateDesktopW(w!("MacDesktopGameTest"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None).unwrap();
            SetThreadDesktop(d).unwrap();
            let wc = WNDCLASSW { lpfnWndProc: Some(wp), lpszClassName: w!("FakeGame"), ..Default::default() };
            RegisterClassW(&wc);
            let mk = |ex, t, w, h| CreateWindowExW(ex, w!("FakeGame"), t, WS_OVERLAPPEDWINDOW | WS_VISIBLE, 40, 40, w, h, None, None, None, None).unwrap();
            let pump = |ms: u64| {
                let t0 = std::time::Instant::now();
                let mut m = MSG::default();
                while t0.elapsed().as_millis() < ms as u128 {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            };
            // the game has a thread of its own, as another program does
            let (tx, rx) = std::sync::mpsc::channel();
            let desk = d.0 as isize;
            let th = std::thread::spawn(move || {
                SetThreadDesktop(HDESK(desk as *mut _)).unwrap();
                let h = CreateWindowExW(Default::default(), w!("FakeGame"), w!("Fake Game"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 40, 40, 816, 639, None, None, None, None).unwrap();
                tx.send(h.0 as isize).unwrap();
                let mut m = MSG::default();
                while IsWindow(Some(h)).as_bool() && GetMessageW(&mut m, None, 0, 0).as_bool() {
                    DispatchMessageW(&m);
                }
            });
            let game = HWND(rx.recv().unwrap() as *mut _);
            let other = mk(Default::default(), w!("Other"), 300, 200);
            let top = mk(WS_EX_TOPMOST, w!("Dock"), 200, 100);
            // `b` is the next visible window below `a`
            let behind = |a: HWND, b: HWND| {
                let mut n = GetWindow(a, GW_HWNDNEXT).unwrap_or_default();
                while !n.is_invalid() && !IsWindowVisible(n).as_bool() {
                    n = GetWindow(n, GW_HWNDNEXT).unwrap_or_default();
                }
                n == b
            };
            let topmost = |h| GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            let rc = RECT { left: 0, top: 0, right: 800, bottom: 600 };
            let me = base(&win::proc_info(std::process::id()).0);
            let mut g = Games { keep: true, no_clip: true, ..Default::default() };
            // the size of the display, but no game: left alone
            g.dress(game, rc);
            pump(150);
            assert!(GetWindowLongPtrW(game, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0);
            // on the list: no frame, over the whole display
            let before = window_rect(game);
            assert_eq!(g.toggle(game, rc), vec![me]);
            pump(300);
            assert!(GetWindowLongPtrW(game, GWL_STYLE) as u32 & WS_CAPTION.0 != WS_CAPTION.0);
            assert_eq!(window_rect(game), rc);
            g.playing(game, rc);
            assert_eq!(g.game(), game.0 as isize);
            g.exclusive = false;
            // another window gets the focus and the game minimizes itself: it comes back
            let t = now();
            assert!(g.tick(t, game).is_none());
            let _ = ShowWindow(game, SW_MINIMIZE);
            assert!(g.tick(t + 0.1, other).is_none() && g.busy(t + 0.1));
            pump(200);
            assert!(!win::minimized(game));
            assert_eq!(window_rect(game), rc);
            g.tick(t + 0.4, other);
            pump(100);
            assert!(behind(other, game));
            // the same with the Dock in use: back, and not always on top like it
            g.tick(t + 0.5, game);
            let _ = ShowWindow(game, SW_MINIMIZE);
            g.tick(t + 0.6, top);
            pump(200);
            g.tick(t + 0.9, top);
            pump(100);
            assert!(!win::minimized(game) && !topmost(game));
            // back in the game, then minimized from the Dock: it stays down
            g.tick(t + 1.0, game);
            win::window_op(other, "minimize"); // another window's button says nothing about it
            assert!(!minimized_on_purpose(game));
            win_combo(0x09); // nor does Win+Tab
            assert!(!minimized_on_purpose(game));
            win::window_op(game, "minimize");
            g.tick(t + 1.1, other);
            pump(200);
            assert!(win::minimized(game));
            let _ = ShowWindow(game, SW_RESTORE);
            // one in exclusive full screen is not brought back; its name comes once
            DOWN_AT.store(0, Ordering::Relaxed);
            g.tick(t + 2.0, game);
            g.exclusive = true;
            let _ = ShowWindow(game, SW_MINIMIZE);
            assert_eq!(g.tick(t + 3.0, other).as_deref(), Some("Fake Game"));
            assert!(g.tick(t + 3.1, other).is_none());
            pump(100);
            assert!(win::minimized(game));
            let _ = ShowWindow(game, SW_RESTORE);
            // off the list: the window as it was
            assert!(g.toggle(game, rc).is_empty());
            pump(300);
            assert_eq!(window_rect(game), before);
            // maximized first, then put on the list: fills the display too
            let _ = ShowWindow(game, SW_MAXIMIZE);
            pump(100);
            g.toggle(game, rc);
            pump(300);
            assert!(!IsZoomed(game).as_bool());
            assert_eq!(window_rect(game), rc);
            // closed: forgotten
            let _ = SendMessageW(game, WM_CLOSE, None, None);
            g.tick(t + 4.0, other);
            assert_eq!(g.game(), 0);
            let _ = DestroyWindow(other);
            let _ = DestroyWindow(top);
            drop(th);
        }
    }
}
