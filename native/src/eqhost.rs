// The Chrome equalizer (assets/chrome-eq) talks to Mac Desktop through this native
// messaging host: Chrome starts MacDesktop.exe with the extension's origin as its first
// argument and exchanges JSON over stdin/stdout, each message after a 4-byte length.
// - The "eq" settings from settings.json go to the extension at start and whenever they
//   change (the Control Center sliders), so every YouTube tab follows them.
// - Changes made in the extension's popup go to the running app with WM_COPYDATA: the
//   app owns settings.json and saves them (this process never writes it).
use std::io::{Read, Write};
use std::time::{Duration, SystemTime};

use serde_json::{json, Value};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const NAME: &str = "com.macdesktop.eq";
/// The extension's ID (fixed by the "key" in its manifest).
pub const EXT_ID: &str = "enflbfephnfnidbhmlnllihjolhbaepf";

/// Held by the host for as long as Chrome keeps it connected.
const LINK: PCWSTR = w!(r"Local\MacDesktopEqHost");

/// Whether the extension is connected to Mac Desktop right now (some Chrome window runs it).
pub fn linked() -> bool {
    use windows::Win32::System::Threading::*;
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, LINK) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

pub fn is_host_launch(args: &[String]) -> bool {
    args.get(1).map(|a| a.starts_with("chrome-extension://")).unwrap_or(false)
}

fn settings_path() -> std::path::PathBuf {
    crate::util::data_dir().join("settings.json")
}

fn read_eq() -> Value {
    std::fs::read_to_string(settings_path()).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).map(|v| v["eq"].clone()).unwrap_or(Value::Null)
}

fn send(out: &mut impl Write, v: &Value) -> bool {
    let b = v.to_string().into_bytes();
    out.write_all(&(b.len() as u32).to_le_bytes()).is_ok() && out.write_all(&b).is_ok() && out.flush().is_ok()
}

/// Pass a change from the extension to the running app.
fn forward(v: &Value) {
    let text = v.to_string();
    unsafe {
        if let Ok(h) = FindWindowW(w!("MacDesktopUI"), w!("Mac Desktop")) {
            let cd = COPYDATASTRUCT { dwData: crate::ui::COPY_TEXT, cbData: text.len() as u32, lpData: text.as_ptr() as *mut _ };
            let mut res = 0usize;
            let _ = SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&cd as *const _ as isize), SMTO_ABORTIFHUNG, 1000, Some(&mut res));
        }
    }
}

pub fn run() {
    let _link = unsafe { windows::Win32::System::Threading::CreateMutexW(None, false, LINK) };
    // messages from the extension, on their own thread; the stream ends when Chrome lets go
    let (tx, rx) = std::sync::mpsc::channel::<Option<Value>>();
    std::thread::spawn(move || {
        let mut inp = std::io::stdin().lock();
        loop {
            let mut len = [0u8; 4];
            if inp.read_exact(&mut len).is_err() {
                break;
            }
            let n = u32::from_le_bytes(len) as usize;
            if n > 1 << 20 {
                break;
            }
            let mut b = vec![0u8; n];
            if inp.read_exact(&mut b).is_err() {
                break;
            }
            if let Ok(v) = serde_json::from_slice::<Value>(&b) {
                let _ = tx.send(Some(v));
            }
        }
        let _ = tx.send(None);
    });
    let mut out = std::io::stdout().lock();
    let mtime = || std::fs::metadata(settings_path()).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    let mut seen = mtime();
    let mut last = read_eq();
    if !send(&mut out, &json!({ "eq": last, "app": true })) {
        return;
    }
    loop {
        match rx.recv_timeout(Duration::from_millis(300)) {
            Ok(None) => return,
            Ok(Some(v)) => {
                if v.get("eq").map(|e| e.is_object()).unwrap_or(false) {
                    forward(&json!({ "eq": v["eq"] }));
                    // the app saves it and settings.json changes: no need to echo it back
                    last = v["eq"].clone();
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            Err(_) => {}
        }
        let m = mtime();
        if m != seen {
            seen = m;
            let eq = read_eq();
            if eq != last && !eq.is_null() {
                last = eq;
                if !send(&mut out, &json!({ "eq": last, "app": true })) {
                    return;
                }
            }
        }
    }
}

/// Tell Chrome where the host is: a manifest next to settings.json and its path in the
/// registry (HKCU, nothing system-wide). Done at every start, so a moved exe still works.
pub fn register() {
    if crate::sys::session::sandbox() {
        return;
    }
    use windows::Win32::System::Registry::*;
    crate::assets::renew_chrome_eq();
    let Ok(exe) = std::env::current_exe() else { return };
    let manifest = crate::util::data_dir().join("chrome-eq-host.json");
    let body = json!({
        "name": NAME,
        "description": "Mac Desktop equalizer",
        "path": exe.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{EXT_ID}/")],
    });
    let text = serde_json::to_string_pretty(&body).unwrap_or_default();
    if std::fs::read_to_string(&manifest).ok().as_deref() != Some(text.as_str()) {
        let _ = std::fs::write(&manifest, &text);
    }
    unsafe {
        let key = crate::util::WStr::new(&format!("Software\\Google\\Chrome\\NativeMessagingHosts\\{NAME}"));
        let mut hk = HKEY::default();
        if RegCreateKeyExW(HKEY_CURRENT_USER, key.pcwstr(), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut hk, None).is_ok() {
            let v: Vec<u16> = manifest.to_string_lossy().encode_utf16().chain(Some(0)).collect();
            let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
            let _ = RegSetValueExW(hk, PCWSTR::null(), None, REG_SZ, Some(bytes));
            let _ = RegCloseKey(hk);
        }
    }
}
