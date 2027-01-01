// Who a window belongs to, told the way the Windows taskbar does it: by the id a program puts
// on the window itself (web apps of a browser, programs that run inside Java or Python), by
// the Store app inside a frame, also while that is minimized, and whether a window that
// cannot be seen is only on another virtual desktop.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::*;
use windows::Win32::System::ProcessStatus::EnumProcesses;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::win;
use crate::util::{from_pwstr, now};

/// System.AppUserModel.*
const APPID: GUID = GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3);

/// How a program says a window should be started again when it is kept in the taskbar.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Relaunch {
    pub cmd: String,
    pub name: String,
    pub icon: String,
}

struct Known {
    id: String,
    again: Option<Relaunch>,
    first: f64,
    read: f64,
}
static KNOWN: Mutex<Option<HashMap<isize, Known>>> = Mutex::new(None);

unsafe fn text(store: &IPropertyStore, pid: u32) -> String {
    let key = PROPERTYKEY { fmtid: APPID, pid };
    let Ok(mut v) = store.GetValue(&key) else { return String::new() };
    let s = if v.is_empty() { String::new() } else { PropVariantToStringAlloc(&v).map(|p| from_pwstr(p)).unwrap_or_default() };
    let _ = PropVariantClear(&mut v);
    s
}

/// The AppUserModelID on the window itself, "" when it has none. Kept for a minute; read
/// again soon after the window came, since programs set it once it is up.
pub fn window_id(h: HWND) -> String {
    let t = now();
    let mut g = KNOWN.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    let k = h.0 as isize;
    if let Some(e) = m.get(&k) {
        if t - e.read < if e.read - e.first < 4.0 { 1.0 } else { 60.0 } {
            return e.id.clone();
        }
    }
    let id = unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(h).map(|s| text(&s, 5)).unwrap_or_default() };
    if m.len() > 300 {
        m.retain(|&h, _| win::alive(HWND(h as *mut _)));
    }
    let e = m.entry(k).or_insert_with(|| Known { id: String::new(), again: None, first: t, read: t });
    if e.id != id {
        e.again = None;
    }
    e.id = id.clone();
    e.read = t;
    id
}

/// The rest of what a window says about itself (kept as long as its id).
pub fn relaunch(h: HWND) -> Relaunch {
    window_id(h);
    let mut g = KNOWN.lock().unwrap();
    let Some(e) = g.as_mut().and_then(|m| m.get_mut(&(h.0 as isize))) else { return Relaunch::default() };
    if e.again.is_none() {
        e.again = Some(unsafe {
            match SHGetPropertyStoreForWindow::<IPropertyStore>(h) {
                Ok(s) => Relaunch { cmd: text(&s, 2), icon: text(&s, 3), name: text(&s, 4) },
                Err(_) => Relaunch::default(),
            }
        });
    }
    e.again.clone().unwrap_or_default()
}

pub fn is_browser(base: &str) -> bool {
    matches!(base, "chrome.exe" | "msedge.exe" | "brave.exe" | "vivaldi.exe" | "opera.exe" | "chromium.exe" | "firefox.exe" | "arc.exe" | "thorium.exe" | "librewolf.exe" | "zen.exe" | "waterfox.exe")
}

/// A web app: a window of a browser that is an app of its own ("Install page as app"). `id`
/// is the window's.
pub fn is_web_app(base: &str, id: &str) -> bool {
    if id.contains("_crx_") {
        return true;
    }
    if !is_browser(base) {
        return false;
    }
    // Edge gives installed pages a package of their own
    if id.contains('!') {
        return true;
    }
    // "Chrome", "Chrome.UserData.Profile1" are the browser; anything after that is a page
    // opened as an app
    let Some(rest) = ["Chrome.", "MSEdge.", "Brave.", "Chromium.", "Vivaldi."].iter().find_map(|p| id.strip_prefix(p)) else { return false };
    // installed for one user only, it has a code between: "Chrome.ABCDEFGHIJKLMNOPQRSTUVWXYZ"
    let code = |s: &str| s.len() == 26 && s.bytes().all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b));
    let (first, more) = rest.split_once('.').unwrap_or((rest, ""));
    let rest = if !code(first) { rest } else if more.is_empty() { return false } else { more };
    match rest.strip_prefix("UserData.") {
        Some(p) => p.contains('.'),
        None => true,
    }
}

/// Programs that only run other programs: what the user sees is the program inside.
pub fn is_host(base: &str) -> bool {
    matches!(
        base,
        "java.exe" | "javaw.exe" | "python.exe" | "pythonw.exe" | "pyw.exe" | "py.exe" | "electron.exe" | "nw.exe" | "node.exe" | "dotnet.exe" | "mmc.exe" | "msrdc.exe" | "wsaclient.exe" | "wscript.exe" | "cscript.exe" | "mshta.exe" | "rundll32.exe" | "ruby.exe" | "rubyw.exe" | "perl.exe" | "wperl.exe" | "love.exe" | "wish.exe" | "tclsh.exe"
    ) || base.starts_with("autohotkey")
        || (base.starts_with("python") && base.ends_with(".exe"))
}

