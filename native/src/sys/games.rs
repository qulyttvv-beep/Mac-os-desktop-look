// Game detection is passive. Never change a game's frame, pointer or minimized state
// just because it gained or lost focus. Display changes and Alt+Tab are the game's to
// handle. Only the Window menu requests borderless mode, and only Win opens the Dock.
use std::path::Path;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};

use windows::Win32::Foundation::*;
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
    let tools = [
        r"\launcher\", r"\engine\binaries\", r"\launcher.exe", r"\crashreport",
        r"\lossless scaling\", r"\wallpaper_engine\", r"\blender\", r"\steamvr\",
    ];
    LIBRARIES.iter().any(|l| e.contains(l)) && !tools.iter().any(|n| e.contains(n))
}

/// A Dock opened explicitly with Win. An HWND can be reused after a game exits.
#[derive(Clone, Copy)]
pub struct GameDock {
    pub dock: HWND,
    game: HWND,
    pid: u32,
    restore_until: Option<f64>,
}

impl GameDock {
    pub fn new(game: HWND, dock: HWND, keep_filled: bool) -> Self {
        Self {
            dock,
            game,
            pid: win::pid_of(game),
            // Only a window we converted ourselves can be brought back without
            // guessing its display mode. At most once, while opening this Dock.
            restore_until: keep_filled.then(|| now() + 0.6),
        }
    }

    pub fn target(&self) -> Option<HWND> {
        (self.pid != 0 && win::pid_of(self.game) == self.pid).then_some(self.game)
    }

    pub fn update(&mut self, t: f64, fg: HWND) -> bool {
        let Some(g) = self.target() else { return false };
        if fg != self.dock {
            return fg.is_invalid();
        }
        if let Some(deadline) = self.restore_until {
            if t > deadline || minimized_on_purpose(g) {
                self.restore_until = None;
            } else if win::minimized(g) {
                self.restore_until = None;
                unsafe {
                    let _ = ShowWindowAsync(g, SW_SHOWNOACTIVATE);
                }
            }
        }
        true
    }
}

fn base(exe: &str) -> String {
    exe.rsplit('\\').next().unwrap_or("").to_lowercase()
}

fn window_rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    r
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

struct Filled {
    h: isize,
    pid: u32,
    style: isize,
    ex: isize,
    rect: RECT,
}

#[derive(Default)]
pub struct Games {
    pub keep: bool,
    /// programs (exe names) whose window fills the display whatever its size
    pub list: Vec<String>,
    filled: Vec<Filled>,
    known: Vec<(String, bool)>,
}

impl Games {
    pub fn is_filled(&self, h: HWND) -> bool {
        self.filled.iter().any(|f| f.h == h.0 as isize && f.pid == win::pid_of(h))
    }
    pub fn listed(&self, h: HWND) -> bool {
        let b = base(&win::proc_info(win::pid_of(h)).0);
        !b.is_empty() && self.list.contains(&b)
    }

