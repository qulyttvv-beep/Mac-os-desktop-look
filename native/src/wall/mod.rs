// The live wallpaper: ONE window spanning every display, embedded behind the desktop
// icons, drawn on a thread and GPU device of its own (a busy UI never costs it a frame).
// Renders below native resolution and lets the compositor scale it up; keeps going behind
// windows (it shows through see-through ones and comes back without a stall when they move
// away), pauses for games and session locks, drops to 30 fps beside other fullscreen apps;
// sends a small copy of each picture to the UI ~20x a second for the Liquid Glass.
pub mod audio;
pub mod dance;
pub mod human;
pub mod moves;
pub mod flux;
pub mod gpu;
pub mod scenes;

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::util::{log_line, WStr};

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub scene: String,
    pub quality: String,
    pub fps: u32, // 0 = every refresh
    pub audio: bool,
    pub mouse: bool,
    pub kind: Option<u32>, // a fixed Flux pattern, or None for random
    pub music: Music,
}

/// How the wallpaper reacts to music (Wallpaper > Music): how much each band drives it,
/// how strongly overall, and how sharply (attack and release).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Music {
    pub gains: [f32; 5], // sub, bass, mid, high, air: 0..2, 1 = as designed
    pub strength: f32,   // 0..2
    pub punch: f32,      // 0 smooth .. 1 punchy
}

impl Default for Music {
    fn default() -> Self {
        Music { gains: [1.0; 5], strength: 1.0, punch: 0.6 }
    }
}

impl Music {
    /// The old bass / mid / treble levels for the 3D worlds, through the same controls.
    pub fn raw(&self, s: &audio::Snap) -> [f32; 3] {
        let g = self.gains;
        [s.raw[0] * (g[0] + g[1]) * 0.5 * self.strength, s.raw[1] * g[2] * self.strength, s.raw[2] * (g[3] + g[4]) * 0.5 * self.strength]
    }
}

/// A wallpaper id the wallpaper knows (Flux, a 3D world, the dancers).
pub fn known_scene(id: &str) -> bool {
    id == "flux" || id == "dancers" || scenes::is_scene(id)
}

pub enum Cmd {
    Config(Config),
    Locked(bool),
    /// Leave the last frame on screen while the user is playing.
    Gaming(bool),
    /// The idle screen: the wallpaper over every window on every display (true), or back
    /// behind the desktop icons.
    Spotlight(bool),
    Stop,
}

/// The window is up over everything (see Cmd::Spotlight): it takes the clicks and hides
/// the pointer then, instead of letting both through to the desktop.
static SPOTLIGHT: AtomicBool = AtomicBool::new(false);
/// `--wall-loop-test`: the window is never shown nor put on the desktop.
static HIDDEN: AtomicBool = AtomicBool::new(false);

/// What the wallpaper hands to the UI: a small picture of the whole span (BGRA,
/// premultiplied = opaque) and the virtual-screen rect it covers (physical px).
pub struct Backdrop {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
    pub rect: (i32, i32, i32, i32),
    pub seq: u64,
}

pub struct Shared {
    pub backdrop: Mutex<Option<Backdrop>>,
    pub notify: AtomicIsize, // UI window to post WM_APP+1 to when a new backdrop is ready
    pub running: AtomicBool,
    pub want_backdrop: AtomicBool,
    /// Asked for once: the main display as it looks now (BGRA, w, h), for Windows' lock screen.
    pub want_picture: AtomicBool,
    pub picture: Mutex<Option<(Vec<u8>, u32, u32)>>,
    pub diag_fps: std::sync::atomic::AtomicU32, // diagnostics: cap the frame rate (0 = off)
    pub diag_pause: AtomicBool,                  // diagnostics: stop drawing
    pub diag_bits: std::sync::atomic::AtomicU32, // diagnostics: 1 no audio, 2 no Flux frame, 4 no Present
    pub mode: std::sync::atomic::AtomicU32, // 0 flip, 1 copy model (see Target)
    pub frames: std::sync::atomic::AtomicU64, // frames presented so far
    pub levels: Arc<audio::Levels>,           // the music, as the wallpaper hears it
}

pub struct Wallpaper {
    tx: Sender<Cmd>,
    pub shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

pub const WM_BACKDROP: u32 = WM_APP + 1;

impl Wallpaper {
    pub fn start(cfg: Config, notify: HWND) -> Wallpaper {
        let shared = Arc::new(Shared { backdrop: Mutex::new(None), notify: AtomicIsize::new(notify.0 as isize), running: AtomicBool::new(true), want_backdrop: AtomicBool::new(true), want_picture: AtomicBool::new(false), picture: Mutex::new(None), diag_fps: std::sync::atomic::AtomicU32::new(0), diag_pause: AtomicBool::new(false), diag_bits: std::sync::atomic::AtomicU32::new(0), mode: std::sync::atomic::AtomicU32::new(0), frames: std::sync::atomic::AtomicU64::new(0), levels: audio::spawn() });
        let (tx, rx) = channel();
        let s2 = shared.clone();
        let thread = std::thread::Builder::new()
            .name("wallpaper".into())
            .spawn(move || {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                }
                if let Err(e) = run(cfg, rx, s2.clone()) {
                    log_line(&format!("[wall] stopped: {e}"));
                }
                s2.running.store(false, Ordering::Relaxed);
            })
            .ok();
        Wallpaper { tx, shared, thread }
    }
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
    /// Its thread ended by itself: the graphics device failed.
    pub fn dead(&self) -> bool {
        !self.shared.running.load(Ordering::Relaxed)
    }
    pub fn stop(mut self) {
        let _ = self.tx.send(Cmd::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        refresh_desktop();
    }
}

// ------------------------------------------------------------------ desktop embedding
unsafe extern "system" fn enum_find(h: HWND, lp: LPARAM) -> BOOL {
    if FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), PCWSTR::null()).is_ok() {
        if let Ok(w) = FindWindowExW(None, Some(h), w!("WorkerW"), PCWSTR::null()) {
            *(lp.0 as *mut HWND) = w;
        }
    }
    TRUE
}

/// The window that paints the wallpaper. Windows 11 24H2+: a WorkerW child of Progman
/// (under the icons). Older builds: a top-level WorkerW behind the icons' window.
pub fn desktop_workerw() -> HWND {
    unsafe {
        let Ok(progman) = FindWindowW(w!("Progman"), PCWSTR::null()) else { return HWND::default() };
        let mut res = 0usize;
        SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_NORMAL, 1000, Some(&mut res));
        SendMessageTimeoutW(progman, 0x052C, WPARAM(0), LPARAM(0), SMTO_NORMAL, 1000, Some(&mut res));
        if let Ok(c) = FindWindowExW(Some(progman), None, w!("WorkerW"), PCWSTR::null()) {
            return c;
        }
        let mut found = HWND::default();
        let _ = EnumWindows(Some(enum_find), LPARAM(&mut found as *mut HWND as isize));
        found
    }
}

