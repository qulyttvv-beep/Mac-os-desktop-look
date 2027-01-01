// Windows of other apps (what the taskbar would show), focusing, window operations,
// synthetic keys, app bars, the Windows taskbar, power and the Recycle Bin.
use std::collections::HashMap;
use std::sync::Mutex;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Shutdown::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::util::{from_wide, WStr};

const SKIP_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "XamlExplorerHostIslandWindow",
    "NotifyIconOverflowWindow",
    "Shell_InputSwitchTopLevelWindow",
    "ForegroundStaging",
    "MultitaskingViewFrame",
    "TaskManagerWindow_hidden",
];
const SKIP_EXES: &[&str] = &[
    "textinputhost.exe",
    "shellexperiencehost.exe",
    "searchhost.exe",
    "searchapp.exe",
    "startmenuexperiencehost.exe",
    "lockapp.exe",
    "applicationframehost.exe",
    "widgets.exe",
    "shellhost.exe",
];

#[derive(Clone, Debug)]
pub struct AppWin {
    pub hwnd: HWND,
    pub pid: u32,
    pub cls: String,
    pub exe: String,
    pub base: String,
    /// the package the program comes in (Store apps)
    pub aumid: String,
    /// the id the program put on this window (see ident.rs)
    pub wid: String,
    pub title: String,
    pub minimized: bool,
    /// on another virtual desktop
    pub elsewhere: bool,
}
unsafe impl Send for AppWin {}

pub fn class_name(h: HWND) -> String {
    let mut b = [0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
pub fn title(h: HWND) -> String {
    unsafe {
        let n = GetWindowTextLengthW(h);
        if n <= 0 {
            return String::new();
        }
        let mut b = vec![0u16; n as usize + 2];
        let k = GetWindowTextW(h, &mut b);
        String::from_utf16_lossy(&b[..k.max(0) as usize])
    }
}
pub fn pid_of(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}
/// Whether something keeps a visible window out of sight: 0 nothing, 1 the app itself, 2 the
/// shell (it is on another virtual desktop, or a Store app that sleeps).
fn cloak(h: HWND) -> u32 {
    let mut c = 0u32;
    unsafe {
        if DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut c as *mut u32 as _, 4).is_err() {
            c = 0;
        }
    }
    c
}
pub fn cloaked(h: HWND) -> bool {
    cloak(h) != 0
}

struct Proc {
    exe: String,
    aumid: String,
    t: f64,
}
static PROCS: Mutex<Option<HashMap<u32, Proc>>> = Mutex::new(None);

#[link(name = "kernel32")]
extern "system" {
    fn GetApplicationUserModelId(h: HANDLE, len: *mut u32, buf: *mut u16) -> i32;
}

/// (exe path, AppUserModelID) of a process; cached for 30 s.
pub fn proc_info(pid: u32) -> (String, String) {
    let now = crate::util::now();
    let mut g = PROCS.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    if let Some(p) = m.get(&pid) {
        if now - p.t < 30.0 {
            return (p.exe.clone(), p.aumid.clone());
        }
    }
    let (mut exe, mut aumid) = (String::new(), String::new());
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 1040];
            let mut size = buf.len() as u32;
            if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut size).is_ok() {
                exe = String::from_utf16_lossy(&buf[..size as usize]);
            }
            let mut ab = [0u16; 520];
            let mut alen = ab.len() as u32;
            if GetApplicationUserModelId(h, &mut alen, ab.as_mut_ptr()) == 0 {
                aumid = from_wide(&ab);
            }
            let _ = CloseHandle(h);
        }
    }
    if m.len() > 500 {
        m.retain(|_, v| now - v.t < 30.0);
    }
    m.insert(pid, Proc { exe: exe.clone(), aumid: aumid.clone(), t: now });
    (exe, aumid)
}

unsafe extern "system" fn enum_child_pid(h: HWND, lp: LPARAM) -> BOOL {
    let st = &mut *(lp.0 as *mut (u32, u32));
    let p = pid_of(h);
    if p != 0 && p != st.0 {
        st.1 = p;
        return FALSE;
    }
    TRUE
}

pub fn describe(h: HWND) -> AppWin {
    let mut pid = pid_of(h);
    let mut frame = 0;
    let cls = class_name(h);
    if cls == "ApplicationFrameWindow" {
        let mut st = (pid, 0u32);
        unsafe {
            let _ = EnumChildWindows(Some(h), Some(enum_child_pid), LPARAM(&mut st as *mut _ as isize));
        }
        frame = pid;
        if let Some(p) = super::ident::frame_app(h, (st.1 != 0).then_some(st.1)) {
            pid = p;
        }
    }
    let (mut exe, mut aumid) = proc_info(pid);
    let wid = super::ident::window_id(h);
    if pid == frame {
        // the app in it is not known: at least its name is on the frame, and not the host's
        exe = String::new();
        aumid = wid.clone();
    }
    let base = exe.rsplit('\\').next().unwrap_or("").to_lowercase();
    AppWin { hwnd: h, pid, cls, exe, base, aumid, wid, title: String::new(), minimized: false, elsewhere: false }
}