    /// Whether `h` belongs to a game: from a game library, made with Unity, or on the list.
    pub fn is_game(&mut self, h: HWND) -> bool {
        if matches!(win::class_name(h).as_str(), "UnityWndClass" | "MTFramework" | "RE_ENGINE") {
            return true;
        }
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
        if self.list.is_empty() || !self.listed(h) || rc.right <= rc.left || rc.bottom <= rc.top {
            return;
        }
        self.filled.retain(|f| win::pid_of(HWND(f.h as *mut _)) == f.pid);
        unsafe {
            let st = GetWindowLongPtrW(h, GWL_STYLE) as u32;
            if st & WS_CAPTION.0 != WS_CAPTION.0 || st & WS_VISIBLE.0 == 0 || IsIconic(h).as_bool() || IsHungAppWindow(h).as_bool() {
                return;
            }
            let mut c = RECT::default();
            let _ = GetClientRect(h, &mut c);
            // Leave splash screens and dialogs alone.
            if c.right < 640 || c.bottom < 360 || win::class_name(h) == "#32770" {
                return;
            }
            // Apply the user's choice once per window. If the game changes
            // modes later, do not fight it by rewriting the style every second.
            if self.is_filled(h) {
                return;
            }
            self.filled.push(Filled {
                h: h.0 as isize, pid: win::pid_of(h), style: st as isize,
                ex: GetWindowLongPtrW(h, GWL_EXSTYLE), rect: window_rect(h),
            });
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
            if let Some(i) = self.filled.iter().position(|f| f.h == h.0 as isize && f.pid == win::pid_of(h)) {
                unfill(&self.filled.remove(i));
            }
        } else {
            self.list.push(b);
            self.filled.retain(|f| f.h != h.0 as isize);
            self.dress(h, rc);
        }
        self.list.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_games() {
        assert!(in_library(r"C:\Program Files (x86)\Steam\steamapps\common\Resident Evil 5\re5dx9.exe"));
        assert!(!in_library(r"C:\Steam\steamapps\common\Blender\blender.exe"));
        assert!(!in_library(r"C:\Steam\steamapps\common\Lossless Scaling\LosslessScaling.exe"));
        assert!(!in_library(r"C:\Program Files\Google\Chrome\Application\chrome.exe"));
        assert!(!in_library(r"C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe"));
        assert!(!in_library(r"C:\Program Files\Epic Games\UE_5.6\Engine\Binaries\Win64\UnrealEditor.exe"));
        assert!(!in_library(r"C:\Program Files (x86)\Steam\steamapps\common\Resident Evil 5\Launcher.exe"));
        assert!(in_library(r"D:\SteamLibrary\steamapps\common\Some Game\SomeGame\Binaries\Win64\SomeGame-Win64-Shipping.exe"));
        assert!(in_library(r"C:\Program Files (x86)\Steam\steamapps\common\RESIDENT EVIL 2  BIOHAZARD RE2\re2.exe"));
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
            let top = mk(WS_EX_TOPMOST | WS_EX_NOACTIVATE, w!("Dock"), 200, 100);
            let topmost = |h| GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            let rc = RECT { left: 0, top: 0, right: 800, bottom: 600 };
            let me = base(&win::proc_info(std::process::id()).0);
            let mut g = Games { keep: true, ..Default::default() };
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
            assert!(g.is_filled(game));
            let t = now();
            // The Dock opens only by request. A native game that minimizes on
            // losing focus must never be dragged back on screen.
            let mut native = GameDock::new(game, top, false);
            let _ = ShowWindow(game, SW_MINIMIZE);
            assert!(native.update(t, top));
            pump(100);
            assert!(win::minimized(game));
            assert!(!native.update(t, other));
            let _ = ShowWindow(game, SW_RESTORE);

            // With explicit borderless mode, keep the game up only on opening
            // the Dock. A later minimize wins even inside the grace period.
            let mut dock = GameDock::new(game, top, g.keep && g.is_filled(game));
            let _ = ShowWindow(game, SW_MINIMIZE);
            assert!(dock.update(now(), top));
            pump(120);
            assert!(!win::minimized(game) && !topmost(game));
            assert_eq!(window_rect(game), rc);
            let _ = ShowWindow(game, SW_MINIMIZE);
            assert!(dock.update(now(), top));
            pump(100);
            assert!(win::minimized(game));
            let _ = ShowWindow(game, SW_RESTORE);

            let mut dock = GameDock::new(game, top, true);
            win::window_op(other, "minimize");
            win_combo(0x09);
            assert!(!minimized_on_purpose(game));
            win::window_op(game, "minimize");
            assert!(dock.update(now(), top));
            pump(100);
            assert!(win::minimized(game));
            let _ = ShowWindow(game, SW_RESTORE);
            DOWN_AT.store(0, Ordering::Relaxed);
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
            assert_eq!(dock.target(), None);
            assert!(!dock.update(now(), top));
            let _ = DestroyWindow(other);
            let _ = DestroyWindow(top);
            drop(th);
        }
    }
}