pub fn refresh_desktop() {
    let p = desktop_workerw();
    if !p.is_invalid() {
        unsafe {
            let _ = RedrawWindow(Some(p), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW);
        }
    }
}

pub fn virtual_rect() -> (i32, i32, i32, i32) {
    unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) }
}

unsafe extern "system" fn enum_mon(m: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
    let v = &mut *(lp.0 as *mut Vec<RECT>);
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if GetMonitorInfoW(m, &mut mi).as_bool() {
        v.push(mi.rcMonitor);
    }
    TRUE
}

/// Physical rects of every display.
pub fn monitors() -> Vec<RECT> {
    let mut v: Vec<RECT> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(enum_mon), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

// ------------------------------------------------------------------ what covers the displays
pub fn class_name(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

pub fn is_cloaked(h: HWND) -> bool {
    let mut c = 0u32;
    unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut c as *mut u32 as _, 4).is_ok() && c != 0 }
}

struct Occl {
    own: u32,
    rects: Vec<RECT>,
    fs_mons: Vec<RECT>,
    fs: Vec<Option<bool>>,
    fs_win: Vec<isize>, // the full-screen window found there
}

unsafe extern "system" fn enum_occl(h: HWND, lp: LPARAM) -> BOOL {
    let o = &mut *(lp.0 as *mut Occl);
    if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
        return TRUE;
    }
    let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
    if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) != 0 {
        return TRUE;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if pid == o.own || is_cloaked(h) {
        return TRUE;
    }
    let mut r = RECT::default();
    if GetWindowRect(h, &mut r).is_err() {
        return TRUE;
    }
    let cls = class_name(h);
    let desktop = cls == "Progman" || cls == "WorkerW";
    if !desktop && GetWindowTextLengthW(h) > 0 && !matches!(cls.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
        o.rects.push(r);
    }
    // the first big window on each display decides whether a fullscreen app is there
    for (i, d) in o.fs_mons.iter().enumerate() {
        if o.fs[i].is_some() {
            continue;
        }
        let iw = r.right.min(d.right) - r.left.max(d.left);
        let ih = r.bottom.min(d.bottom) - r.top.max(d.top);
        let area = ((d.right - d.left) * (d.bottom - d.top)) as i64;
        if !desktop && (iw <= 0 || ih <= 0 || (iw as i64 * ih as i64) < area / 4) {
            continue;
        }
        if desktop {
            o.fs[i] = Some(false);
            continue;
        }
        let covers = r.left <= d.left && r.top <= d.top && r.right >= d.right && r.bottom >= d.bottom;
        let style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
        let full = covers && style & WS_CAPTION.0 != WS_CAPTION.0 && !IsZoomed(h).as_bool();
        o.fs[i] = Some(full);
        if full {
            o.fs_win[i] = h.0 as isize;
        }
    }
    TRUE
}

fn scan(mons: &[RECT]) -> Occl {
    let mut o = Occl { own: unsafe { GetCurrentProcessId() }, rects: vec![], fs_mons: mons.to_vec(), fs: vec![None; mons.len()], fs_win: vec![0; mons.len()] };
    unsafe {
        let _ = EnumWindows(Some(enum_occl), LPARAM(&mut o as *mut _ as isize));
    }
    o
}

/// The app that fills each display, if its front window does (0 = none), with or without
/// the focus.
pub fn fullscreen_windows(mons: &[RECT]) -> Vec<isize> {
    scan(mons).fs_win
}

/// (every display covered by windows, a fullscreen app on some display)
fn occlusion(mons: &[RECT]) -> (bool, bool) {
    let o = scan(mons);
    let fullscreen = o.fs.iter().any(|x| *x == Some(true));
    let (gx, gy) = (40, 24);
    let mut all = !mons.is_empty();
    for d in mons {
        let near: Vec<&RECT> = o.rects.iter().filter(|w| w.right > d.left && w.left < d.right && w.bottom > d.top && w.top < d.bottom).collect();
        if near.is_empty() {
            all = false;
            break;
        }
        let mut hit = 0;
        for j in 0..gy {
            let y = d.top + ((j as f32 + 0.5) / gy as f32 * (d.bottom - d.top) as f32) as i32;
            for i in 0..gx {
                let x = d.left + ((i as f32 + 0.5) / gx as f32 * (d.right - d.left) as f32) as i32;
                if near.iter().any(|w| x >= w.left && x < w.right && y >= w.top && y < w.bottom) {
                    hit += 1;
                }
            }
        }
        if (hit as f32) < (gx * gy) as f32 * 0.97 {
            all = false;
            break;
        }
    }
    (all, fullscreen)
}

fn desktop_at(x: i32, y: i32) -> bool {
    unsafe {
        let h = WindowFromPoint(POINT { x, y });
        if h.is_invalid() {
            return false;
        }
        let c = class_name(GetAncestor(h, GA_ROOT));
        c == "Progman" || c == "WorkerW"
    }
}

// ------------------------------------------------------------------ the thread
unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST if SPOTLIGHT.load(Ordering::Relaxed) => LRESULT(HTCLIENT as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_SETCURSOR if SPOTLIGHT.load(Ordering::Relaxed) => {
            SetCursor(None);
            LRESULT(1)
        }
        WM_MOUSEACTIVATE if SPOTLIGHT.load(Ordering::Relaxed) => LRESULT(MA_NOACTIVATEANDEAT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(h, m, w, l),
    }
}

fn quality_scale(q: &str) -> f32 {
    match q {
        "low" => 0.42,
        "high" => 0.75,
        _ => 0.58,
    }
}

/// The 3D worlds ray-march every pixel: they render smaller than Flux (soft anyway, and
/// the compositor scales them up), each scaled again by its own factor.
fn scene_scale(q: &str) -> f32 {
    match q {
        "low" => 0.33,
        "high" => 0.52,
        _ => 0.42,
    }
}

/// The swap chain on the wallpaper window: flip model, paced by Present(1) with a frame
/// latency of 1 set on the device. `blt` (diag.txt "wallblt") is the copy model, kept to
/// compare against; it halves the frame rate here and costs ~47 MB more commit.
struct Target {
    sc: IDXGISwapChain1,
}