unsafe extern "system" fn enum_apps(h: HWND, lp: LPARAM) -> BOOL {
    let out = &mut *(lp.0 as *mut Vec<AppWin>);
    if !IsWindowVisible(h).as_bool() {
        return TRUE;
    }
    let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
    let style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
    let owned = GetWindow(h, GW_OWNER).map(|o| !o.is_invalid()).unwrap_or(false);
    let c = cloak(h);
    if !app_style(ex, owned) || c & 1 != 0 {
        return TRUE;
    }
    let t = title(h);
    if t.is_empty() {
        // some programs never name their window; what else has no name is no window to look at
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        let big = IsIconic(h).as_bool() || (r.right - r.left >= 160 && r.bottom - r.top >= 120);
        if !big || (ex & WS_EX_APPWINDOW.0 == 0 && style & WS_CAPTION.0 != WS_CAPTION.0) {
            return TRUE;
        }
    }
    if SKIP_CLASSES.contains(&class_name(h).as_str()) || (c != 0 && !super::ident::elsewhere(h)) {
        return TRUE;
    }
    let mut d = describe(h);
    if d.pid == GetCurrentProcessId() || (d.exe.is_empty() && d.aumid.is_empty()) || SKIP_EXES.contains(&d.base.as_str()) {
        return TRUE;
    }
    d.title = t;
    d.minimized = IsIconic(h).as_bool();
    d.elsewhere = c != 0;
    out.push(d);
    TRUE
}

/// Whether the taskbar would show a window with this extended style: WS_EX_APPWINDOW asks for
/// it whatever else is set. A layer that lets every click through (an overlay) is not one.
fn app_style(ex: u32, owned: bool) -> bool {
    if ex & WS_EX_LAYERED.0 != 0 && ex & WS_EX_TRANSPARENT.0 != 0 {
        return false;
    }
    ex & WS_EX_APPWINDOW.0 != 0 || (!owned && ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0)
}

/// Top-level app windows, front to back, roughly what the Windows taskbar shows.
pub fn list_app_windows() -> Vec<AppWin> {
    let mut v = vec![];
    unsafe {
        let _ = EnumWindows(Some(enum_apps), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

pub fn foreground() -> Option<AppWin> {
    unsafe {
        let h = GetForegroundWindow();
        if h.is_invalid() {
            return None;
        }
        let mut d = describe(h);
        d.title = title(h);
        Some(d)
    }
}

/// The picture a window has in its title bar, the largest: w, h, straight-alpha BGRA. Asks the
/// program, so not for the UI thread.
pub fn window_icon(h: HWND) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let ask = |k: u32| {
            let mut r = 0usize;
            SendMessageTimeoutW(h, WM_GETICON, WPARAM(k as usize), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 200, Some(&mut r));
            r
        };
        let mut i = ask(ICON_BIG);
        for next in [GetClassLongPtrW(h, GCLP_HICON), ask(ICON_SMALL2), ask(ICON_SMALL), GetClassLongPtrW(h, GCLP_HICONSM)] {
            if i != 0 {
                break;
            }
            i = next;
        }
        if i == 0 {
            return None;
        }
        super::icons::icon_pixels(HICON(i as *mut _))
    }
}

/// The program does not answer its window any more.
pub fn hung(h: HWND) -> bool {
    unsafe { IsHungAppWindow(h).as_bool() }
}

/// Wait until a program has ended, at most `ms`.
pub fn wait_for_exit(pid: u32, ms: u32) {
    unsafe {
        if let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(p, ms);
            let _ = CloseHandle(p);
        }
    }
}

/// End a program at once (Force Quit). False: Windows does not let us (it runs as
/// administrator).
pub fn kill(pid: u32) -> bool {
    if pid == 0 || pid == std::process::id() {
        return false;
    }
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_TERMINATE, false, pid) else { return false };
        let ok = TerminateProcess(p, 1).is_ok();
        let _ = CloseHandle(p);
        ok
    }
}

pub fn alive(h: HWND) -> bool {
    unsafe { !h.is_invalid() && IsWindow(Some(h)).as_bool() }
}
pub fn minimized(h: HWND) -> bool {
    unsafe { IsIconic(h).as_bool() }
}

fn key(vk: u16, up: bool) {
    let ext = matches!(vk, 0x21..=0x28 | 0x2e | 0x5b | 0xad..=0xb3);
    let mut flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    if ext {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let inp = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
    unsafe { SendInput(&[inp], std::mem::size_of::<INPUT>() as i32) };
}

/// Put `text` on the clipboard.
pub fn set_clipboard(text: &str) -> bool {
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    let w: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let mut ok = false;
        if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2) {
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                let _ = GlobalUnlock(h);
                // CF_UNICODETEXT; the clipboard owns the memory from here
                ok = SetClipboardData(13, Some(HANDLE(h.0))).is_ok();
            }
        }
        let _ = CloseClipboard();
        ok
    }
}

