// Windows notifications, shown as Mac-style banners. Windows keeps every toast it gets in
// its notification database (wpndatabase.db, SQLite in WAL mode) also while "Do not
// disturb" is on; this thread watches the database files, reads the toasts that arrived
// since the last look (read-only, with the winsqlite3.dll that ships with Windows) and
// hands each one to the app window as WM_COPYDATA text {"notify": {...}}.
use std::ffi::c_void;
use std::time::{Duration, SystemTime};

use serde_json::json;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::util::log_line;

type Db = *mut c_void;
type Stmt = *mut c_void;

struct Sqlite {
    open: unsafe extern "system" fn(*const u8, *mut Db, i32, *const u8) -> i32,
    prepare: unsafe extern "system" fn(Db, *const u8, i32, *mut Stmt, *mut *const u8) -> i32,
    bind_i64: unsafe extern "system" fn(Stmt, i32, i64) -> i32,
    step: unsafe extern "system" fn(Stmt) -> i32,
    col_i64: unsafe extern "system" fn(Stmt, i32) -> i64,
    col_blob: unsafe extern "system" fn(Stmt, i32) -> *const u8,
    col_bytes: unsafe extern "system" fn(Stmt, i32) -> i32,
    finalize: unsafe extern "system" fn(Stmt) -> i32,
    close: unsafe extern "system" fn(Db) -> i32,
    busy: unsafe extern "system" fn(Db, i32) -> i32,
}

const ROW: i32 = 100;
const READONLY: i32 = 1;

impl Sqlite {
    fn load() -> Option<Sqlite> {
        unsafe {
            let m = LoadLibraryW(w!("winsqlite3.dll")).ok()?;
            macro_rules! f {
                ($n:literal) => {
                    std::mem::transmute(GetProcAddress(m, PCSTR(concat!($n, "\0").as_ptr()))?)
                };
            }
            Some(Sqlite {
                open: f!("sqlite3_open_v2"),
                prepare: f!("sqlite3_prepare_v2"),
                bind_i64: f!("sqlite3_bind_int64"),
                step: f!("sqlite3_step"),
                col_i64: f!("sqlite3_column_int64"),
                col_blob: f!("sqlite3_column_blob"),
                col_bytes: f!("sqlite3_column_bytes"),
                finalize: f!("sqlite3_finalize"),
                close: f!("sqlite3_close"),
                busy: f!("sqlite3_busy_timeout"),
            })
        }
    }

    fn col(&self, st: Stmt, i: i32) -> Vec<u8> {
        unsafe {
            let p = (self.col_blob)(st, i);
            let n = (self.col_bytes)(st, i);
            if p.is_null() || n <= 0 {
                return vec![];
            }
            std::slice::from_raw_parts(p, n as usize).to_vec()
        }
    }