impl Target {
    unsafe fn new(g: &gpu::G, hwnd: HWND, w: u32, h: u32, blt: bool) -> Result<Target> {
        let dxdev: IDXGIDevice = g.dev.cast()?;
        let adapter = dxdev.GetAdapter()?;
        let factory: IDXGIFactory2 = adapter.GetParent()?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: if blt { 1 } else { 2 },
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: if blt { DXGI_SWAP_EFFECT_DISCARD } else { DXGI_SWAP_EFFECT_FLIP_DISCARD },
            AlphaMode: if blt { DXGI_ALPHA_MODE_UNSPECIFIED } else { DXGI_ALPHA_MODE_IGNORE },
            Flags: 0,
            ..Default::default()
        };
        let sc = factory.CreateSwapChainForHwnd(&g.dev, hwnd, &desc, None, None)?;
        let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES);
        if let Ok(d1) = g.dev.cast::<IDXGIDevice1>() {
            let _ = d1.SetMaximumFrameLatency(1);
        }
        Ok(Target { sc })
    }
}

/// Small copies of the picture for the UI: two downsampling passes, then a staging copy
/// that is read one frame later (no stall waiting for the GPU).
struct Feed {
    half: gpu::Tex,
    small: gpu::Tex,
    staging: [ID3D11Texture2D; 2],
    pending: [bool; 2],
    i: usize,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    last: f64,
    seq: u64,
}

impl Feed {
    fn new(g: &gpu::G, w: u32, h: u32) -> Result<Feed> {
        let (sw, sh) = ((w / 8).max(16), (h / 8).max(8));
        let half = g.tex((w / 2).max(1), (h / 2).max(1), DXGI_FORMAT_B8G8R8A8_UNORM)?;
        let small = g.tex(sw, sh, DXGI_FORMAT_B8G8R8A8_UNORM)?;
        let mk = || -> Result<ID3D11Texture2D> {
            let d = D3D11_TEXTURE2D_DESC {
                Width: sw,
                Height: sh,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..Default::default()
            };
            let mut t = None;
            unsafe { g.dev.CreateTexture2D(&d, None, Some(&mut t))? };
            Ok(t.unwrap())
        };
        Ok(Feed { half, small, staging: [mk()?, mk()?], pending: [false; 2], i: 0, ps: g.ps(gpu::POST_HLSL, "psBlur")?, cb: g.cb(std::mem::size_of::<gpu::PostCb>())?, last: -1.0, seq: 0 })
    }
    fn run(&mut self, g: &gpu::G, src: &gpu::Tex, shared: &Shared, rect: (i32, i32, i32, i32), now: f64) {
        if now - self.last < 0.05 {
            return;
        }
        self.last = now;
        unsafe {
            // collect the copy made last time
            let j = 1 - self.i;
            if self.pending[j] {
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                if g.ctx.Map(&self.staging[j], 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut m)).is_ok() {
                    let (w, h) = (self.small.w, self.small.h);
                    let mut px = vec![0u8; (w * h * 4) as usize];
                    for y in 0..h as usize {
                        std::ptr::copy_nonoverlapping((m.pData as *const u8).add(y * m.RowPitch as usize), px.as_mut_ptr().add(y * w as usize * 4), w as usize * 4);
                    }
                    g.ctx.Unmap(&self.staging[j], 0);
                    for p in px.chunks_exact_mut(4) {
                        p[3] = 255;
                    }
                    self.pending[j] = false;
                    self.seq += 1;
                    *shared.backdrop.lock().unwrap() = Some(Backdrop { w, h, px, rect, seq: self.seq });
                    let n = shared.notify.load(Ordering::Relaxed);
                    if n != 0 {
                        let _ = PostMessageW(Some(HWND(n as *mut _)), WM_BACKDROP, WPARAM(0), LPARAM(0));
                    }
                }
            }
            let mut cb = gpu::PostCb::default();
            cb.res = [0.0, 0.0, 0.5 / src.w as f32, 0.5 / src.h as f32];
            g.upload(&self.cb, &cb);
            g.pass(&self.ps, &self.half.rtv, self.half.w, self.half.h, &[&src.srv], &[&self.cb], &g.blend_none, 1.0);
            cb.res = [0.0, 0.0, 1.5 / self.half.w as f32, 1.5 / self.half.h as f32];
            g.upload(&self.cb, &cb);
            g.pass(&self.ps, &self.small.rtv, self.small.w, self.small.h, &[&self.half.srv], &[&self.cb], &g.blend_none, 1.0);
            g.ctx.CopyResource(&self.staging[self.i], &self.small.tex);
            self.pending[self.i] = true;
            self.i = j;
        }
    }
}

fn frame_disps(v: (i32, i32, i32, i32), mons: &[RECT]) -> Vec<flux::Disp> {
    let hh = v.3 as f32;
    let mut d: Vec<flux::Disp> = mons
        .iter()
        .map(|m| flux::Disp {
            x: ((m.left + m.right) as f32 / 2.0 - v.0 as f32) / hh,
            y: ((m.top + m.bottom) as f32 / 2.0 - v.1 as f32) / hh,
            hw: (m.right - m.left) as f32 / 2.0 / hh,
            hh: (m.bottom - m.top) as f32 / 2.0 / hh,
        })
        .collect();
    d.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap());
    d.truncate(3);
    d
}