/// The text on the clipboard.
pub fn get_clipboard() -> Option<String> {
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    unsafe {
        OpenClipboard(None).ok()?;
        let s = (|| {
            let h = HGLOBAL(GetClipboardData(13).ok()?.0);
            let p = GlobalLock(h) as *const u16;
            if p.is_null() {
                return None;
            }
            let most = (GlobalSize(h) / 2).min(4096);
            let w = std::slice::from_raw_parts(p, most);
            let s = String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(most)]);
            let _ = GlobalUnlock(h);
            Some(s)
        })();
        let _ = CloseClipboard();
        s
    }
}

/// Whether `h` is the active window right now.
pub fn is_foreground(h: HWND) -> bool {
    unsafe { GetForegroundWindow() == h }
}

/// Bring `h` to the front, out of the Dock if it is minimized.
/// The window takes messages right now. (IsHungAppWindow only says so after five seconds, and
/// whoever shows or hides a window waits for its program.)
fn answers(h: HWND) -> bool {
    unsafe {
        let mut r = 0usize;
        SetLastError(WIN32_ERROR(0));
        SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 100, Some(&mut r)).0 != 0 || GetLastError() == ERROR_ACCESS_DENIED
    }
}

pub fn focus(h: HWND) -> bool {
    if !alive(h) {
        return false;
    }
    unsafe {
        // A game may still be loading. Do not join its input queue or wait on
        // a synchronous restore while the shell owns the user's task switcher.
        if !answers(h) {
            if IsIconic(h).as_bool() {
                let _ = ShowWindowAsync(h, SW_RESTORE);
            }
            return SetForegroundWindow(h).as_bool();
        }
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
            if IsIconic(h).as_bool() {
                // it runs as administrator (see window_op): what Alt+Tab does still works
                SwitchToThisWindow(h, true);
                for _ in 0..30 {
                    if GetForegroundWindow() == h && !IsIconic(h).as_bool() {
                        return true;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
        }
        let _ = SetForegroundWindow(h);
        if GetForegroundWindow() == h {
            return true;
        }
        let fg = GetForegroundWindow();
        let fg_thread = if fg.is_invalid() { 0 } else { GetWindowThreadProcessId(fg, None) };
        let me = GetCurrentThreadId();
        if fg_thread != 0 && fg_thread != me && !IsHungAppWindow(fg).as_bool() && AttachThreadInput(me, fg_thread, true).as_bool() {
            let _ = BringWindowToTop(h);
            let _ = SetForegroundWindow(h);
            let _ = AttachThreadInput(me, fg_thread, false);
        }
        if GetForegroundWindow() != h {
            // the Alt trick, masked with an unassigned key so no app sees a lone Alt
            key(0x12, false);
            key(0xE8, false);
            key(0xE8, true);
            let _ = SetForegroundWindow(h);
            key(0x12, true);
            let _ = BringWindowToTop(h);
        }
        GetForegroundWindow() == h
    }
}

/// `focus` while something is being dragged: no key presses, they would change the drag.
pub fn to_front(h: HWND) {
    if !alive(h) {
        return;
    }
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
        if GetForegroundWindow() != h {
            SwitchToThisWindow(h, true);
        }
        if GetForegroundWindow() != h {
            // at least to be seen: over the others, without the keyboard
            let f = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
            if GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0 {
                let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, f);
                let _ = SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, f);
            }
        }
    }
}

/// Windows refuses ShowWindow and WM_CLOSE from us on the windows of a program that runs as
/// administrator (Kerbal Space Program from its launcher, say), but lets the title bar's own
/// commands through: those are the second try. It lets nobody maximize one.
pub fn window_op(h: HWND, op: &str) {
    let syscmd = |c: u32| unsafe {
        let _ = PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(c as usize), LPARAM(0));
    };
    unsafe {
        match op {
            "minimize" => {
                super::games::minimizing(h);
                if !answers(h) {
                    syscmd(SC_MINIMIZE);
                    return;
                }
                let _ = ShowWindow(h, SW_MINIMIZE);
                if !IsIconic(h).as_bool() {
                    syscmd(SC_MINIMIZE);
                }
            }
            "zoom" => {
                let to = if IsZoomed(h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE };
                let _ = if answers(h) { ShowWindow(h, to) } else { ShowWindowAsync(h, to) };
            }
            "restore" if !answers(h) => {
                let _ = ShowWindowAsync(h, SW_RESTORE);
            }
            "restore" => {
                let _ = ShowWindow(h, SW_RESTORE);
                if IsIconic(h).as_bool() {
                    syscmd(SC_RESTORE);
                }
            }
            "close" => {
                if PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)).is_err() {
                    syscmd(SC_CLOSE);
                }
            }
            _ => {}
        }
    }
}