/// A command line as (program, arguments).
pub fn split_command(cmd: &str) -> Option<(String, String)> {
    let c = cmd.trim();
    if let Some(r) = c.strip_prefix('"') {
        let (exe, args) = r.split_once('"')?;
        return (!exe.is_empty()).then(|| (exe.to_string(), args.trim().to_string()));
    }
    // without quotes a path may still hold spaces: up to the first ".exe"
    let l = c.to_ascii_lowercase();
    let end = l.find(".exe").map(|i| i + 4).filter(|&e| l[e..].is_empty() || l[e..].starts_with(' ')).or_else(|| c.find(' ')).unwrap_or(c.len());
    (end > 0).then(|| (c[..end].to_string(), c[end..].trim().to_string()))
}

// ------------------------------------------------------------------ Store apps
static FRAMES: Mutex<Option<HashMap<isize, (u32, f64)>>> = Mutex::new(None);

/// The process of the Store app in a frame window. A minimized one has left its frame, so
/// `inside` (what is in it now) is remembered, and looked up by the frame's id otherwise.
pub fn frame_app(h: HWND, inside: Option<u32>) -> Option<u32> {
    let k = h.0 as isize;
    let t = now();
    let mut g = FRAMES.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    if let Some(p) = inside {
        if m.len() > 100 {
            m.retain(|&h, _| win::alive(HWND(h as *mut _)));
        }
        m.insert(k, (p, t));
        return Some(p);
    }
    let id = window_id(h);
    if let Some(&(p, at)) = m.get(&k) {
        if p != 0 && !id.is_empty() && win::proc_info(p).1.eq_ignore_ascii_case(&id) {
            return Some(p);
        }
        if p == 0 && t - at < 20.0 {
            return None;
        }
    }
    let p = if id.is_empty() { None } else { process_of(&id) };
    m.insert(k, (p.unwrap_or(0), t));
    p
}

/// A running process with this AppUserModelID.
pub fn process_of(id: &str) -> Option<u32> {
    let mut all = vec![0u32; 4096];
    let mut n = 0u32;
    unsafe { EnumProcesses(all.as_mut_ptr(), (all.len() * 4) as u32, &mut n).ok()? };
    all.truncate(n as usize / 4);
    all.into_iter().find(|&p| p > 4 && win::proc_info(p).1.eq_ignore_ascii_case(id))
}

// ------------------------------------------------------------------ virtual desktops
static WHERE: Mutex<Option<HashMap<isize, (bool, f64)>>> = Mutex::new(None);
static ASK: OnceLock<Mutex<Sender<isize>>> = OnceLock::new();
static NOTIFY: AtomicIsize = AtomicIsize::new(0);
static MSG_NO: AtomicU32 = AtomicU32::new(0);
static MANY: AtomicBool = AtomicBool::new(false);
static MANY_AT: AtomicU32 = AtomicU32::new(0);

/// `notify` gets WM_APP + `msg` when a window turns out to be on another virtual desktop
/// (or no longer): time to look at the windows again.
pub fn start(notify: HWND, msg: u32) {
    NOTIFY.store(notify.0 as isize, Ordering::Relaxed);
    MSG_NO.store(msg, Ordering::Relaxed);
}

/// More than one virtual desktop (looked up every few seconds).
fn many_desktops() -> bool {
    use windows::Win32::System::Registry::*;
    let t = now() as u32;
    if t.wrapping_sub(MANY_AT.load(Ordering::Relaxed)) > 5 {
        MANY_AT.store(t, Ordering::Relaxed);
        let mut n = 0u32;
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VirtualDesktops"), w!("VirtualDesktopIDs"), RRF_RT_REG_BINARY, None, None, Some(&mut n)) };
        MANY.store(r.is_ok() && n > 16, Ordering::Relaxed);
    }
    MANY.load(Ordering::Relaxed)
}