fn run(mut cfg: Config, rx: Receiver<Cmd>, shared: Arc<Shared>) -> Result<()> {
    let g = gpu::G::new()?;
    // Flux, or one of the 3D worlds: only the one on screen is kept (with its textures)
    let mut fl: Option<flux::Flux> = None;
    let mut scene: Option<scenes::Scene> = None;
    let mut dn: Option<dance::Dance> = None;
    let levels = shared.levels.clone();
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let cls = WStr::new("MacDesktopWallpaper");
        let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(wndproc), hInstance: hinst.into(), lpszClassName: cls.pcwstr(), hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), ..Default::default() };
        RegisterClassExW(&wc);
        // These are session state, not properties of a particular swap chain.
        let mut spotlight = false;
        let mut locked = false;
        let mut gaming = false;
        'outer: loop {
            let v = virtual_rect();
            let mons = monitors();
            let title = WStr::new("Mac Desktop Wallpaper");
            SPOTLIGHT.store(spotlight, Ordering::Relaxed);
            let ex = if spotlight { WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST } else { WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE };
            let hwnd = CreateWindowExW(ex, cls.pcwstr(), title.pcwstr(), WS_POPUP, v.0, v.1, v.2, v.3, None, None, Some(hinst.into()), None)?;
            let hidden = HIDDEN.load(Ordering::Relaxed);
            let parent = if spotlight || hidden { HWND::default() } else { desktop_workerw() };
            if hidden {
            } else if spotlight {
                // (the lock screen's clock stays above it)
                let below = crate::ui::lock::wallpaper_below().filter(|h| IsWindow(Some(*h)).as_bool());
                let _ = SetWindowPos(hwnd, Some(below.unwrap_or(HWND_TOPMOST)), v.0, v.1, v.2, v.3, SWP_NOACTIVATE);
            } else if !parent.is_invalid() {
                let _ = SetParent(hwnd, Some(parent));
                let mut pr = RECT::default();
                let _ = GetWindowRect(parent, &mut pr);
                let _ = SetWindowPos(hwnd, None, v.0 - pr.left, v.1 - pr.top, v.2, v.3, SWP_NOZORDER | SWP_NOACTIVATE);
            } else {
                let _ = SetWindowPos(hwnd, Some(HWND_BOTTOM), v.0, v.1, v.2, v.3, SWP_NOACTIVATE);
            }
            if scenes::is_scene(&cfg.scene) {
                // the same world goes on through a rebuild (displays, the idle screen)
                if scene.as_ref().map(|s| s.id != cfg.scene).unwrap_or(true) {
                    scene = None;
                    match scenes::Scene::new(&g, &cfg.scene) {
                        Ok(s) => scene = Some(s),
                        Err(e) => log_line(&format!("[wall] scene {}: {e}", cfg.scene)),
                    }
                }
            } else {
                scene = None;
            }
            if cfg.scene == "dancers" {
                if dn.is_none() {
                    match dance::Dance::new(&g) {
                        Ok(d) => dn = Some(d),
                        Err(e) => log_line(&format!("[wall] dancers: {e}")),
                    }
                }
            } else {
                dn = None;
            }
            if scene.is_some() || dn.is_some() {
                fl = None;
            } else if fl.is_none() {
                let mut f = flux::Flux::new(&g)?;
                f.kind_override = cfg.kind;
                fl = Some(f);
            }
            if let Some(f) = fl.as_mut() {
                f.music = cfg.music;
            }
            if let Some(d) = dn.as_mut() {
                d.music = cfg.music;
            }
            let scale = match &scene {
                Some(s) => scene_scale(&cfg.quality) * s.res_factor(),
                None => quality_scale(&cfg.quality),
            };
            let (rw, rh) = (((v.2 as f32 * scale) as u32).max(64), ((v.3 as f32 * scale) as u32).max(64));
            let mode_now = shared.mode.load(Ordering::Relaxed);
            let target = Target::new(&g, hwnd, rw, rh, mode_now == 1)?;
            let fin = g.tex(rw, rh, DXGI_FORMAT_B8G8R8A8_UNORM)?;
            let mut feed = Feed::new(&g, rw, rh)?;
            if let Some(f) = fl.as_mut() {
                f.resize(&g, rw, rh, frame_disps(v, &mons), false);
            }
            if let Some(d) = dn.as_mut() {
                d.resize(&g, rw, rh, frame_disps(v, &mons));
            }
            if !hidden {
                let _ = ShowWindow(hwnd, SW_SHOWNA);
            }
            log_line(&format!("[wall] {}x{} span, rendering {} at {rw}x{rh}, parent {:?}", v.2, v.3, scene.as_ref().map(|s| s.id).unwrap_or(if dn.is_some() { "dancers" } else { "flux" }), parent.0));

            let mut freq = 0i64;
            let _ = windows::Win32::System::Performance::QueryPerformanceFrequency(&mut freq);
            let qpc = || {
                let mut c = 0i64;
                let _ = windows::Win32::System::Performance::QueryPerformanceCounter(&mut c);
                c as f64 / freq as f64
            };
            let timer = CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0).unwrap_or_default();
            let t0 = qpc();
            let mut last = t0;
            let mut sim_t = 0.0f64;
            let mut fullscreen = false;
            let mut next_check = 0.0;
            let mut last_mouse = POINT { x: i32::MIN, y: 0 };
            let mut mouse_moved_at = -99.0;
            let mut was_down = false;
            let mut need_frame = true;
            let mut first = true;
            loop {
                // window messages (we are a child of Explorer's window: never leave them waiting)
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let mut rebuild = false;
                while let Ok(c) = rx.try_recv() {
                    match c {
                        Cmd::Stop => {
                            let _ = SetParent(hwnd, None);
                            let _ = DestroyWindow(hwnd);
                            levels.on.store(false, Ordering::Relaxed);
                            break 'outer;
                        }
                        Cmd::Locked(l) => {
                            locked = l;
                            need_frame = true;
                        }
                        Cmd::Gaming(on) => {
                            gaming = on;
                            if !on {
                                next_check = 0.0;
                                need_frame = true;
                            }
                        }
                        Cmd::Spotlight(on) => {
                            if on != spotlight {
                                spotlight = on;
                                rebuild = true;
                            }
                        }
                        Cmd::Config(c) => {
                            if c.quality != cfg.quality || c.scene != cfg.scene {
                                rebuild = true;
                            }
                            if let Some(f) = fl.as_mut() {
                                if c.kind != f.kind_override {
                                    f.kind_override = c.kind;
                                    f.change_soon();
                                }
                                f.music = c.music;
                            }
                            if let Some(d) = dn.as_mut() {
                                d.music = c.music;
                            }
                            cfg = c;
                            need_frame = true;
                        }
                    }
                }
                let now = qpc() - t0;
                if now > next_check {
                    next_check = now + 1.0;
                    fullscreen = !gaming && occlusion(&mons).1;
                    // Explorer restarted, or the window was pushed around: rebuild
                    if !parent.is_invalid() && !IsWindow(Some(parent)).as_bool() {
                        rebuild = true;
                    }
                    let nv = virtual_rect();
                    // Display mode changes are broadcast once to every shell window.
                    // A refresh-rate switch alone needs no new buffers. While playing,
                    // defer even real resizes until the wallpaper is visible again.
                    if !gaming && (nv != v || monitors() != mons) {
                        rebuild = true;
                    }
                    if shared.mode.load(Ordering::Relaxed) != mode_now {
                        rebuild = true;
                    }
                }
                if rebuild {
                    let _ = SetParent(hwnd, None);
                    let _ = DestroyWindow(hwnd);
                    if !timer.is_invalid() {
                        let _ = CloseHandle(timer);
                    }
                    drop(target);
                    continue 'outer;
                }
                // up over everything, nothing covers it (and it is not beside a game)
                if spotlight || hidden {
                    fullscreen = false;
                }
                let paused = ((locked || gaming) && !need_frame) || shared.diag_pause.load(Ordering::Relaxed);
                let bits = shared.diag_bits.load(Ordering::Relaxed);
                levels.on.store(cfg.audio && !paused && bits & 1 == 0, Ordering::Relaxed);
                if paused {
                    let _ = MsgWaitForMultipleObjects(None, false, 250, QS_ALLINPUT);
                    last = qpc();
                    continue;
                }
                // pacing: the frame time we want (Present(1) holds us to the display)
                if bits & 4 != 0 {
                    let _ = MsgWaitForMultipleObjects(None, false, 10, QS_ALLINPUT);
                }
                let df = shared.diag_fps.load(Ordering::Relaxed);
                // the 3D worlds go no faster than 60 (they glide slowly; more would only cost)
                let fps = if df > 0 {
                    df
                } else if fullscreen {
                    30
                } else if (scene.is_some() || dn.is_some()) && (cfg.fps == 0 || cfg.fps > 60) {
                    60
                } else {
                    cfg.fps
                };
                if fps > 0 && fps < 120 && !first {
                    let due = last + 1.0 / fps as f64 - 0.0015;
                    let wait = due - qpc();
                    if wait > 0.0005 && !timer.is_invalid() {
                        let li = -((wait * 1e7) as i64);
                        let _ = SetWaitableTimerEx(timer, &li, 0, None, None, None, 0);
                        let _ = MsgWaitForMultipleObjects(Some(&[timer]), false, 100, QS_ALLINPUT);
                    }
                }
                first = false;
                let tn = qpc();
                let dt = ((tn - last) as f32).clamp(0.001, 0.05);
                last = tn;
                sim_t += dt as f64;

                // pointer and clicks on the desktop
                let mut input = flux::Input { audio: levels.get(), ..Default::default() };
                if cfg.mouse {
                    let mut p = POINT::default();
                    let _ = GetCursorPos(&mut p);
                    let fx = (p.x - v.0) as f32 / v.3 as f32;
                    let fy = (p.y - v.1) as f32 / v.3 as f32;
                    if p.x != last_mouse.x || p.y != last_mouse.y {
                        if last_mouse.x != i32::MIN {
                            input.ptr_vel = (((p.x - last_mouse.x) as f32 / v.3 as f32) / dt * 0.02, ((p.y - last_mouse.y) as f32 / v.3 as f32) / dt * 0.02);
                        }
                        last_mouse = p;
                        mouse_moved_at = sim_t;
                    }
                    if sim_t - mouse_moved_at < 2.0 {
                        input.ptr = Some((fx, fy));
                    }
                    let swapped = GetSystemMetrics(SM_SWAPBUTTON) != 0;
                    let down = (GetAsyncKeyState(if swapped { 2 } else { 1 }) as u16 & 0x8000) != 0;
                    if down && !was_down && desktop_at(p.x, p.y) {
                        input.clicks.push((fx, fy));
                    }
                    was_down = down;
                }
                if bits & 2 == 0 {
                    if let Some(sc) = scene.as_mut() {
                        sc.frame(&g, sim_t, dt, cfg.music.raw(&input.audio), &fin.rtv, fin.w, fin.h);
                    } else if let Some(d) = dn.as_mut() {
                        d.frame(&g, sim_t, dt, &input.audio, &fin.rtv, fin.w, fin.h);
                    } else if let Some(f) = fl.as_mut() {
                        f.frame(&g, sim_t, dt, &input, &fin.rtv, fin.w, fin.h);
                    }
                }
                if bits & 4 == 0 {
                    if let Ok(bb) = target.sc.GetBuffer::<ID3D11Texture2D>(0) {
                        g.ctx.CopyResource(&bb, &fin.tex);
                    }
                }
                if shared.want_backdrop.load(Ordering::Relaxed) {
                    feed.run(&g, &fin, &shared, v, now);
                }
                if shared.want_picture.swap(false, Ordering::Relaxed) {
                    let main = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
                    *shared.picture.lock().unwrap() = cut_out(&read_tex(&g, &fin), fin.w, fin.h, v, main);
                }
                let r = if bits & 4 == 0 { target.sc.Present(1, DXGI_PRESENT(0)) } else { g.ctx.Flush(); S_OK };
                if r == DXGI_ERROR_DEVICE_REMOVED || r == DXGI_ERROR_DEVICE_RESET {
                    log_line("[wall] GPU device lost");
                    let _ = SetParent(hwnd, None);
                    let _ = DestroyWindow(hwnd);
                    return Err(Error::from(r));
                }
                need_frame = false;
                shared.frames.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    Ok(())
}