fn vk_of(name: &str) -> Option<u16> {
    Some(match name {
        "ctrl" | "control" => 0x11,
        "shift" => 0x10,
        "alt" => 0x12,
        "win" => 0x5b,
        "enter" => 0x0d,
        "esc" => 0x1b,
        "tab" => 0x09,
        "space" => 0x20,
        "backspace" => 0x08,
        "delete" => 0x2e,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "home" => 0x24,
        "end" => 0x23,
        "pgup" => 0x21,
        "pgdn" => 0x22,
        "plus" => 0xbb,
        "minus" => 0xbd,
        "comma" => 0xbc,
        "period" => 0xbe,
        "f1" => 0x70,
        "f2" => 0x71,
        "f3" => 0x72,
        "f4" => 0x73,
        "f5" => 0x74,
        "f11" => 0x7a,
        "f12" => 0x7b,
        "volmute" => 0xad,
        "voldown" => 0xae,
        "volup" => 0xaf,
        "next" => 0xb0,
        "prev" => 0xb1,
        "stop" => 0xb2,
        "playpause" => 0xb3,
        s if s.chars().count() == 1 => s.to_uppercase().chars().next().unwrap() as u16,
        _ => return None,
    })
}

/// Press a combination such as "ctrl+shift+n" in the app in front.
pub fn send_keys(combo: &str) {
    let codes: Vec<u16> = combo.to_lowercase().split('+').filter_map(|s| vk_of(s.trim())).collect();
    for &c in &codes {
        key(c, false);
    }
    for &c in codes.iter().rev() {
        key(c, true);
    }
}

// ------------------------------------------------------------------ app bars + taskbar
const ABM_NEW: u32 = 0;
const ABM_REMOVE: u32 = 1;
const ABM_QUERYPOS: u32 = 2;
const ABM_SETPOS: u32 = 3;
const ABM_GETSTATE: u32 = 4;
const ABM_SETSTATE: u32 = 10;

fn abd(h: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: h, uCallbackMessage: WM_USER + 0x1a0, uEdge: 1, rc: RECT::default(), lParam: LPARAM(0) }
}

static BARS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

/// Reserve a strip at the top of a display (physical px). Returns the rect granted.
pub fn appbar_set(h: HWND, rc: RECT) -> RECT {
    unsafe {
        let mut d = abd(h);
        let mut bars = BARS.lock().unwrap();
        if !bars.contains(&(h.0 as isize)) {
            SHAppBarMessage(ABM_NEW, &mut d);
            bars.push(h.0 as isize);
        }
        let height = rc.bottom - rc.top;
        d.uEdge = 1;
        d.rc = rc;
        SHAppBarMessage(ABM_QUERYPOS, &mut d);
        d.rc.bottom = d.rc.top + height;
        SHAppBarMessage(ABM_SETPOS, &mut d);
        d.rc
    }
}
pub fn appbar_remove(h: HWND) {
    let mut bars = BARS.lock().unwrap();
    if let Some(i) = bars.iter().position(|&x| x == h.0 as isize) {
        bars.remove(i);
        let mut d = abd(h);
        unsafe { SHAppBarMessage(ABM_REMOVE, &mut d) };
    }
}
pub fn appbar_forget(h: HWND) {
    BARS.lock().unwrap().retain(|&x| x != h.0 as isize);
}
pub fn appbar_remove_all() {
    let all: Vec<isize> = BARS.lock().unwrap().clone();
    for h in all {
        appbar_remove(HWND(h as *mut _));
    }
}

fn taskbars() -> Vec<HWND> {
    let mut v = vec![];
    unsafe {
        v.extend(super::tray::explorer());
        let mut w: Option<HWND> = None;
        while let Ok(n) = FindWindowExW(None, w, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) {
            v.push(n);
            w = Some(n);
        }
    }
    v
}
pub fn taskbar_get_state() -> u32 {
    unsafe {
        let Some(tb) = super::tray::explorer() else { return 2 };
        let mut d = abd(tb);
        SHAppBarMessage(ABM_GETSTATE, &mut d) as u32
    }
}
/// The taskbar state to put back if we crash while it is hidden.
pub static TASKBAR_ORIGINAL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);

pub fn taskbar_set_state(state: u32) {
    unsafe {
        let Some(tb) = super::tray::explorer() else { return };
        let mut d = abd(tb);
        d.lParam = LPARAM(state as isize);
        SHAppBarMessage(ABM_SETSTATE, &mut d);
    }
}
pub fn taskbar_show(visible: bool) {
    for h in taskbars() {
        unsafe {
            let vis = IsWindowVisible(h).as_bool();
            if visible && !vis {
                let _ = ShowWindow(h, SW_SHOWNA);
            }
            if !visible && vis {
                let _ = ShowWindowAsync(h, SW_HIDE);
            }
        }
    }
}

static TB_HIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TB_HOOK: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

unsafe extern "system" fn taskbar_shown(_: windows::Win32::UI::Accessibility::HWINEVENTHOOK, _: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
    if obj != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 || !TB_HIDE.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if matches!(class_name(h).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
        let _ = ShowWindowAsync(h, SW_HIDE);
    }
}

