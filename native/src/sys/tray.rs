// Menu bar extras: the icons programs put next to the Windows clock, and what they show on
// their taskbar button (progress, a small badge). With the taskbar hidden nobody could see
// or reach either, and many programs live only there. Programs hand these to the first
// window of class Shell_TrayWnd they find; this one stands in front of Explorer's, keeps
// what comes and passes every message on, so that Explorer still has it all when Mac
// Desktop is closed or dies. It has a thread of its own that never waits for the UI: other
// programs wait for its answers.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::Shell::{SHLockShared, SHUnlockShared};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::win;
use crate::util::{from_wide, log_line, now};

const CLASS: PCWSTR = w!("Shell_TrayWnd");
const MAGIC: u32 = 0x3475_3423;
/// What an icon says it can do with the pointer (NIM_SETVERSION).
const NIN_SELECT_: u32 = WM_USER;
const NIN_POPUPOPEN_: u32 = WM_USER + 6;
const NIN_POPUPCLOSE_: u32 = WM_USER + 7;

/// NOTIFYICONDATAW as Shell_NotifyIcon sends it: handles in 32 bits, whatever the program is.
#[repr(C)]
#[derive(Clone, Copy)]
struct Nid {
    size: u32,
    hwnd: u32,
    uid: u32,
    flags: u32,
    msg: u32,
    icon: u32,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: GUID,
    balloon: u32,
}
#[repr(C)]
struct NotifyMsg {
    magic: u32,
    msg: u32,
    nid: Nid,
}
/// SHAppBarMessage's question; the answer goes into memory both sides see.
#[repr(C)]
#[derive(Clone, Copy)]
struct BarData {
    size: u32,
    hwnd: u32,
    callback: u32,
    edge: u32,
    rc: RECT,
    lparam: i64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct BarMsg {
    data: BarData,
    msg: u32,
    pad: u32,
    shared: u64,
    pid: u32,
    pad2: u32,
}
/// Shell_NotifyIconGetRect's question.
#[repr(C)]
struct RectMsg {
    magic: u32,
    msg: u32,
    size: u32,
    pad: u32,
    hwnd: u32,
    uid: u32,
    guid: GUID,
}

/// One icon, as the menu bar draws it.
#[derive(Clone)]
pub struct Extra {
    /// stays the same while the program runs
    pub key: u64,
    pub tip: String,
    /// the program's file name, lower case
    pub base: String,
    /// w, h, straight-alpha BGRA
    pub px: Arc<(u32, u32, Vec<u8>)>,
    /// changes with every new picture
    pub seq: u64,
    /// one colour only: drawn in the menu bar's own colour, like the Mac's
    pub mono: bool,
    /// the owner asked Windows to always show it
    pub pinned: bool,
}

struct Icon {
    key: u64,
    hwnd: isize,
    uid: u32,
    guid: Option<GUID>,
    msg: u32,
    version: u32,
    tip: String,
    hidden: bool,
    exe: String,
    px: Option<Arc<(u32, u32, Vec<u8>)>>,
    mono: bool,
    pinned: bool,
    seq: u64,
    /// on the menu bar, screen px (for programs that ask where their icon is)
    rect: RECT,
}

/// What a program shows on its taskbar button (ITaskbarList3).
#[derive(Clone, Default, Debug)]
pub struct Task {
    /// 0..1; None = no bar
    pub value: Option<f32>,
    /// 1 busy (no value to tell), 2 normal, 4 an error, 8 paused
    pub state: u32,
    /// a small picture over the icon: w, h, straight-alpha BGRA
    pub badge: Option<Arc<(u32, u32, Vec<u8>)>>,
}

#[derive(Default)]
struct Table {
    icons: Vec<Icon>,
    next: u64,
    tasks: HashMap<isize, Task>,
    /// the menu bar, screen px: "the taskbar" for programs that ask where it is
    bar: RECT,
}

impl Table {
    fn find(&self, hwnd: isize, uid: u32, guid: Option<GUID>) -> Option<usize> {
        self.icons.iter().position(|i| match guid {
            Some(g) => i.guid == Some(g),
            None => i.hwnd == hwnd && i.uid == uid && i.guid.is_none(),
        })
    }
}

pub struct Tray {
    table: Arc<Mutex<Table>>,
    hwnd: Arc<AtomicIsize>,
    /// key and time of the last press, for double clicks
    last: (u64, f64),
    hover: u64,
}

static SEQ: AtomicU64 = AtomicU64::new(1);
/// Our own "TaskbarCreated" is under way: it is not Explorer starting again.
static CALLING: AtomicBool = AtomicBool::new(false);
static CALLED: AtomicU64 = AtomicU64::new(0);

struct Host {
    table: Arc<Mutex<Table>>,
    notify: isize,
    msg: u32,
    me: u32,
}
thread_local! {
    static HOST: std::cell::RefCell<Option<Host>> = const { std::cell::RefCell::new(None) };
}

/// Explorer's own taskbar window: never the one this module makes (whichever copy of the
/// program made it, the guard asks from outside), nor one of another taskbar program.
pub fn explorer() -> Option<HWND> {
    unsafe {
        let me = GetCurrentProcessId();
        let shell = win::pid_of(GetShellWindow());
        let real = |pid: u32| pid != me && if shell != 0 { pid == shell } else { win::proc_info(pid).0.to_lowercase().ends_with("\\explorer.exe") };
        let mut at: Option<HWND> = None;
        while let Ok(h) = FindWindowExW(None, at, CLASS, PCWSTR::null()) {
            if h.is_invalid() {
                return None;
            }
            if real(win::pid_of(h)) || FAKE_EXPLORER.load(Ordering::Relaxed) == h.0 as isize {
                return Some(h);
            }
            at = Some(h);
        }
        None
    }
}
/// Tests play Explorer in this same process.
static FAKE_EXPLORER: AtomicIsize = AtomicIsize::new(0);

fn guid_of(n: &Nid) -> Option<GUID> {
    // NIF_GUID
    (n.flags & 0x20 != 0 && n.guid != GUID::zeroed()).then_some(n.guid)
}

/// Icons of Windows itself that the menu bar has already: volume, network, power, the
/// notification centre, Bluetooth, and the update reminder.
fn system_icon(g: &GUID) -> bool {
    matches!(g.data1, 0x7820_AE73..=0x7820_AE77) && g.data2 == 0x23E3
}

/// Nearly one colour (white glyphs made for a dark taskbar, black ones for a light one).
fn is_mono(px: &[u8]) -> bool {
    let (mut n, mut grey) = (0u32, 0u32);
    let (mut lo, mut hi) = (255u8, 0u8);
    for p in px.chunks_exact(4).filter(|p| p[3] > 60) {
        n += 1;
        let (a, b) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
        if b - a < 24 {
            grey += 1;
        }
        lo = lo.min(a);
        hi = hi.max(b);
    }
    // all grey, and either light or dark throughout
    n > 8 && grey * 100 >= n * 98 && (lo > 150 || hi < 110)
}

/// The owner's own choice in Windows (Taskbar settings, other system tray icons).
fn promoted(exe: &str, uid: u32, guid: Option<GUID>) -> bool {
    use windows::Win32::System::Registry::*;
    let base = |p: &str| p.rsplit('\\').next().unwrap_or("").to_lowercase();
    let want = base(exe);
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!("Control Panel\\NotifyIconSettings"), Some(0), KEY_READ, &mut key).is_err() {
            return false;
        }
        let mut found = false;
        for i in 0..400u32 {
            let mut name = [0u16; 128];
            let mut n = name.len() as u32;
            if RegEnumKeyExW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, None, None).is_err() {
                break;
            }
            let sub = PCWSTR(name.as_ptr());
            let dword = |v: PCWSTR| -> Option<u32> {
                let (mut d, mut len) = (0u32, 4u32);
                (RegGetValueW(key, sub, v, RRF_RT_REG_DWORD, None, Some(&mut d as *mut u32 as _), Some(&mut len)).is_ok()).then_some(d)
            };
            if dword(w!("IsPromoted")) != Some(1) {
                continue;
            }
            let text = |v: PCWSTR| -> String {
                let mut b = [0u16; 600];
                let mut len = (b.len() * 2) as u32;
                if RegGetValueW(key, sub, v, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut len)).is_ok() { from_wide(&b) } else { String::new() }
            };
            let same = match guid {
                Some(g) => text(w!("IconGuid")).trim_matches(['{', '}']).eq_ignore_ascii_case(&format!("{g:?}")),
                None => dword(w!("UID")) == Some(uid),
            };
            if same && base(&text(w!("ExecutablePath"))) == want {
                found = true;
                break;
            }
        }
        let _ = RegCloseKey(key);
        found
    }
}