/// `--leak-flux [w h secs]`: Flux frames offscreen at about 100 per second of real time,
/// with the process heap counted before and after.
pub fn leak_flux(w: u32, h: u32, secs: f32) {
    let Ok(g) = gpu::G::new() else { return };
    let Ok(mut fl) = flux::Flux::new(&g) else { return };
    let v = virtual_rect();
    let mons = monitors();
    fl.resize(&g, w, h, frame_disps(v, &mons), false);
    let Ok(fin) = g.tex(w, h, DXGI_FORMAT_B8G8R8A8_UNORM) else { return };
    let t0 = std::time::Instant::now();
    let mut last = 0.0f64;
    let mut frame = |until: f32| {
        while t0.elapsed().as_secs_f32() < until {
            let t = t0.elapsed().as_secs_f64();
            let dt = ((t - last) as f32).clamp(0.001, 0.05);
            last = t;
            fl.frame(&g, t, dt, &flux::Input::default(), &fin.rtv, fin.w, fin.h);
            unsafe { g.ctx.Flush() };
            std::thread::sleep(std::time::Duration::from_millis(9));
        }
    };
    frame(5.0);
    let a = crate::selftest::heap_census();
    frame(5.0 + secs);
    let _ = read_tex(&g, &fin);
    let b = crate::selftest::heap_census();
    for l in crate::selftest::census_diff(&a, &b) {
        log_line(&format!("[rs] leak-flux {w}x{h} {secs}s: {l}"));
    }
}

/// The wallpaper thread's once-a-second checks (leak census).
pub fn occlusion_probe() {
    let mons = monitors();
    let _ = occlusion(&mons);
    let _ = virtual_rect();
    unsafe {
        let _ = IsWindow(Some(desktop_workerw()));
    }
}