/// Keep every taskbar hidden: Explorer shows one again now and then (autohide reveal,
/// a flashing button, a new display, Ctrl+Esc), and this hides it again as soon as it
/// does. Out of context, so call it on the thread that pumps messages; again after
/// Explorer restarts (the hook is on its process).
pub fn taskbar_keep_hidden(on: bool) {
    use std::sync::atomic::Ordering::Relaxed;
    use windows::Win32::UI::Accessibility::*;
    TB_HIDE.store(on, Relaxed);
    unsafe {
        let old = TB_HOOK.swap(0, Relaxed);
        if old != 0 {
            let _ = UnhookWinEvent(HWINEVENTHOOK(old as *mut _));
        }
        if !on {
            return;
        }
        let Some(tb) = super::tray::explorer() else { return };
        let mut pid = 0u32;
        GetWindowThreadProcessId(tb, Some(&mut pid));
        if pid == 0 {
            return;
        }
        let h = SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(taskbar_shown), pid, 0, WINEVENT_OUTOFCONTEXT);
        TB_HOOK.store(h.0 as isize, Relaxed);
    }
}

/// The desktop's icon view: the list view in SHELLDLL_DefView, under Progman or a WorkerW.
fn desktop_icon_view() -> Option<HWND> {
    unsafe {
        let mut view = FindWindowW(w!("Progman"), PCWSTR::null()).ok().and_then(|p| FindWindowExW(Some(p), None, w!("SHELLDLL_DefView"), PCWSTR::null()).ok());
        let mut w: Option<HWND> = None;
        while view.is_none() {
            let Ok(n) = FindWindowExW(None, w, w!("WorkerW"), PCWSTR::null()) else { break };
            view = FindWindowExW(Some(n), None, w!("SHELLDLL_DefView"), PCWSTR::null()).ok();
            w = Some(n);
        }
        FindWindowExW(Some(view?), None, w!("SysListView32"), PCWSTR::null()).ok()
    }
}

/// Show or hide the icons on the desktop. Only the window is hidden, not Explorer's own
/// setting, so the icons come back when Explorer restarts or we put them back on quit.
pub fn desktop_icons_show(show: bool) {
    if let Some(v) = desktop_icon_view() {
        unsafe {
            if IsWindowVisible(v).as_bool() != show {
                let _ = ShowWindowAsync(v, if show { SW_SHOWNA } else { SW_HIDE });
            }
        }
    }
}

/// Milliseconds since the last keyboard or mouse input in this session.
pub fn idle_ms() -> u32 {
    unsafe {
        let mut li = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        if GetLastInputInfo(&mut li).as_bool() {
            windows::Win32::System::SystemInformation::GetTickCount().wrapping_sub(li.dwTime)
        } else {
            0
        }
    }
}

/// Place a window just above the desktop icons (widgets live there).
pub fn send_to_desktop(h: HWND) {
    unsafe {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        let mut host = FindWindowW(w!("Progman"), PCWSTR::null()).unwrap_or_default();
        if host.is_invalid() || FindWindowExW(Some(host), None, w!("SHELLDLL_DefView"), PCWSTR::null()).is_err() {
            let mut w: Option<HWND> = None;
            while let Ok(n) = FindWindowExW(None, w, w!("WorkerW"), PCWSTR::null()) {
                if FindWindowExW(Some(n), None, w!("SHELLDLL_DefView"), PCWSTR::null()).is_ok() {
                    host = n;
                    break;
                }
                w = Some(n);
            }
        }
        if host.is_invalid() {
            let _ = SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
            return;
        }
        let above = GetWindow(host, GW_HWNDPREV).unwrap_or_default();
        if above.is_invalid() || above == h {
            return;
        }
        let _ = SetWindowPos(h, Some(above), 0, 0, 0, 0, flags);
    }
}

// ------------------------------------------------------------------ power + misc
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Power {
    pub has_battery: bool,
    pub percent: Option<u8>,
    pub plugged: bool,
    pub charging: bool,
    pub saver: bool,
}
pub fn power_status() -> Power {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe {
        if GetSystemPowerStatus(&mut s).is_err() {
            return Power::default();
        }
    }
    Power {
        has_battery: s.BatteryFlag & 128 == 0 && s.BatteryFlag != 255,
        percent: if s.BatteryLifePercent == 255 { None } else { Some(s.BatteryLifePercent) },
        plugged: s.ACLineStatus == 1,
        charging: s.BatteryFlag & 8 != 0,
        saver: s.SystemStatusFlag & 1 != 0,
    }
}

pub fn recycle_bin_items() -> i64 {
    let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe {
        if SHQueryRecycleBinW(PCWSTR::null(), &mut info).is_ok() {
            return info.i64NumItems;
        }
    }
    0
}
pub fn maximized(h: HWND) -> bool {
    unsafe { IsZoomed(h).as_bool() }
}

pub fn empty_recycle_bin() {
    unsafe {
        let _ = SHEmptyRecycleBinW(None, PCWSTR::null(), 0);
    }
}

#[link(name = "powrprof")]
extern "system" {
    fn SetSuspendState(hibernate: u8, force: u8, wakeup_disabled: u8) -> u8;
}