impl Host {
    fn changed(&self) {
        unsafe {
            let _ = PostMessageW(Some(HWND(self.notify as *mut _)), WM_APP + self.msg, WPARAM(0), LPARAM(0));
        }
    }

    /// Put `n` into the list. True when there is something new to draw or to remember.
    fn notify_icon(&self, msg: u32, n: &Nid) -> bool {
        let hwnd = n.hwnd as i32 as isize;
        let guid = guid_of(n);
        let h = HWND(hwnd as *mut _);
        if win::pid_of(h) == self.me && FAKE_EXPLORER.load(Ordering::Relaxed) == 0 {
            return false; // our own icon in Explorer's taskbar
        }
        if guid.is_some_and(|g| system_icon(&g)) {
            return false;
        }
        let mut t = self.table.lock().unwrap();
        let at = t.find(hwnd, n.uid, guid);
        match msg {
            // NIM_DELETE
            2 => {
                let Some(i) = at else { return false };
                t.icons.remove(i);
                true
            }
            // NIM_ADD and NIM_MODIFY (a program may only ever modify: Explorer had its icon)
            0 | 1 => {
                let i = match at {
                    Some(i) => i,
                    None => {
                        if !unsafe { IsWindow(Some(h)) }.as_bool() {
                            return false;
                        }
                        t.next += 1;
                        let key = t.next;
                        let exe = win::proc_info(win::pid_of(h)).0;
                        let pinned = promoted(&exe, n.uid, guid);
                        t.icons.push(Icon { key, hwnd, uid: n.uid, guid, msg: 0, version: 0, tip: String::new(), hidden: false, exe, px: None, mono: false, pinned, seq: 0, rect: RECT::default() });
                        t.icons.len() - 1
                    }
                };
                let ic = &mut t.icons[i];
                let mut new = at.is_none();
                // the same icon again from a new window (the program started again)
                ic.hwnd = hwnd;
                ic.uid = n.uid;
                if n.flags & 1 != 0 {
                    ic.msg = n.msg;
                }
                if n.flags & 2 != 0 && n.icon != 0 {
                    if let Some(px) = unsafe { super::icons::icon_pixels(HICON(n.icon as i32 as isize as *mut _)) } {
                        if ic.px.as_ref().map(|p| **p != px).unwrap_or(true) {
                            ic.mono = is_mono(&px.2);
                            ic.px = Some(Arc::new(px));
                            ic.seq = SEQ.fetch_add(1, Ordering::Relaxed);
                            new = true;
                        }
                    }
                }
                if n.flags & 4 != 0 {
                    let tip = from_wide(&n.tip);
                    new |= tip != ic.tip;
                    ic.tip = tip;
                }
                if n.flags & 8 != 0 && n.state_mask & 1 != 0 {
                    let hidden = n.state & 1 != 0;
                    new |= hidden != ic.hidden;
                    ic.hidden = hidden;
                }
                new
            }
            // NIM_SETVERSION
            4 => {
                if let Some(i) = at {
                    t.icons[i].version = n.version;
                }
                false
            }
            _ => false,
        }
    }