/// `--leak-test`: the wallpaper thread's per-frame work (Flux, the UI feed, the occlusion
/// check) offscreen, measured by the caller.
pub fn leak_probe(measure: &mut dyn FnMut(&str, usize, &mut dyn FnMut(usize))) {
    let Ok(g) = gpu::G::new() else { return };
    let Ok(mut fl) = flux::Flux::new(&g) else { return };
    let (w, h) = (1920u32, 540u32);
    let v = virtual_rect();
    let mons = monitors();
    fl.resize(&g, w, h, frame_disps(v, &mons), false);
    let Ok(fin) = g.tex(w, h, DXGI_FORMAT_B8G8R8A8_UNORM) else { return };
    let Ok(mut feed) = Feed::new(&g, w, h) else { return };
    let shared = Shared { backdrop: Mutex::new(None), notify: AtomicIsize::new(0), running: AtomicBool::new(true), want_backdrop: AtomicBool::new(true), want_picture: AtomicBool::new(false), picture: Mutex::new(None), diag_fps: std::sync::atomic::AtomicU32::new(0), diag_pause: AtomicBool::new(false), diag_bits: std::sync::atomic::AtomicU32::new(0), mode: std::sync::atomic::AtomicU32::new(0), frames: std::sync::atomic::AtomicU64::new(0), levels: audio::Levels::idle() };
    measure("occlusion", 1000, &mut |_| {
        let _ = occlusion(&mons);
    });
    let mut t = 0.0f64;
    measure("flux-frame+feed", 4000, &mut |i| {
        t += 1.0 / 60.0;
        let input = flux::Input::default();
        fl.frame(&g, t, 1.0 / 60.0, &input, &fin.rtv, fin.w, fin.h);
        feed.run(&g, &fin, &shared, v, t * 4.0);
        if i % 16 == 0 {
            let _ = read_tex(&g, &feed.small);
        }
        let _ = shared.backdrop.lock().unwrap().take();
    });
    // the real swap chain path, on a window placed off every display
    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else { return };
        let cls = WStr::new("MacDesktopLeakProbe");
        let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(wndproc), hInstance: hinst.into(), lpszClassName: cls.pcwstr(), ..Default::default() };
        RegisterClassExW(&wc);
        let title = WStr::new("leak probe");
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, cls.pcwstr(), title.pcwstr(), WS_POPUP, -30000, -30000, w as i32, h as i32, None, None, Some(hinst.into()), None) else { return };
        let _ = ShowWindow(hwnd, SW_SHOWNA);
        if let Ok(target) = Target::new(&g, hwnd, w, h, false) {
            measure("flux+present", 2000, &mut |_| {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                t += 1.0 / 60.0;
                fl.frame(&g, t, 1.0 / 60.0, &flux::Input::default(), &fin.rtv, fin.w, fin.h);
                if let Ok(bb) = target.sc.GetBuffer::<ID3D11Texture2D>(0) {
                    g.ctx.CopyResource(&bb, &fin.tex);
                }
                feed.run(&g, &fin, &shared, v, t * 4.0);
                let _ = shared.backdrop.lock().unwrap().take();
                let _ = target.sc.Present(1, DXGI_PRESENT(0));
            });
        }
        let _ = DestroyWindow(hwnd);
    }
}

