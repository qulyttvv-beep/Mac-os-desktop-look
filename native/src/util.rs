// Small helpers used everywhere: UTF-16 strings, paths, logging, time.
use std::ffi::OsString;
use std::io::Write;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use windows::core::{PCWSTR, PWSTR};

pub fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// A NUL-terminated UTF-16 copy of `s` that lives as long as the returned holder.
pub struct WStr(pub Vec<u16>);
impl WStr {
    pub fn new(s: &str) -> Self {
        WStr(wide(s))
    }
    pub fn pcwstr(&self) -> PCWSTR {
        PCWSTR(self.0.as_ptr())
    }
    pub fn pwstr(&mut self) -> PWSTR {
        PWSTR(self.0.as_mut_ptr())
    }
}

pub fn from_wide(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..n]).to_string_lossy().into_owned()
}

/// A string the system allocated with CoTaskMemAlloc (GetId, GetDisplayName,
/// SHGetKnownFolderPath): copied, then freed.
pub unsafe fn from_pwstr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = p.to_string().unwrap_or_default();
    windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
    s
}

/// %APPDATA%\Mac Desktop — shared with the Electron build (settings.json, icons2, debug.log).
/// MACDESKTOP_DATA names another folder: tests and previews keep out of the real one.
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("MACDESKTOP_DATA").map(PathBuf::from) {
        let _ = std::fs::create_dir_all(&d);
        return d;
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let d = base.join("Mac Desktop");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| PathBuf::from("."))
}

static START: Mutex<Option<Instant>> = Mutex::new(None);
pub fn now() -> f64 {
    let mut s = START.lock().unwrap();
    let t0 = *s.get_or_insert_with(Instant::now);
    t0.elapsed().as_secs_f64()
}

static LOG: Mutex<Option<std::fs::File>> = Mutex::new(None);
static LOG_SEEN: Mutex<Vec<(String, u32)>> = Mutex::new(Vec::new());

pub fn log_line(s: &str) {
    let line = format!("{} [rs] {}\n", iso_now(), s);
    #[cfg(debug_assertions)]
    eprint!("{line}");
    let mut g = LOG.lock().unwrap();
    if g.is_none() {
        let p = data_dir().join("debug.log");
        if let Ok(m) = std::fs::metadata(&p) {
            if m.len() > 256 * 1024 {
                let _ = std::fs::rename(&p, data_dir().join("debug.log.1"));
            }
        }
        *g = std::fs::OpenOptions::new().create(true).append(true).open(p).ok();
    }
    if let Some(f) = g.as_mut() {
        let _ = f.write_all(line.as_bytes());
    }
}

/// The same message is written 3 times at most.
pub fn log_once(s: &str) {
    let mut seen = LOG_SEEN.lock().unwrap();
    if let Some(e) = seen.iter_mut().find(|e| e.0 == s) {
        e.1 += 1;
        if e.1 > 3 {
            return;
        }
    } else {
        if seen.len() > 400 {
            seen.clear();
        }
        seen.push((s.to_string(), 1));
    }
    drop(seen);
    log_line(s);
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::util::log_line(&format!($($t)*)) };
}

pub fn iso_now() -> String {
    use windows::Win32::System::SystemInformation::GetSystemTime;
    let t = unsafe { GetSystemTime() };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

pub fn clamp(v: f32, a: f32, b: f32) -> f32 {
    v.max(a).min(b)
}
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
pub fn smooth(t: f32) -> f32 {
    let t = clamp(t, 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Exponential approach of `v` to `to` with time constant `rate` (1/s) over `dt`.
pub fn approach(v: f32, to: f32, rate: f32, dt: f32) -> f32 {
    to + (v - to) * (-rate * dt).exp()
}

/// Tiny xorshift RNG (the wallpapers and layout jitter need randomness, nothing secure).
pub struct Rng(u64);
impl Rng {
    pub fn new() -> Self {
        let mut s = 0u64;
        unsafe {
            let mut c = 0i64;
            let _ = windows::Win32::System::Performance::QueryPerformanceCounter(&mut c);
            s ^= c as u64;
        }
        s ^= (std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        Rng(s | 1)
    }
    /// The same numbers every time (tests and previews).
    pub fn seeded(s: u64) -> Self {
        Rng(s.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn f(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + self.f() * (b - a)
    }
    pub fn pick(&mut self, n: usize) -> usize {
        ((self.f() * n as f32) as usize).min(n.saturating_sub(1))
    }
    pub fn chance(&mut self, p: f32) -> bool {
        self.f() < p
    }
    pub fn sign(&mut self) -> f32 {
        if self.f() < 0.5 {
            -1.0
        } else {
            1.0
        }
    }
    pub fn weighted(&mut self, w: &[f32]) -> usize {
        let total: f32 = w.iter().sum();
        let mut r = self.f() * total;
        for (i, x) in w.iter().enumerate() {
            r -= x;
            if r < 0.0 {
                return i;
            }
        }
        0
    }
}

pub fn hex_color(s: &str) -> [f32; 3] {
    let s = s.trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).unwrap_or(0);
    [((v >> 16) & 255) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0]
}