    fn rect_of(&self, m: &RectMsg) -> Option<isize> {
        let t = self.table.lock().unwrap();
        let g = (m.guid != GUID::zeroed()).then_some(m.guid);
        let r = t.icons[t.find(m.hwnd as i32 as isize, m.uid, g)?].rect;
        if r.right <= r.left {
            return None;
        }
        let pack = |x: i32, y: i32| ((x as u32 & 0xffff) | (y as u32) << 16) as i32 as isize;
        match m.msg {
            1 => Some(pack(r.left, r.top)),
            2 => Some(pack(r.right - r.left, r.bottom - r.top)),
            _ => None,
        }
    }

    /// A call of ITaskbarList3 for the window `h`. True when there is something new to draw.
    fn task(&self, m: u32, h: isize, l: isize) -> bool {
        const VALUE: u32 = WM_USER + 64;
        const STATE: u32 = WM_USER + 65;
        const BADGE: u32 = WM_USER + 79;
        if !matches!(m, VALUE | STATE | BADGE) || !unsafe { IsWindow(Some(HWND(h as *mut _))) }.as_bool() {
            return false;
        }
        let badge = if m == BADGE && l != 0 { unsafe { super::icons::icon_pixels(HICON(l as *mut _)) }.map(Arc::new) } else { None };
        let mut t = self.table.lock().unwrap();
        let k = t.tasks.entry(h).or_default();
        let new = match m {
            VALUE => {
                let v = (l as f32 / 65534.0).clamp(0.0, 1.0);
                // (hundreds of steps a second from some programs)
                let new = k.value.map(|o| (o - v).abs() >= 0.004 || (v == 1.0 && o != 1.0)).unwrap_or(true);
                if new {
                    k.value = Some(v);
                }
                // a value shows a bar, and ends "busy"
                let state = if k.state <= 1 { 2 } else { k.state };
                new | (std::mem::replace(&mut k.state, state) != state)
            }
            STATE => {
                let state = l as u32 & 15;
                if state <= 1 {
                    k.value = None;
                }
                std::mem::replace(&mut k.state, state) != state
            }
            _ => {
                let new = k.badge.as_deref() != badge.as_deref();
                k.badge = badge;
                new
            }
        };
        if k.state == 0 && k.badge.is_none() {
            t.tasks.remove(&h);
        }
        new
    }

    /// Where the taskbar is: the menu bar, at the top. Programs open their little windows
    /// beside it.
    unsafe fn bar_pos(&self, h: HWND, d: &BarMsg) -> bool {
        let bar = self.table.lock().unwrap().bar;
        if bar.right <= bar.left || d.shared == 0 {
            return false;
        }
        let p = SHLockShared(HANDLE(d.shared as *mut _), d.pid) as *mut BarData;
        if p.is_null() {
            return false; // it runs as administrator: Explorer answers
        }
        let mut b = std::ptr::read_unaligned(p);
        b.hwnd = h.0 as u32;
        b.edge = 1;
        b.rc = bar;
        std::ptr::write_unaligned(p, b);
        let _ = SHUnlockShared(p as *const _);
        true
    }