pub fn power_op(op: &str) {
    unsafe {
        match op {
            "lock" => {
                let _ = windows::Win32::System::Shutdown::LockWorkStation();
            }
            "sleep" => {
                SetSuspendState(0, 0, 0);
            }
            "logout" => {
                let _ = ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_MAJOR_OTHER);
            }
            // restart / shut down go through Windows' own confirmation-free path the same
            // way the Start menu does it (shutdown.exe, which asks apps to close)
            "restart" => open_path("shutdown.exe", "/r /t 0"),
            "shutdown" => open_path("shutdown.exe", "/s /t 0"),
            _ => {}
        }
    }
}

/// What could not be started, and the Windows error, for the app to tell.
static FAILED: Mutex<Vec<(String, u32)>> = Mutex::new(Vec::new());
static FAILED_NOTIFY: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static FAILED_MSG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// `notify` gets WM_APP + `msg` when something could not be started (see `take_failures`).
pub fn on_failure(notify: HWND, msg: u32) {
    FAILED_MSG.store(msg, std::sync::atomic::Ordering::Relaxed);
    FAILED_NOTIFY.store(notify.0 as isize, std::sync::atomic::Ordering::Relaxed);
}
pub fn take_failures() -> Vec<(String, u32)> {
    std::mem::take(&mut *FAILED.lock().unwrap())
}

/// The folder a program is started in: its own. (In ours, some do not find their files.)
fn start_dir(target: &str) -> Option<String> {
    let l = target.to_lowercase();
    let program = [".exe", ".bat", ".cmd", ".com"].iter().any(|e| l.ends_with(e));
    let full = l.as_bytes().get(1) == Some(&b':') || l.starts_with("\\\\");
    if !program || !full {
        return None;
    }
    target.rsplit_once('\\').map(|d| if d.0.ends_with(':') { format!("{}\\", d.0) } else { d.0.to_string() })
}

#[link(name = "userenv")]
extern "system" {
    fn CreateEnvironmentBlock(env: *mut *mut u16, token: HANDLE, inherit: BOOL) -> BOOL;
    fn DestroyEnvironmentBlock(env: *const u16) -> BOOL;
}

/// Programs get our environment. We run since logon, and what was installed or set after that
/// (PATH above all) would be missing: take over what is new, like Explorer does.
fn fresh_environment() {
    static BUSY: Mutex<f64> = Mutex::new(-99.0);
    let mut at = BUSY.lock().unwrap();
    let t = crate::util::now();
    if t - *at < 3.0 {
        return;
    }
    *at = t;
    // set for the programs Mac Desktop may have been started from: it breaks others
    std::env::remove_var("ELECTRON_RUN_AS_NODE");
    unsafe {
        let mut tok = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), windows::Win32::Security::TOKEN_QUERY | windows::Win32::Security::TOKEN_DUPLICATE, &mut tok).is_err() {
            return;
        }
        let mut block: *mut u16 = std::ptr::null_mut();
        if CreateEnvironmentBlock(&mut block, tok, false.into()).as_bool() && !block.is_null() {
            let mut p = block as *const u16;
            while *p != 0 {
                let mut n = 0;
                while *p.add(n) != 0 {
                    n += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                if let Some((k, v)) = s.split_once('=').filter(|(k, _)| !k.is_empty()) {
                    if std::env::var(k).ok().as_deref() != Some(v) {
                        std::env::set_var(k, v);
                    }
                }
                p = p.add(n + 1);
            }
            let _ = DestroyEnvironmentBlock(block);
        }
        let _ = CloseHandle(tok);
    }
}

/// Windows' own start of a file, an address or a program; Err is the Windows error.
fn execute(target: &str, args: &str, dir: &str) -> std::result::Result<(), u32> {
    execute_as(target, args, dir, PCWSTR::null())
}

fn execute_as(target: &str, args: &str, dir: &str, verb: PCWSTR) -> std::result::Result<(), u32> {
    let t = WStr::new(target);
    let a = WStr::new(args);
    let d = if dir.is_empty() || !std::path::Path::new(dir).is_dir() { start_dir(target) } else { Some(dir.to_string()) };
    let d = d.map(|d| WStr::new(&d));
    // an address nothing opens yet gets Windows' "which app?", a missing file our own words
    let address = !target.contains('\\') && target.contains(':');
    let mut i = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | if address { 0 } else { SEE_MASK_FLAG_NO_UI },
        lpVerb: verb,
        lpFile: t.pcwstr(),
        lpParameters: if args.is_empty() { PCWSTR::null() } else { a.pcwstr() },
        lpDirectory: d.as_ref().map(|d| d.pcwstr()).unwrap_or(PCWSTR::null()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        match ShellExecuteExW(&mut i) {
            Ok(()) => Ok(()),
            Err(e) => Err(e.code().0 as u32 & 0xffff),
        }
    }
}

/// ShellExecute: a path, an URL / URI, or an exe with arguments. On a thread of its own: a
/// slow disk, a network folder or a question from Windows must not hold the Dock.
pub fn open_path(target: &str, args: &str) {
    open_in(target, args, "");
}