// ------------------------------------------------------------------ offscreen preview
/// Renders the scene offscreen and saves PNGs (to check the look without touching the
/// desktop): a 2-display span, frames over time and through a change of piece.
pub fn preview(out: &std::path::Path, kind: Option<u32>, secs: f32, music: bool) {
    let g = match gpu::G::new() {
        Ok(g) => g,
        Err(e) => {
            log_line(&format!("[wall] preview gpu: {e}"));
            return;
        }
    };
    let mut fl = match flux::Flux::new(&g) {
        Ok(f) => f,
        Err(e) => {
            log_line(&format!("[wall] preview flux: {e}"));
            return;
        }
    };
    let (w, h) = (1920u32, 540u32);
    fl.kind_override = kind;
    fl.hold = (secs * 0.45, secs * 0.45);
    fl.crossfade = secs * 0.35;
    let disps = vec![flux::Disp { x: 0.8889, y: 0.5, hw: 0.8889, hh: 0.5 }, flux::Disp { x: 2.6667, y: 0.5, hw: 0.8889, hh: 0.5 }];
    fl.resize(&g, w, h, disps, false);
    let fin = g.tex(w, h, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
    let wic: windows::Win32::Graphics::Imaging::IWICImagingFactory = unsafe { windows::Win32::System::Com::CoCreateInstance(&windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER).unwrap() };
    let dt = 1.0 / 60.0;
    let total = (secs / dt) as u32;
    let shots = [0.2f32, 0.44, 0.55, 0.65, 0.8, 0.999];
    let mut si = 0;
    let t0 = std::time::Instant::now();
    for i in 0..total {
        let t = i as f64 * dt as f64;
        let input = flux::Input { audio: if music { audio::fake(t) } else { audio::Snap::default() }, ..Default::default() };
        fl.frame(&g, t, dt, &input, &fin.rtv, w, h);
        if si < shots.len() && i as f32 >= shots[si] * total as f32 {
            let px = read_tex(&g, &fin);
            let p = out.join(format!("flux-{}{}-{si}.png", kind.map(|k| k.to_string()).unwrap_or_else(|| "r".into()), if music { "m" } else { "" }));
            let _ = crate::gfx::save_png(&wic, &p, w, h, &px, false);
            si += 1;
        }
    }
    log_line(&format!("[wall] preview {total} frames in {:.2}s", t0.elapsed().as_secs_f32()));
}

/// `--dance-preview <dir> [secs]`: Neon Dancers offscreen over a made-up track (two
/// displays side by side): stills at a few moments, and the time a frame takes.
pub fn dance_preview(out: &std::path::Path, secs: f32) {
    let g = match gpu::G::new() {
        Ok(g) => g,
        Err(e) => return log_line(&format!("[wall] dance preview gpu: {e}")),
    };
    let mut d = match dance::Dance::new(&g) {
        Ok(d) => d,
        Err(e) => return log_line(&format!("[wall] dance preview: {e}")),
    };
    let (w, h) = (1920u32, 540u32);
    d.resize(&g, w, h, vec![flux::Disp { x: 0.8889, y: 0.5, hw: 0.8889, hh: 0.5 }, flux::Disp { x: 2.6667, y: 0.5, hw: 0.8889, hh: 0.5 }]);
    let fin = g.tex(w, h, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
    let wic: windows::Win32::Graphics::Imaging::IWICImagingFactory = unsafe { windows::Win32::System::Com::CoCreateInstance(&windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER).unwrap() };
    let dt = 1.0 / 60.0;
    let total = (secs / dt) as u32;
    let n = 10;
    let mut si = 0;
    let t0 = std::time::Instant::now();
    for i in 0..total {
        let t = i as f64 * dt as f64;
        d.frame(&g, t, dt, &audio::fake(t), &fin.rtv, w, h);
        if si < n && i >= (si + 1) * total / (n + 1) {
            let px = read_tex(&g, &fin);
            let _ = crate::gfx::save_png(&wic, &out.join(format!("dance-{si}.png")), w, h, &px, false);
            si += 1;
        }
    }
    log_line(&format!("[wall] dance preview {total} frames in {:.2}s", t0.elapsed().as_secs_f32()));
    let (lw, lh) = (2560u32, 720u32);
    let big = g.tex(lw, lh, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
    d.resize(&g, lw, lh, vec![]);
    d.frame(&g, 0.0, dt, &audio::fake(0.0), &big.rtv, lw, lh);
    let _ = read_tex(&g, &big);
    let t1 = std::time::Instant::now();
    for i in 0..60 {
        let t = 30.0 + i as f64 / 60.0;
        d.frame(&g, t, dt, &audio::fake(t), &big.rtv, lw, lh);
    }
    let _ = read_tex(&g, &big);
    log_line(&format!("[wall] dancers: {:.2} ms a frame at {lw}x{lh} (CPU+GPU)", t1.elapsed().as_secs_f64() * 1000.0 / 60.0));
}

/// `--dance-model <dir> [world]`: the Neon Dancers' body on contact sheets (nine views of
/// 640x360 on a 1920x1080 sheet): standing from all sides and close up, then nine moves,
/// twice. With a world name (city, shelves, corridor, room, shaft, forest), nine views of
/// that world instead.
pub fn dance_model(out: &std::path::Path, world: Option<&str>) {
    use human::v3;
    let g = match gpu::G::new() {
        Ok(g) => g,
        Err(e) => return log_line(&format!("[wall] dance model gpu: {e}")),
    };
    let t0 = std::time::Instant::now();
    let _ = human::body();
    log_line(&format!("[wall] body built in {:.3}s", t0.elapsed().as_secs_f32()));
    let mut d = match dance::Dance::new(&g) {
        Ok(d) => d,
        Err(e) => return log_line(&format!("[wall] dance model: {e}")),
    };
    let (w, h) = (1920u32, 1080u32);
    let tw = 16.0 / 9.0 / 6.0;
    let disps: Vec<flux::Disp> = (0..9).map(|i| flux::Disp { x: (2 * (i % 3) + 1) as f32 * tw, y: (2 * (i / 3) + 1) as f32 / 6.0, hw: tw, hh: 1.0 / 6.0 }).collect();
    d.resize(&g, w, h, disps);
    let fin = g.tex(w, h, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
    let wic: windows::Win32::Graphics::Imaging::IWICImagingFactory = unsafe { windows::Win32::System::Com::CoCreateInstance(&windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER).unwrap() };
    let shoot = |d: &mut dance::Dance, name: &str| {
        for _ in 0..3 {
            d.frame(&g, 1.0, 1.0 / 60.0, &audio::Snap::default(), &fin.rtv, w, h);
        }
        let px = read_tex(&g, &fin);
        let _ = crate::gfx::save_png(&wic, &out.join(name), w, h, &px, false);
    };
    let o = v3(0.0, 0.0, 0.0);
    if let Some(wn) = world {
        let kind = match wn {
            "shelves" => dance::Kind::Shelves,
            "corridor" => dance::Kind::Corridor,
            "room" => dance::Kind::Room,
            "shaft" => dance::Kind::Shaft,
            "forest" => dance::Kind::Forest,
            _ => dance::Kind::City,
        };
        d.show_world(kind, 7);
        for i in 0..4 {
            d.frame(&g, i as f64 * 0.5, 1.0 / 60.0, &audio::Snap::default(), &fin.rtv, w, h);
        }
        let px = read_tex(&g, &fin);
        let _ = crate::gfx::save_png(&wic, &out.join(format!("world-{wn}.png")), w, h, &px, false);
        return;
    }
    let c = v3(0.0, 0.95, 0.0);
    d.fix(dance::Fixed {
        world: None,
        seed: 1,
        dancers: vec![(o, 0.0, moves::IDLE, 0.0)],
        cams: vec![
            (v3(0.0, 1.0, 3.6), c, 0.62),
            (v3(2.4, 1.25, 2.6), c, 0.62),
            (v3(3.6, 1.0, 0.0), c, 0.62),
            (v3(0.0, 1.2, -3.6), c, 0.62),
            (v3(0.0, 1.7, 0.62), v3(0.0, 1.69, 0.0), 0.62),
            (v3(0.36, 1.73, 0.5), v3(0.0, 1.69, 0.02), 0.62),
            (v3(0.3, 1.3, 1.3), v3(0.0, 1.24, 0.0), 0.72),
            (v3(0.75, 0.95, 0.55), v3(0.27, 0.9, 0.05), 0.5),
            (v3(0.4, 0.55, 2.2), v3(0.0, 1.2, 0.0), 1.0),
        ],
    });
    shoot(&mut d, "model-a.png");
    let mv = [moves::GROOVE, moves::ARMSUP, moves::SQUAT, moves::KICK, moves::JUMP, moves::WAVE, moves::POP, moves::CART, moves::HAND];
    for (k, beat) in [(0, 0.5f64), (1, 1.3), (2, 2.6)] {
        let dancers: Vec<(human::V3, f32, usize, f64)> = mv.iter().enumerate().map(|(i, m)| (v3((i as f32 - 4.0) * 4.0, 0.0, 0.0), 0.0, *m, beat)).collect();
        let cams: Vec<(human::V3, human::V3, f32)> = (0..9).map(|i| (v3((i as f32 - 4.0) * 4.0, 1.1, 4.4), v3((i as f32 - 4.0) * 4.0, 1.0, 0.0), 0.62)).collect();
        d.fix(dance::Fixed { world: None, seed: 1, dancers, cams });
        shoot(&mut d, &format!("model-moves{k}.png"));
    }
}

/// `--wall-loop-test`: the real wallpaper loop in a window that is never shown (nothing on
/// the desktop changes), switching from Flux through each 3D world and back; logs the
/// frame rate each one ran at.
pub fn loop_test() {
    HIDDEN.store(true, Ordering::Relaxed);
    let mut cfg = Config { scene: "flux".into(), quality: "high".into(), fps: 0, audio: false, mouse: false, kind: None, music: Music::default() };
    let mut w = Wallpaper::start(cfg.clone(), HWND::default());
    w.shared.want_backdrop.store(false, Ordering::Relaxed);
    for id in ["flux", "space", "islands", "city", "cave", "ocean", "dancers", "flux"] {
        cfg.scene = id.into();
        w.send(Cmd::Config(cfg.clone()));
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let f0 = w.shared.frames.load(Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_secs(2));
        let f1 = w.shared.frames.load(Ordering::Relaxed);
        log_line(&format!("[wall] loop test {id}: {:.0} fps", (f1 - f0) as f64 / 2.0));
        if !w.shared.running.load(Ordering::Relaxed) {
            log_line("[wall] loop test: the loop stopped");
            break;
        }
    }
    w.send(Cmd::Stop);
    if let Some(t) = w.thread.take() {
        let _ = t.join();
    }
}

/// `--scene-preview <dir> <scene> [secs...]`: stills of a 3D wallpaper at those times of
/// flight (each on its own run, as if it had been flying that long), and the GPU time of
/// one frame at the size the live wallpaper renders it.
pub fn scene_preview(out: &std::path::Path, id: &str, times: &[f64]) {
    let g = match gpu::G::new() {
        Ok(g) => g,
        Err(e) => return log_line(&format!("[wall] scene preview gpu: {e}")),
    };
    let (w, h) = (1920u32, 540u32);
    let fin = g.tex(w, h, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
    let wic: windows::Win32::Graphics::Imaging::IWICImagingFactory = unsafe { windows::Win32::System::Com::CoCreateInstance(&windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER).unwrap() };
    for (n, &t) in times.iter().enumerate() {
        let mut sc = match scenes::Scene::new(&g, id) {
            Ok(s) => s,
            Err(e) => return log_line(&format!("[wall] scene {id}: {e}")),
        };
        // fly there in big steps (the camera paths integrate), then the frame
        let mut tt = 0.0;
        while tt < t {
            let step = (t - tt).min(0.1);
            tt += step;
            sc.frame_cam(tt, step as f32);
        }
        sc.frame(&g, t, 1.0 / 60.0, [0.3, 0.2, 0.1], &fin.rtv, w, h);
        let px = read_tex(&g, &fin);
        let _ = crate::gfx::save_png(&wic, &out.join(format!("scene-{id}-{n}.png")), w, h, &px, false);
    }
    // timing at the live size (2560 x 720 for two 1440p displays at balanced quality)
    let (lw, lh) = (2560u32, 720u32);
    let big = g.tex(lw, lh, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
    // the same four worlds every time (fixed seeds), so timings compare between builds
    let mut total = 0.0;
    let mut worst = 0.0f64;
    for seed in 1..=4 {
        let Ok(mut sc) = scenes::Scene::new(&g, id) else { break };
        sc.reseed(seed * 7919);
        sc.frame(&g, 100.0, 0.016, [0.0; 3], &big.rtv, lw, lh);
        let _ = read_tex(&g, &big);
        let t0 = std::time::Instant::now();
        for i in 0..30 {
            sc.frame(&g, 100.0 + i as f64 / 60.0, 1.0 / 60.0, [0.0; 3], &big.rtv, lw, lh);
        }
        let _ = read_tex(&g, &big);
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / 30.0;
        total += ms;
        worst = worst.max(ms);
    }
    log_line(&format!("[wall] scene {id}: {:.2} ms a frame at {lw}x{lh} (worst {:.2})", total / 4.0, worst));
}

/// The main display (its corner is at 0, 0) out of a picture of the whole span `v`.
fn cut_out(px: &[u8], w: u32, h: u32, v: (i32, i32, i32, i32), main: (i32, i32)) -> Option<(Vec<u8>, u32, u32)> {
    if v.2 <= 0 || v.3 <= 0 || px.len() < (w * h * 4) as usize {
        return None;
    }
    let to = |a: i32, span: i32, n: u32| ((a as i64 * n as i64 / span as i64).clamp(0, n as i64)) as usize;
    let (x0, x1) = (to(-v.0, v.2, w), to(main.0 - v.0, v.2, w));
    let (y0, y1) = (to(-v.1, v.3, h), to(main.1 - v.1, v.3, h));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut out = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
    for y in y0..y1 {
        out.extend_from_slice(&px[(y * w as usize + x0) * 4..(y * w as usize + x1) * 4]);
    }
    Some((out, (x1 - x0) as u32, (y1 - y0) as u32))
}

pub fn read_tex(g: &gpu::G, t: &gpu::Tex) -> Vec<u8> {
    unsafe {
        let d = D3D11_TEXTURE2D_DESC {
            Width: t.w,
            Height: t.h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut st = None;
        if g.dev.CreateTexture2D(&d, None, Some(&mut st)).is_err() {
            return vec![];
        }
        let st = st.unwrap();
        g.ctx.CopyResource(&st, &t.tex);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        let mut px = vec![0u8; (t.w * t.h * 4) as usize];
        if g.ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m)).is_ok() {
            for y in 0..t.h as usize {
                std::ptr::copy_nonoverlapping((m.pData as *const u8).add(y * m.RowPitch as usize), px.as_mut_ptr().add(y * t.w as usize * 4), t.w as usize * 4);
            }
            g.ctx.Unmap(&st, 0);
        }
        px
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn the_main_display_is_cut_out() {
        // two displays side by side, the main one on the right, drawn at half the size
        let px: Vec<u8> = (0..8 * 2).flat_map(|i| [i as u8, 0, 0, 255]).collect();
        let (p, w, h) = cut_out(&px, 8, 2, (-8, 0, 16, 4), (8, 4)).unwrap();
        assert_eq!((w, h), (4, 2));
        assert_eq!(p.chunks(4).map(|c| c[0]).collect::<Vec<_>>(), [4, 5, 6, 7, 12, 13, 14, 15]);
        assert!(cut_out(&px, 8, 2, (0, 0, 0, 0), (8, 4)).is_none());
        assert!(cut_out(&[], 8, 2, (0, 0, 16, 4), (8, 4)).is_none());
    }

    #[test]
    #[ignore = "runs the real GPU loop in a hidden window"]
    fn game_pauses_and_resumes_wallpaper() {
        HIDDEN.store(true, Ordering::Relaxed);
        let cfg = Config {
            scene: "flux".into(), quality: "low".into(), fps: 30,
            audio: false, mouse: false, kind: None, music: Music::default(),
        };
        let mut wall = Wallpaper::start(cfg, HWND::default());
        let frames = || wall.shared.frames.load(Ordering::Relaxed);
        let wait_for_frames = |start| {
            let at = Instant::now();
            while frames() < start + 3 && at.elapsed() < Duration::from_secs(8) {
                std::thread::sleep(Duration::from_millis(25));
            }
            assert!(frames() >= start + 3);
        };
        wait_for_frames(0);
        wall.send(Cmd::Gaming(true));
        std::thread::sleep(Duration::from_millis(500));
        let stopped = frames();
        std::thread::sleep(Duration::from_millis(750));
        assert_eq!(frames(), stopped);
        wall.send(Cmd::Gaming(false));
        wait_for_frames(stopped);
        println!("Frames before pause: {stopped}, after resuming: {}", frames());
        wall.send(Cmd::Stop);
        wall.thread.take().unwrap().join().unwrap();
        HIDDEN.store(false, Ordering::Relaxed);
    }
}