    /// Programs that ended without taking their icon back.
    fn sweep(&self) {
        let mut t = self.table.lock().unwrap();
        let n = t.icons.len() + t.tasks.len();
        let there = |h: isize| unsafe { IsWindow(Some(HWND(h as *mut _))) }.as_bool();
        t.icons.retain(|i| there(i.hwnd));
        t.tasks.retain(|&h, _| there(h));
        if t.icons.len() + t.tasks.len() != n {
            drop(t);
            self.changed();
        }
    }
}

/// Hand a message on to Explorer and return its answer.
unsafe fn forward(m: u32, w: WPARAM, l: LPARAM) -> isize {
    let Some(h) = explorer() else { return 0 };
    let mut res = 0usize;
    SendMessageTimeoutW(h, m, w, l, SMTO_ABORTIFHUNG, 4000, Some(&mut res));
    res as isize
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_COPYDATA if l.0 != 0 => {
            let cd = &*(l.0 as *const COPYDATASTRUCT);
            let size = cd.cbData as usize;
            match cd.dwData {
                0 if size >= std::mem::size_of::<BarMsg>() && !cd.lpData.is_null() => {
                    let d = std::ptr::read_unaligned(cd.lpData as *const BarMsg);
                    // ABM_GETTASKBARPOS
                    if d.msg == 5 && HOST.with(|c| c.borrow().as_ref().is_some_and(|host| host.bar_pos(h, &d))) {
                        return LRESULT(1);
                    }
                }
                1 if size >= std::mem::size_of::<NotifyMsg>() && !cd.lpData.is_null() => {
                    let d = std::ptr::read_unaligned(cd.lpData as *const NotifyMsg);
                    if d.magic == MAGIC {
                        let mut known = false;
                        HOST.with(|c| {
                            if let Some(host) = c.borrow().as_ref() {
                                if host.notify_icon(d.msg, &d.nid) {
                                    host.changed();
                                }
                                known = host.table.lock().unwrap().find(d.nid.hwnd as i32 as isize, d.nid.uid, guid_of(&d.nid)).is_some();
                            }
                        });
                        let r = forward(m, w, l);
                        // Explorer refuses an icon it has already (the answer to our own
                        // call for them): the program must not take that for a failure
                        return LRESULT(if known { 1 } else { r });
                    }
                }
                3 if size >= std::mem::size_of::<RectMsg>() && !cd.lpData.is_null() => {
                    let d = std::ptr::read_unaligned(cd.lpData as *const RectMsg);
                    let r = HOST.with(|c| c.borrow().as_ref().and_then(|host| if d.magic == MAGIC { host.rect_of(&d) } else { None }));
                    if let Some(r) = r {
                        return LRESULT(r);
                    }
                }
                _ => {}
            }
            LRESULT(forward(m, w, l))
        }
        WM_TIMER => {
            stay_first(h);
            if w.0 == 1 {
                static N: AtomicU64 = AtomicU64::new(0);
                if N.fetch_add(1, Ordering::Relaxed) % 6 == 5 {
                    HOST.with(|c| c.borrow().as_ref().map(|h| h.sweep()));
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => LRESULT(0),
        WM_DESTROY => {
            let _ = RemovePropW(h, BAND);
            PostQuitMessage(0);
            LRESULT(0)
        }
        // scripts and old programs talk to "the taskbar" directly (WM_COMMAND: show the desktop,
        // tile the windows, and so on)
        WM_COMMAND | WM_ACTIVATEAPP => LRESULT(forward(m, w, l)),
        x if x >= WM_USER && x < 0xC000 && x != QUIT => LRESULT(forward(m, w, l)),
        QUIT => {
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}
const QUIT: u32 = WM_APP + 0x3A7;
/// The taskbar's property that says which window takes ITaskbarList's calls. Without it those
/// calls fail in every program.
const BAND: PCWSTR = w!("TaskbandHWND");

unsafe extern "system" fn band(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if !(WM_USER..0xC000).contains(&m) {
        return DefWindowProcW(h, m, w, l);
    }
    HOST.with(|c| {
        if let Some(host) = c.borrow().as_ref() {
            if host.task(m, w.0 as isize, l.0) {
                host.changed();
            }
        }
    });
    let mut res = 0usize;
    if let Some(real) = explorer().map(|t| GetPropW(t, BAND)).filter(|p| !p.is_invalid()) {
        SendMessageTimeoutW(HWND(real.0), m, w, l, SMTO_ABORTIFHUNG, 3000, Some(&mut res));
    }
    LRESULT(res as isize)
}

/// Programs take the first Shell_TrayWnd from the top. Explorer puts its own back in front
/// now and then.
unsafe fn stay_first(h: HWND) {
    if FindWindowW(CLASS, PCWSTR::null()).map(|f| f != h).unwrap_or(true) {
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}

/// Whether a "TaskbarCreated" that arrives now is the one this module sent.
pub fn calling() -> bool {
    CALLING.load(Ordering::Relaxed) || now() - f64::from_bits(CALLED.load(Ordering::Relaxed)) < 1.5
}

/// Ask every program for its icon again. Programs answer "TaskbarCreated" with NIM_ADD.
fn call_all() {
    CALLING.store(true, Ordering::Relaxed);
    CALLED.store(now().to_bits(), Ordering::Relaxed);
    unsafe {
        let m = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = SendNotifyMessageW(HWND_BROADCAST, m, WPARAM(0), LPARAM(0));
    }
    CALLING.store(false, Ordering::Relaxed);
}

impl Tray {
    /// `notify` gets WM_APP + `msg` whenever the icons changed.
    pub fn start(notify: HWND, msg: u32) -> Tray {
        Tray::start_on(notify, msg, None)
    }

    fn start_on(notify: HWND, msg: u32, desk: Option<isize>) -> Tray {
        let table = Arc::new(Mutex::new(Table::default()));
        let hwnd = Arc::new(AtomicIsize::new(0));
        let (t2, h2, n) = (table.clone(), hwnd.clone(), notify.0 as isize);
        let _ = std::thread::Builder::new().name("tray".into()).stack_size(512 * 1024).spawn(move || unsafe {
            if let Some(d) = desk {
                let _ = windows::Win32::System::StationsAndDesktops::SetThreadDesktop(windows::Win32::System::StationsAndDesktops::HDESK(d as *mut _));
            }
            let inst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            for (class, proc) in [(CLASS, wndproc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), (w!("TrayNotifyWnd"), child), (w!("MSTaskSwWClass"), band)] {
                let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: class, ..Default::default() };
                RegisterClassW(&wc);
            }
            let Ok(h) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CLASS, w!(""), WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS, 0, 0, 1, 1, None, None, Some(inst), None) else {
                return log_line("tray: no window");
            };
            // where old programs look for the clock's neighbourhood
            let _ = CreateWindowExW(Default::default(), w!("TrayNotifyWnd"), w!(""), WS_CHILD, 0, 0, 1, 1, Some(h), None, Some(inst), None);
            HOST.with(|c| *c.borrow_mut() = Some(Host { table: t2, notify: n, msg, me: GetCurrentProcessId() }));
            for m in [WM_COPYDATA, WM_ACTIVATEAPP, WM_COMMAND] {
                let _ = ChangeWindowMessageFilterEx(h, m, MSGFLT_ALLOW, None);
            }
            if let Ok(b) = CreateWindowExW(Default::default(), w!("MSTaskSwWClass"), w!(""), WS_CHILD, 0, 0, 1, 1, Some(h), None, Some(inst), None) {
                let _ = SetPropW(h, BAND, Some(HANDLE(b.0)));
            }
            h2.store(h.0 as isize, Ordering::Release);
            stay_first(h);
            SetTimer(Some(h), 1, 700, None);
            call_all();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
            }
            HOST.with(|c| *c.borrow_mut() = None);
        });
        Tray { table, hwnd, last: (0, 0.0), hover: 0 }
    }

    /// Explorer started again: stand in front of its new window and collect the icons.
    pub fn explorer_restarted(&self) {
        let h = self.hwnd.load(Ordering::Acquire);
        let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1200));
            unsafe {
                if h != 0 && IsWindow(Some(HWND(h as *mut _))).as_bool() {
                    stay_first(HWND(h as *mut _));
                    call_all();
                }
            }
        });
    }

    /// The icons to draw, in the order the programs came.
    pub fn extras(&self) -> Vec<Extra> {
        let t = self.table.lock().unwrap();
        t.icons
            .iter()
            .filter(|i| !i.hidden)
            .filter_map(|i| Some(Extra { key: i.key, tip: i.tip.clone(), base: i.exe.rsplit('\\').next().unwrap_or("").to_lowercase(), px: i.px.clone()?, seq: i.seq, mono: i.mono, pinned: i.pinned }))
            .collect()
    }

    /// Progress and badges, by window.
    pub fn tasks(&self) -> HashMap<isize, Task> {
        self.table.lock().unwrap().tasks.clone()
    }

    /// Where the menu bar is (screen px).
    pub fn set_bar(&self, rc: RECT) {
        self.table.lock().unwrap().bar = rc;
        let h = self.hwnd.load(Ordering::Acquire);
        if h != 0 {
            unsafe {
                let _ = SetWindowPos(HWND(h as *mut _), None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
        }
    }

    /// Where the menu bar drew them (screen px); an icon that is not there has no place.
    pub fn placed(&self, at: &[(u64, RECT)]) {
        let mut t = self.table.lock().unwrap();
        for i in &mut t.icons {
            i.rect = at.iter().find(|a| a.0 == i.key).map(|a| a.1).unwrap_or_default();
        }
    }

    /// The pointer on an icon: `button` 0 left, 1 right, 2 middle; None = moved over it. The program
    /// gets what Explorer would send it.
    /// `at`: where the icon is, in the menu bar of the display with the pointer.
    pub fn pointer(&mut self, key: u64, button: Option<u8>, down: bool, x: i32, y: i32, at: Option<RECT>) {
        let (hwnd, uid, msg, version, rect) = {
            let t = self.table.lock().unwrap();
            let Some(i) = t.icons.iter().find(|i| i.key == key) else { return };
            (HWND(i.hwnd as *mut _), i.uid, i.msg, i.version, at.unwrap_or(i.rect))
        };
        if msg == 0 {
            return;
        }
        let post = |m: u32| unsafe {
            let (w, l) = if version >= 4 {
                // the anchor: under the icon, where its menu should come up
                let (ax, ay) = if m == WM_MOUSEMOVE { (x, y) } else { ((rect.left + rect.right) / 2, rect.bottom.max(y)) };
                (((ax as u32 & 0xffff) | (ay as u32) << 16) as usize, ((m & 0xffff) | uid << 16) as i32 as isize)
            } else {
                (uid as usize, m as isize)
            };
            let _ = PostMessageW(Some(hwnd), msg, WPARAM(w), LPARAM(l));
        };
        let Some(b) = button else {
            if self.hover != key {
                self.leave();
                self.hover = key;
                if version >= 4 {
                    post(NIN_POPUPOPEN_);
                }
            }
            post(WM_MOUSEMOVE);
            return;
        };
        // the program may bring its menu or window to the front: the click was ours
        unsafe {
            let _ = AllowSetForegroundWindow(win::pid_of(hwnd));
        }
        match (b, down) {
            (0, true) => {
                let t = now();
                let twice = self.last.0 == key && t - self.last.1 < unsafe { GetDoubleClickTime() } as f64 / 1000.0;
                self.last = if twice { (0, 0.0) } else { (key, t) };
                post(if twice { WM_LBUTTONDBLCLK } else { WM_LBUTTONDOWN });
            }
            (0, false) => {
                post(WM_LBUTTONUP);
                if version >= 3 {
                    post(NIN_SELECT_);
                }
            }
            (2, true) => post(WM_MBUTTONDOWN),
            (2, false) => post(WM_MBUTTONUP),
            (_, true) => post(WM_RBUTTONDOWN),
            (_, false) => {
                post(WM_RBUTTONUP);
                if version >= 3 {
                    post(WM_CONTEXTMENU);
                }
            }
        }
    }

    /// The pointer left the icons.
    pub fn leave(&mut self) {
        let key = std::mem::take(&mut self.hover);
        let t = self.table.lock().unwrap();
        if let Some(i) = t.icons.iter().find(|i| i.key == key && i.version >= 4 && i.msg != 0) {
            unsafe {
                let _ = PostMessageW(Some(HWND(i.hwnd as *mut _)), i.msg, WPARAM(0), LPARAM(((NIN_POPUPCLOSE_ & 0xffff) | i.uid << 16) as i32 as isize));
            }
        }
    }

    pub fn tip(&self, key: u64) -> String {
        self.table.lock().unwrap().icons.iter().find(|i| i.key == key).map(|i| i.tip.clone()).unwrap_or_default()
    }

    /// The program an icon belongs to.
    pub fn exe(&self, key: u64) -> String {
        self.table.lock().unwrap().icons.iter().find(|i| i.key == key).map(|i| i.exe.clone()).unwrap_or_default()
    }
}

unsafe extern "system" fn child(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}

impl Drop for Tray {
    fn drop(&mut self) {
        let h = self.hwnd.load(Ordering::Acquire);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::StationsAndDesktops::*;
    use windows::Win32::UI::Shell::*;

    static GOT: Mutex<Vec<(u32, usize, isize)>> = Mutex::new(Vec::new());
    static ASKED: AtomicU64 = AtomicU64::new(0);
    const CALLBACK: u32 = WM_APP + 20;

    /// A program with an icon.
    unsafe extern "system" fn program(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m == CALLBACK {
            GOT.lock().unwrap().push((m, w.0, l.0));
        }
        if m == RegisterWindowMessageW(w!("TaskbarCreated")) {
            ASKED.fetch_add(1, Ordering::Relaxed);
        }
        DefWindowProcW(h, m, w, l)
    }
    static PASSED: AtomicU64 = AtomicU64::new(0);
    static BAND_GOT: AtomicU64 = AtomicU64::new(0);
    unsafe extern "system" fn real_band(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m >= WM_USER {
            BAND_GOT.fetch_add(1, Ordering::Relaxed);
        }
        DefWindowProcW(h, m, w, l)
    }
    static BARS: AtomicU64 = AtomicU64::new(0);
    /// Explorer: counts what it is handed, and refuses every icon as one it has already.
    unsafe extern "system" fn shell(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m == WM_COPYDATA {
            let cd = &*(l.0 as *const COPYDATASTRUCT);
            if cd.dwData == 1 {
                PASSED.fetch_add(1, Ordering::Relaxed);
                return LRESULT(0);
            }
            if cd.dwData == 0 {
                BARS.fetch_add(1, Ordering::Relaxed);
                return LRESULT(7);
            }
        }
        DefWindowProcW(h, m, w, l)
    }

    fn pump(ms: u64) {
        let t0 = std::time::Instant::now();
        let mut m = MSG::default();
        while t0.elapsed().as_millis() < ms as u128 {
            unsafe {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
    }

    /// The real Shell_NotifyIcon against the real host, on a desktop that is never on screen.
    #[test]
    fn collects_icons_and_passes_clicks_on() {
        unsafe {
            let d = CreateDesktopW(w!("MacDesktopTrayTest"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None).unwrap();
            SetThreadDesktop(d).unwrap();
            let inst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
            // Explorer's taskbar: a class of the same name from another module, on a thread of
            // its own (Shell_NotifyIcon's caller answers nobody while it waits)
            let (tx, rx) = std::sync::mpsc::channel();
            let desk = d.0 as isize;
            std::thread::spawn(move || {
                SetThreadDesktop(HDESK(desk as *mut _)).unwrap();
                let other: HINSTANCE = GetModuleHandleW(w!("kernel32.dll")).unwrap().into();
                let wc = WNDCLASSW { lpfnWndProc: Some(shell), hInstance: other, lpszClassName: w!("Shell_TrayWnd"), ..Default::default() };
                RegisterClassW(&wc);
                let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("Shell_TrayWnd"), w!(""), WS_POPUP, 0, 0, 100, 10, None, None, Some(other), None).unwrap();
                let wc = WNDCLASSW { lpfnWndProc: Some(real_band), hInstance: other, lpszClassName: w!("MSTaskSwWClass"), ..Default::default() };
                RegisterClassW(&wc);
                let b = CreateWindowExW(Default::default(), w!("MSTaskSwWClass"), w!(""), WS_CHILD, 0, 0, 1, 1, Some(h), None, Some(other), None).unwrap();
                SetPropW(h, BAND, Some(HANDLE(b.0))).unwrap();
                tx.send(h.0 as isize).unwrap();
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).as_bool() {
                    DispatchMessageW(&m);
                }
            });
            let exp = HWND(rx.recv().unwrap() as *mut _);
            FAKE_EXPLORER.store(exp.0 as isize, Ordering::Relaxed);
            let wc = WNDCLASSW { lpfnWndProc: Some(program), hInstance: inst, lpszClassName: w!("TrayProgram"), ..Default::default() };
            RegisterClassW(&wc);
            let app = CreateWindowExW(Default::default(), w!("TrayProgram"), w!("x"), WS_OVERLAPPEDWINDOW, 0, 0, 100, 100, None, None, Some(inst), None).unwrap();
            let ui = CreateWindowExW(Default::default(), w!("TrayProgram"), w!("ui"), WS_POPUP, 0, 0, 10, 10, None, None, Some(inst), None).unwrap();

            let mut tray = Tray::start_on(ui, 21, Some(d.0 as isize));
            pump(400);
            let host = HWND(tray.hwnd.load(Ordering::Acquire) as *mut _);
            assert!(!host.is_invalid());
            assert_eq!(FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).unwrap(), host, "ours is found first");
            assert_eq!(explorer(), Some(exp));
            assert!(ASKED.load(Ordering::Relaxed) >= 1, "programs are asked for their icons");

            let mut nid = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: app, uID: 5, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP, uCallbackMessage: CALLBACK, ..Default::default() };
            nid.hIcon = LoadIconW(None, IDI_WARNING).unwrap();
            for (d, s) in nid.szTip.iter_mut().zip("Fake čž program".encode_utf16()) {
                *d = s;
            }
            // Explorer says no (it has it already), the program hears yes
            assert!(Shell_NotifyIconW(NIM_ADD, &nid).as_bool());
            let e = tray.extras();
            assert_eq!(e.len(), 1);
            assert_eq!(e[0].tip, "Fake čž program");
            assert!(e[0].px.0 >= 16 && e[0].px.2.chunks_exact(4).any(|p| p[3] > 200));
            assert!(!e[0].mono && e[0].base.ends_with(".exe"));
            assert!(PASSED.load(Ordering::Relaxed) >= 1);

            // the old protocol: uid in wParam, the message in lParam
            let key = e[0].key;
            GOT.lock().unwrap().clear();
            tray.pointer(key, Some(0), true, 50, 10, None);
            tray.pointer(key, Some(0), false, 50, 10, None);
            tray.pointer(key, Some(0), true, 50, 10, None);
            tray.pointer(key, Some(1), false, 50, 10, None);
            pump(60);
            assert_eq!(*GOT.lock().unwrap(), vec![(CALLBACK, 5, WM_LBUTTONDOWN as isize), (CALLBACK, 5, WM_LBUTTONUP as isize), (CALLBACK, 5, WM_LBUTTONDBLCLK as isize), (CALLBACK, 5, WM_RBUTTONUP as isize)]);

            // version 4: the place in wParam, message and uid in lParam, and the extra events
            nid.Anonymous.uVersion = 4;
            assert!(Shell_NotifyIconW(NIM_SETVERSION, &nid).as_bool());
            tray.placed(&[(key, RECT { left: 100, top: 0, right: 124, bottom: 28 })]);
            GOT.lock().unwrap().clear();
            tray.pointer(key, Some(1), false, 110, 12, None);
            tray.pointer(key, None, false, 110, 12, None);
            tray.leave();
            pump(60);
            let l = |m: u32| (m | 5 << 16) as isize;
            let at = 112 | 28 << 16;
            assert_eq!(*GOT.lock().unwrap(), vec![(CALLBACK, at, l(WM_RBUTTONUP)), (CALLBACK, at, l(WM_CONTEXTMENU)), (CALLBACK, at, l(NIN_POPUPOPEN_)), (CALLBACK, 110 | 12 << 16, l(WM_MOUSEMOVE)), (CALLBACK, 0, l(NIN_POPUPCLOSE_))]);

            // where is my icon
            let id = NOTIFYICONIDENTIFIER { cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: app, uID: 5, ..Default::default() };
            let r = Shell_NotifyIconGetRect(&id).unwrap();
            assert_eq!((r.left, r.top, r.right, r.bottom), (100, 0, 124, 28));

            // hidden, shown, changed
            nid.uFlags = NIF_STATE;
            nid.dwState = NIS_HIDDEN;
            nid.dwStateMask = NIS_HIDDEN;
            assert!(Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool());
            assert!(tray.extras().is_empty());
            nid.dwState = NOTIFY_ICON_STATE(0);
            assert!(Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool());
            let seq = tray.extras()[0].seq;
            nid.uFlags = NIF_ICON;
            nid.hIcon = LoadIconW(None, IDI_ERROR).unwrap();
            assert!(Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool());
            assert!(tray.extras()[0].seq > seq);

            // app bars go through to Explorer, with its answer
            let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: app, ..Default::default() };
            assert_eq!(SHAppBarMessage(4, &mut abd), 7);
            assert_eq!(BARS.load(Ordering::Relaxed), 1);

            // "where is the taskbar": the menu bar
            tray.set_bar(RECT { left: 0, top: 0, right: 1920, bottom: 28 });
            assert_eq!(SHAppBarMessage(5, &mut abd), 1);
            assert_eq!((abd.uEdge, abd.rc, abd.hWnd), (1, RECT { left: 0, top: 0, right: 1920, bottom: 28 }, host));
            assert_eq!(BARS.load(Ordering::Relaxed), 1);
            pump(50);
            let mut r = RECT::default();
            GetWindowRect(host, &mut r).unwrap();
            assert_eq!(r, abd.rc);

            // progress and badges, through the real ITaskbarList3
            use windows::Win32::System::Com::*;
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let list: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).unwrap();
            list.HrInit().unwrap();
            list.SetProgressValue(app, 30, 100).unwrap();
            pump(50);
            let k = tray.tasks()[&(app.0 as isize)].clone();
            assert!((k.value.unwrap() - 0.3).abs() < 0.01 && k.state == 2, "{k:?}");
            list.SetProgressState(app, TBPF_ERROR).unwrap();
            pump(50);
            assert_eq!(tray.tasks()[&(app.0 as isize)].state, 4);
            list.SetProgressState(app, TBPF_INDETERMINATE).unwrap();
            pump(50);
            assert_eq!((tray.tasks()[&(app.0 as isize)].state, tray.tasks()[&(app.0 as isize)].value), (1, None));
            list.SetProgressState(app, TBPF_NOPROGRESS).unwrap();
            pump(50);
            assert!(tray.tasks().is_empty());
            list.SetOverlayIcon(app, LoadIconW(None, IDI_INFORMATION).unwrap(), w!("3 new")).unwrap();
            pump(50);
            assert!(tray.tasks()[&(app.0 as isize)].badge.as_ref().unwrap().0 >= 16);
            list.SetOverlayIcon(app, HICON::default(), PCWSTR::null()).unwrap();
            pump(50);
            assert!(tray.tasks().is_empty());
            // Explorer hears it all too
            assert!(BAND_GOT.load(Ordering::Relaxed) >= 6);

            // Explorer comes to the front: ours goes back before it
            let _ = SetWindowPos(exp, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            assert_eq!(FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).unwrap(), exp);
            pump(900);
            assert_eq!(FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).unwrap(), host);

            // the program dies without a word
            let _ = DestroyWindow(app);
            pump(4600);
            assert!(tray.extras().is_empty());
            drop(tray);
            pump(200);
            assert!(!IsWindow(Some(host)).as_bool());
            FAKE_EXPLORER.store(0, Ordering::Relaxed);
            let _ = DestroyWindow(ui);
        }
    }

    #[test]
    fn knows_glyphs_from_pictures() {
        let white = [255u8, 255, 255, 200].repeat(40);
        let black = [10u8, 10, 12, 255].repeat(40);
        let red = [20u8, 20, 250, 255].repeat(40);
        // white with a black outline is a picture: tinting would fill it in
        let both: Vec<u8> = [white.clone(), black.clone()].concat();
        assert!(is_mono(&white) && is_mono(&black) && !is_mono(&red) && !is_mono(&both));
        assert!(!is_mono(&[0, 0, 0, 0].repeat(40)));
        assert!(system_icon(&GUID::from_u128(0x7820AE73_23E3_4229_82C1_E41CB67D5B9C)));
        assert!(!system_icon(&GUID::from_u128(0x7820AE78_23E3_4229_82C1_E41CB67D5B9C)));
        assert_eq!((std::mem::size_of::<Nid>(), std::mem::size_of::<BarMsg>()), (956, 64));
    }
}