/// A path as one argument of a command line.
pub fn quoted(path: &str) -> String {
    // (a backslash at the end would take the quote with it)
    format!("\"{path}{}\"", if path.ends_with('\\') { "\\" } else { "" })
}

/// `open_path` in a folder of its own ("" = the program's).
pub fn open_in(target: &str, args: &str, dir: &str) {
    start(target, args, dir, false);
}

/// Start a program as administrator: Windows asks the owner first.
pub fn open_as_admin(target: &str, args: &str) {
    start(target, args, "", true);
}

fn start(target: &str, args: &str, dir: &str, admin: bool) {
    let (target, args, dir) = (target.to_string(), args.to_string(), dir.to_string());
    unsafe {
        // the click was ours: what starts now may come to the front
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    let _ = std::thread::Builder::new().name("start".into()).stack_size(1024 * 1024).spawn(move || {
        use windows::Win32::System::Com::*;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        }
        fresh_environment();
        let mut r = execute_as(&target, &args, &dir, if admin { w!("runas") } else { PCWSTR::null() });
        if r.is_err() && target.to_lowercase().starts_with("shell:appsfolder\\") {
            r = execute("explorer.exe", &target, "");
        }
        if let Err(e) = r {
            crate::util::log_line(&format!("could not start {}: error {e}", target.rsplit('\\').next().unwrap_or("")));
            // 1223: the owner said no to Windows' question
            let h = FAILED_NOTIFY.load(std::sync::atomic::Ordering::Relaxed);
            if e != 1223 && h != 0 {
                FAILED.lock().unwrap().push((target, e));
                unsafe {
                    let _ = PostMessageW(Some(HWND(h as *mut _)), WM_APP + FAILED_MSG.load(std::sync::atomic::Ordering::Relaxed), WPARAM(0), LPARAM(0));
                }
            }
        }
    });
}

pub fn explorer(args: &str) {
    open_path("explorer.exe", args);
}

/// Run something that shows windows of its own on a thread that can.
fn aside(f: impl FnOnce() -> Result<()> + Send + 'static) {
    use windows::Win32::System::Com::*;
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    let _ = std::thread::Builder::new().name("files".into()).stack_size(1024 * 1024).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        if let Err(e) = f() {
            crate::util::log_line(&format!("files: {e}"));
        }
        CoUninitialize();
    });
}

/// Files into the Recycle Bin (`folder` None) or into a folder, as Explorer does it: with its
/// progress window, its questions and its Undo. What cannot be recycled is asked about.
/// `moves`: their source lets them be moved, else it gets to keep them.
pub fn put_files(files: Vec<String>, folder: Option<String>, moves: bool) {
    use windows::Win32::System::Com::*;
    aside(move || unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | if folder.is_none() { FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING } else { FILEOPERATION_FLAGS(0) };
        op.SetOperationFlags(FILEOPERATION_FLAGS(flags.0 | FOFX_ADDUNDORECORD.0))?;
        let to: Option<IShellItem> = match &folder {
            Some(f) => Some(SHCreateItemFromParsingName(WStr::new(f).pcwstr(), None)?),
            None => None,
        };
        for f in &files {
            let i: IShellItem = SHCreateItemFromParsingName(WStr::new(f).pcwstr(), None)?;
            match (&to, &folder) {
                // like Explorer: within a drive it moves, from another one it copies
                (Some(d), Some(p)) if moves && f.get(..2).map(|x| x.to_lowercase()) == p.get(..2).map(|x| x.to_lowercase()) => op.MoveItem(&i, d, None, None)?,
                (Some(d), _) => op.CopyItem(&i, d, None, None)?,
                _ => op.DeleteItem(&i, None)?,
            }
        }
        op.PerformOperations()
    });
}

/// Open files with a Store app.
pub fn open_in_store_app(id: &str, files: &[String]) {
    use windows::Win32::System::Com::*;
    let (id, files) = (id.to_string(), files.to_vec());
    aside(move || unsafe {
        let m: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL)?;
        for f in files.iter().take(20) {
            let i: IShellItem = SHCreateItemFromParsingName(WStr::new(f).pcwstr(), None)?;
            let a: IShellItemArray = SHCreateShellItemArrayFromShellItem(&i)?;
            m.ActivateForFile(WStr::new(&id).pcwstr(), &a, w!("open"))?;
        }
        Ok(())
    });
}

pub fn launch_appid(appid: &str) {
    open_path(&format!("shell:AppsFolder\\{appid}"), "");
}

pub fn folder(which: &str) -> String {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let known = |id: &GUID| -> Option<String> {
        unsafe { SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).ok().map(|p| crate::util::from_pwstr(p)) }
    };
    match which {
        "desktop" => known(&FOLDERID_Desktop),
        "documents" => known(&FOLDERID_Documents),
        "downloads" => known(&FOLDERID_Downloads),
        "pictures" => known(&FOLDERID_Pictures),
        "music" => known(&FOLDERID_Music),
        "videos" => known(&FOLDERID_Videos),
        _ => None,
    }
    .unwrap_or(home)
}