    /// Rows of (arrival, payload, app id, display name) of the toasts after `since`.
    fn toasts(&self, path: &str, since: i64) -> Option<Vec<(i64, String, String, String)>> {
        unsafe {
            let mut db: Db = std::ptr::null_mut();
            let p = format!("{path}\0");
            if (self.open)(p.as_ptr(), &mut db, READONLY, std::ptr::null()) != 0 {
                if !db.is_null() {
                    (self.close)(db);
                }
                return None;
            }
            (self.busy)(db, 500);
            let sql = "select n.ArrivalTime, n.Payload, h.PrimaryId, coalesce((select a.AssetValue from HandlerAssets a where a.HandlerId = h.RecordId and a.AssetKey = 'DisplayName'), '') \
                       from Notification n join NotificationHandler h on n.HandlerId = h.RecordId \
                       where n.Type = 'toast' and n.ArrivalTime > ?1 order by n.ArrivalTime\0";
            let mut st: Stmt = std::ptr::null_mut();
            let mut out = vec![];
            if (self.prepare)(db, sql.as_ptr(), -1, &mut st, std::ptr::null_mut()) == 0 {
                (self.bind_i64)(st, 1, since);
                while (self.step)(st) == ROW {
                    let t = (self.col_i64)(st, 0);
                    let s = |i| String::from_utf8_lossy(&self.col(st, i)).into_owned();
                    out.push((t, s(1), s(2), s(3)));
                }
                (self.finalize)(st);
            }
            (self.close)(db);
            Some(out)
        }
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(j) = rest.find(';') else { break };
        let ent = &rest[1..j];
        let c = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e if e.starts_with("#x") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[j + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The texts of a toast's XML, in order (title first). Attribution text is left out.
pub fn toast_texts(xml: &str) -> Vec<String> {
    let mut v = vec![];
    let mut rest = xml;
    while let Some(i) = rest.find("<text") {
        rest = &rest[i + 5..];
        let Some(gt) = rest.find('>') else { break };
        let attrs = &rest[..gt];
        if attrs.ends_with('/') {
            rest = &rest[gt + 1..];
            continue;
        }
        let body = &rest[gt + 1..];
        let Some(end) = body.find("</text>") else { break };
        let t = unescape(body[..end].trim());
        if !t.is_empty() && !attrs.contains("attribution") {
            v.push(t);
        }
        rest = &body[end..];
    }
    v
}

/// A readable name for an app id: the handler's display name if Windows has one, else
/// the last meaningful part of the id ("com.squirrel.Discord.Discord" -> "Discord").
pub fn app_name(aumid: &str, display: &str) -> String {
    let d = display.trim();
    if !d.is_empty() && !d.starts_with("ms-resource:") && !d.starts_with('@') {
        return d.to_string();
    }
    let id = aumid.split('!').next().unwrap_or(aumid);
    let id = id.split('_').next().unwrap_or(id);
    if let Some(exe) = id.rsplit('\\').next().filter(|s| s.to_lowercase().ends_with(".exe")) {
        let n = &exe[..exe.len() - 4];
        let mut c = n.chars();
        return c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
    }
    let known = [("Windows.SystemToast.", "Windows"), ("Windows.Defender", "Windows Security"), ("Microsoft.Windows.", "Windows")];
    for (p, n) in known {
        if id.starts_with(p) {
            return n.to_string();
        }
    }
    let parts: Vec<&str> = id.split('.').filter(|p| !p.is_empty() && !matches!(*p, "com" | "app" | "Microsoft" | "squirrel" | "Desktop" | "App")).collect();
    parts.last().map(|s| s.to_string()).unwrap_or_else(|| id.to_string())
}

fn post(text: &str) {
    unsafe {
        if let Ok(h) = FindWindowW(w!("MacDesktopUI"), w!("Mac Desktop")) {
            let cd = COPYDATASTRUCT { dwData: crate::ui::COPY_TEXT, cbData: text.len() as u32, lpData: text.as_ptr() as *mut _ };
            let mut res = 0usize;
            let _ = SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&cd as *const _ as isize), SMTO_ABORTIFHUNG, 2000, Some(&mut res));
        }
    }
}

/// Watch the notification database for as long as the app runs.
pub fn spawn() {
    std::thread::Builder::new()
        .name("notify".into())
        .spawn(|| {
            let Some(sq) = Sqlite::load() else {
                return log_line("notify: winsqlite3.dll not found");
            };
            let dir = std::env::var("LOCALAPPDATA").unwrap_or_default() + "\\Microsoft\\Windows\\Notifications";
            let db = format!("{dir}\\wpndatabase.db");
            let stamp = || -> (SystemTime, SystemTime) {
                let m = |p: &str| std::fs::metadata(p).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
                (m(&db), m(&format!("{db}-wal")))
            };
            // start after what is there now: only toasts from here on become banners
            let mut since = sq.toasts(&db, 0).map(|v| v.iter().map(|r| r.0).max().unwrap_or(0)).unwrap_or(0);
            let mut seen = stamp();
            log_line(&format!("notify: watching ({})", if since > 0 { "ok" } else { "empty" }));
            loop {
                std::thread::sleep(Duration::from_millis(400));
                let s = stamp();
                if s == seen {
                    continue;
                }
                seen = s;
                let Some(rows) = sq.toasts(&db, since) else { continue };
                for (t, payload, aumid, display) in rows {
                    since = since.max(t);
                    let texts = toast_texts(&payload);
                    if texts.is_empty() {
                        continue;
                    }
                    let msg = json!({ "notify": {
                        "app": app_name(&aumid, &display),
                        "id": aumid,
                        "title": texts[0],
                        "body": texts[1..].join("\n"),
                    }});
                    post(&msg.to_string());
                }
            }
        })
        .ok();
}