/// Whether a window the shell keeps out of sight is on another virtual desktop. (The other
/// ones are Store apps that sleep.) Explorer answers that, on a thread of its own here, so
/// the first answer for a window is "no".
pub fn elsewhere(h: HWND) -> bool {
    if !many_desktops() {
        return false;
    }
    let k = h.0 as isize;
    let t = now();
    let known = {
        let mut g = WHERE.lock().unwrap();
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 200 {
            m.retain(|&h, _| win::alive(HWND(h as *mut _)));
        }
        m.get(&k).copied()
    };
    if known.map(|w| t - w.1 > 15.0).unwrap_or(true) {
        let ask = ASK.get_or_init(|| {
            let (tx, rx) = channel::<isize>();
            let _ = std::thread::Builder::new().name("desktops".into()).stack_size(256 * 1024).spawn(move || unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let mut m: Option<IVirtualDesktopManager> = None;
                while let Ok(h) = rx.recv() {
                    if m.is_none() {
                        m = CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL).ok();
                    }
                    let Some(v) = &m else { continue };
                    let w = HWND(h as *mut _);
                    let r = v.GetWindowDesktopId(w).map(|g| g != GUID::zeroed() && !v.IsWindowOnCurrentVirtualDesktop(w).map(|b| b.as_bool()).unwrap_or(true));
                    // Explorer started again: a new manager next time
                    if matches!(&r, Err(e) if e.code().0 as u32 >> 16 == 0x8007 || e.code() == HRESULT(0x80010108u32 as i32)) {
                        m = None;
                    }
                    let r = r.unwrap_or(false);
                    let before = WHERE.lock().unwrap().get_or_insert_with(HashMap::new).insert(h, (r, now()));
                    if before.map(|b| b.0) != Some(r) && (r || before.is_some()) {
                        let _ = PostMessageW(Some(HWND(NOTIFY.load(Ordering::Relaxed) as *mut _)), WM_APP + MSG_NO.load(Ordering::Relaxed), WPARAM(0), LPARAM(0));
                    }
                }
            });
            Mutex::new(tx)
        });
        // (asked once: the answer replaces this)
        WHERE.lock().unwrap().get_or_insert_with(HashMap::new).insert(k, (known.map(|w| w.0).unwrap_or(false), t));
        let _ = ask.lock().unwrap().send(k);
    }
    known.map(|w| w.0).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_apps_are_not_the_browser() {
        for (base, id) in [("chrome.exe", ""), ("chrome.exe", "Chrome"), ("chrome.exe", "Chrome.UserData.Profile1"), ("msedge.exe", "MSEdge"), ("msedge.exe", "MSEdge.UserData.Default"), ("firefox.exe", "308046B0AF4A39CB"), ("opera.exe", "OperaSoftware.OperaWebBrowser.1677"), ("steamwebhelper.exe", "Valve.Steam.Client"), ("explorer.exe", "Microsoft.Windows.Explorer")] {
            assert!(!is_web_app(base, id), "{base} {id}");
        }
        for (base, id) in [("chrome.exe", "Chrome._crx_hnpfjngllnobngcgfapefoaidb"), ("chrome.exe", "Chrome.UserData.Profile1._crx_hnpf"), ("msedge.exe", "www.youtube.com-54E21B02_pd8mbgmqs65xy!App"), ("chrome.exe", "Chrome.example.com__app"), ("msedge.exe", "MSEdge.UserData.Default.example.com_")] {
            assert!(is_web_app(base, id), "{base} {id}");
        }
        assert!(is_host("javaw.exe") && is_host("python3.12.exe") && is_host("autohotkey64.exe") && !is_host("chrome.exe") && !is_host("idea64.exe"));
    }

    #[test]
    fn commands_split_like_windows_does() {
        let s = |c: &str| split_command(c).unwrap();
        assert_eq!(s(r#""C:\Program Files\Google\Chrome\Application\chrome_proxy.exe" --profile-directory=Default --app-id=abc"#), (r"C:\Program Files\Google\Chrome\Application\chrome_proxy.exe".into(), "--profile-directory=Default --app-id=abc".into()));
        assert_eq!(s(r"C:\Program Files\A b\c.exe -x"), (r"C:\Program Files\A b\c.exe".into(), "-x".into()));
        assert_eq!(s("notepad"), ("notepad".into(), String::new()));
        assert_eq!(s("cmd /c x"), ("cmd".into(), "/c x".into()));
        assert!(split_command("").is_none() && split_command("\"\" x").is_none());
    }

    /// What a program writes on its window is read back, by a real property store.
    #[test]
    fn reads_what_a_window_says() {
        use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
        use windows::Win32::System::StationsAndDesktops::*;
        unsafe {
            let d = CreateDesktopW(w!("MacDesktopIdentTest"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None).unwrap();
            SetThreadDesktop(d).unwrap();
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let h = CreateWindowExW(Default::default(), w!("STATIC"), w!("x"), WS_OVERLAPPEDWINDOW, 0, 0, 100, 100, None, None, None, None).unwrap();
            assert_eq!(window_id(h), "");
            let s: IPropertyStore = SHGetPropertyStoreForWindow(h).unwrap();
            for (pid, v) in [(5, "Chrome._crx_abc"), (2, "\"C:\\x y.exe\" --app-id=abc"), (4, "Čuvar")] {
                s.SetValue(&PROPERTYKEY { fmtid: APPID, pid }, &PROPVARIANT::from(v)).unwrap();
            }
            // a window that is new is read again within a second or so
            std::thread::sleep(std::time::Duration::from_millis(1100));
            assert_eq!(window_id(h), "Chrome._crx_abc");
            assert_eq!(relaunch(h), Relaunch { cmd: "\"C:\\x y.exe\" --app-id=abc".into(), name: "Čuvar".into(), icon: String::new() });
            let _ = DestroyWindow(h);
            assert!(process_of("No.Such.App").is_none());
        }
    }
}