/// Where a window with its title under a bar at the top of the display belongs; None: it is
/// fine there, or it has no title to hide.
fn under_bar(r: &RECT, mon: &RECT, bar: i32, style: u32, zoomed: bool) -> Option<RECT> {
    let titled = style & WS_CAPTION.0 == WS_CAPTION.0 && style & WS_CHILD.0 == 0;
    let covers = r.left <= mon.left && r.right >= mon.right && r.bottom >= mon.bottom;
    if !titled || zoomed || covers || r.top < mon.top - 8 || r.top > bar - 4 {
        return None;
    }
    let d = bar - r.top;
    let mut bottom = r.bottom + d;
    // what just fitted on the display before still does, if it can be made smaller
    if style & WS_THICKFRAME.0 != 0 && r.bottom <= mon.bottom + 8 && bottom > mon.bottom + 8 {
        bottom = mon.bottom;
    }
    Some(RECT { left: r.left, top: bar, right: r.right, bottom })
}

/// `under_bar` for a real window.
pub fn out_from_under(h: HWND, mon: &RECT, bar: i32) -> Option<RECT> {
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).ok()?;
        under_bar(&r, mon, bar, GetWindowLongW(h, GWL_STYLE) as u32, IsZoomed(h).as_bool())
    }
}

/// Move and size another program's window without taking the keyboard to it.
pub fn put(h: HWND, r: &RECT) {
    unsafe {
        let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS);
    }
}

pub fn primary_down() -> bool {
    unsafe {
        let swapped = GetSystemMetrics(SM_SWAPBUTTON) != 0;
        (GetAsyncKeyState(if swapped { 2 } else { 1 }) as u16 & 0x8000) != 0
    }
}
pub fn any_button_down() -> bool {
    unsafe { [1, 2, 4].iter().any(|&vk| (GetAsyncKeyState(vk) as u16 & 0x8000) != 0) }
}
pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

pub fn user_name() -> String {
    std::env::var("USERNAME").unwrap_or_else(|_| "User".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_the_taskbar_would_show() {
        let (tool, na, app, lay, thru) = (WS_EX_TOOLWINDOW.0, WS_EX_NOACTIVATE.0, WS_EX_APPWINDOW.0, WS_EX_LAYERED.0, WS_EX_TRANSPARENT.0);
        assert!(app_style(0, false) && !app_style(0, true) && !app_style(tool, false) && !app_style(na, false));
        assert!(app_style(app, true) && app_style(app | tool, false) && app_style(lay, false));
        assert!(!app_style(lay | thru, false) && !app_style(app | lay | thru, false));
    }

    #[test]
    fn programs_start_in_their_own_folder() {
        assert_eq!(start_dir("C:\\Games\\A b\\play.exe").as_deref(), Some("C:\\Games\\A b"));
        assert_eq!(start_dir("D:\\play.EXE").as_deref(), Some("D:\\"));
        assert_eq!(start_dir("\\\\nas\\apps\\x.bat").as_deref(), Some("\\\\nas\\apps"));
        for t in ["ms-settings:", "chrome", "taskmgr.exe", "C:\\x\\Steam.lnk", "shell:AppsFolder\\A!B"] {
            assert_eq!(start_dir(t), None, "{t}");
        }
    }

    #[test]
    fn titles_come_out_from_under_the_menu_bar() {
        let mon = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
        let rc = |l, t, r, b| RECT { left: l, top: t, right: r, bottom: b };
        let win = WS_OVERLAPPEDWINDOW.0;
        assert_eq!(under_bar(&rc(100, 0, 900, 700), &mon, 28, win, false), Some(rc(100, 28, 900, 728)));
        assert_eq!(under_bar(&rc(100, 10, 900, 1440), &mon, 28, win, false), Some(rc(100, 28, 900, 1440)), "made to fit");
        assert_eq!(under_bar(&rc(100, 10, 900, 1440), &mon, 28, WS_CAPTION.0, false), Some(rc(100, 28, 900, 1458)), "cannot be sized");
        assert_eq!(under_bar(&rc(100, 28, 900, 700), &mon, 28, win, false), None);
        assert_eq!(under_bar(&rc(100, 0, 900, 700), &mon, 28, WS_POPUP.0, false), None, "no title");
        assert_eq!(under_bar(&rc(-8, -8, 2568, 1448), &mon, 28, win, true), None, "maximized");
        assert_eq!(under_bar(&rc(0, 0, 2560, 1440), &mon, 28, win, false), None, "full screen");
        assert_eq!(under_bar(&rc(100, -300, 900, 400), &mon, 28, win, false), None, "its title is on the display above");
    }

    #[test]
    fn a_missing_program_is_told_and_nothing_pops_up() {
        assert!(matches!(execute("C:\\no such folder\\nothing.exe", "", ""), Err(2 | 3)));
        assert_eq!(execute("C:\\Windows\\nothing here.exe", "", "C:\\no such folder"), Err(2));
        assert!(!kill(0) && !kill(std::process::id()));
    }
}
