// The lock screen: the wallpaper, the time, who is signed in, and nothing else until Windows
// Hello says that it is the user. Windows' own lock lives on a desktop of its own where no
// program can draw, so this one is a curtain in front of everything: it takes every click and
// every key, keeps itself on top, and whatever happens that it cannot answer for ends at the
// real lock (LockWorkStation). The PIN is asked by Windows: this program never sees it.
//
// The windows, from the top down:
//   the dialog of Windows Hello while it is asked, and what the app lets through (above())
//   front   one per display, clear: takes every click; on the main display the clock and the rest
//   the live wallpaper, if it runs (wall::Cmd::Spotlight, asked for with LockAct::WallpaperUp)
//   back    one per display, opaque: the wallpaper's picture, soft
//   floor   black and larger than all displays, so that one that appears is covered at once
//   the guard's black windows (another process: they are still there when the app dies)
//
// All of them are pictures of the composition engine: they fade and glide without new frames
// from here, and what is drawn is drawn once (the clock once a minute). Nothing of it exists
// while the lock is open.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering::Relaxed};

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::Matrix3x2;

use super::{Ev, Flags, Hits, Mon, Svgs, FLAGS};
use crate::gfx::*;
use crate::sys::info::Media;
use crate::sys::session::{self, Hello};
use crate::sys::win;
use crate::util::{clamp, from_wide, lerp};

// ------------------------------------------------------------------ the keyboard
/// The lock is up: the app's keyboard hook asks swallow() about every key.
static UP: AtomicBool = AtomicBool::new(false);
/// The dialog of Windows Hello while it is on the screen.
static DIALOG: AtomicIsize = AtomicIsize::new(0);
static NOTIFY: AtomicIsize = AtomicIsize::new(0);
static MSG: AtomicU32 = AtomicU32::new(0);
/// Keys whose press was taken: their release is taken too, every other release gets through.
static TAKEN: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// What the lock's own message says (its wParam); 0 = Windows Hello has answered.
const KEY: usize = 1;
const WIN_L: usize = 2;

#[derive(Clone, Copy, Default, Debug)]
struct Mods {
    alt: bool,
    ctrl: bool,
    altgr: bool,
    win: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Verdict {
    Pass,
    Take,
    /// taken, and Windows Hello is asked
    Ask,
    /// taken, and the real lock comes (Win+L)
    Windows,
}

/// What happens to a key that goes down while the lock is up. `typing` = the dialog of Windows
/// Hello has the focus. Shift changes nothing.
fn decide(vk: u32, m: Mods, typing: bool) -> Verdict {
    use Verdict::*;
    match vk {
        // volume, what plays, and the PC's own sleep key
        0xad..=0xb3 | 0x5f => return Pass,
        // Win alone opens Start
        0x5b | 0x5c => return Take,
        // Shift, Ctrl, Alt and the locks do nothing alone (0xe8 is no key: win::focus sends it)
        0x10..=0x12 | 0xa0..=0xa5 | 0x14 | 0x90 | 0x91 | 0xe8 => return Pass,
        _ => {}
    }
    if m.win {
        return if vk == b'L' as u32 { Windows } else { Take };
    }
    match vk {
        // Print Screen, the menu key, a browser's and a launcher's keys
        0x2c | 0x5d | 0xa6..=0xac | 0xb4..=0xb7 => return Take,
        _ => {}
    }
    // Alt+Tab, Alt+Esc, Alt+F4, Alt+Space, Ctrl+Esc, Ctrl+Shift+Esc and every other combination;
    // AltGr is Ctrl+Alt to Windows and writes characters
    if (m.alt || m.ctrl) && !(m.altgr && typing && !matches!(vk, 0x09 | 0x1b | 0x20 | 0x70..=0x87)) {
        return Take;
    }
    if typing {
        return Pass;
    }
    match vk {
        0x1b => Take, // Esc asks for nothing
        _ => Ask,
    }
}

/// For the app's low-level keyboard hook, before anything else in it and for injected keys too:
/// true = this key goes no further. Alt, Ctrl and Win are looked up here as well, so a caller
/// that does not know them may pass false. Never waits.
pub fn swallow(vk: u32, down: bool, alt: bool, ctrl: bool, _shift: bool, win: bool) -> bool {
    let slot = &TAKEN[(vk as usize >> 6) & 3];
    let bit = 1u64 << (vk & 63);
    if !down {
        return slot.fetch_and(!bit, Relaxed) & bit != 0;
    }
    if !UP.load(Relaxed) {
        slot.fetch_and(!bit, Relaxed);
        return false;
    }
    let held = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) as u16 & 0x8000 != 0 };
    let taken = |k: usize| TAKEN[k >> 6].load(Relaxed) >> (k & 63) & 1 != 0;
    let m = Mods { alt: alt || held(VK_MENU), ctrl: ctrl || held(VK_CONTROL), altgr: held(VK_RMENU), win: win || taken(0x5b) || taken(0x5c) };
    let dialog = DIALOG.load(Relaxed);
    let typing = dialog != 0 && unsafe { GetForegroundWindow() }.0 as isize == dialog;
    let v = decide(vk, m, typing);
    if v == Verdict::Pass {
        slot.fetch_and(!bit, Relaxed);
        return false;
    }
    let first = slot.fetch_or(bit, Relaxed) & bit == 0;
    if first && matches!(v, Verdict::Ask | Verdict::Windows) {
        let what = if v == Verdict::Ask { KEY } else { WIN_L };
        unsafe {
            let _ = PostMessageW(Some(HWND(NOTIFY.load(Relaxed) as *mut _)), WM_APP + MSG.load(Relaxed), WPARAM(what), LPARAM(0));
        }
    }
    true
}

// ------------------------------------------------------------------ the world outside
/// A question to Windows Hello.
pub trait Ask {
    fn answer(&self) -> Option<Hello>;
    fn cancel(&self);
}
impl Ask for session::Asked {
    fn answer(&self) -> Option<Hello> {
        session::Asked::answer(self)
    }
    fn cancel(&self) {
        session::Asked::cancel(self)
    }
}

/// Everything the lock wants from Windows, so that tests can stand in for it.
pub trait Sys {
    fn now(&self) -> f64 {
        crate::util::now()
    }
    fn displays(&self) -> Vec<Mon> {
        super::monitors()
    }
    /// A game has the display for itself, or nobody sits at this PC: only the real lock will do.
    fn cannot_cover(&self) -> bool {
        use windows::Win32::UI::Shell::*;
        session::remote() || unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
    }
    fn lock_windows(&self) -> bool {
        session::lock_windows()
    }
    fn can_lock(&self) -> bool {
        session::can_lock_windows()
    }
    fn windows_locked(&self) -> Option<bool> {
        session::windows_locked()
    }
    /// Another desktop has the screen: Ctrl+Alt+Del, a UAC prompt, the real lock. Those cannot
    /// even be opened from here.
    fn elsewhere(&self) -> bool {
        use windows::Win32::System::StationsAndDesktops::*;
        unsafe {
            let Ok(d) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) else { return true };
            let mut name = [0u16; 64];
            let known = GetUserObjectInformationW(HANDLE(d.0), UOI_NAME, Some(name.as_mut_ptr() as _), 128, None).is_ok();
            let _ = CloseDesktop(d);
            known && from_wide(&name) != "Default"
        }
    }
    fn hello(&self) -> Option<bool> {
        session::hello_ready()
    }
    fn probe(&self) {
        session::probe_hello();
    }
    fn ask(&self, owner: HWND, text: &str, notify: HWND, msg: u32) -> Box<dyn Ask> {
        Box::new(session::ask_hello(owner, text, notify, msg))
    }
    fn foreground(&self) -> HWND {
        unsafe { GetForegroundWindow() }
    }
    fn focus(&self, h: HWND) {
        win::focus(h);
    }
    /// It belongs to this program.
    fn own(&self, h: HWND) -> bool {
        win::pid_of(h) == std::process::id()
    }
    /// The program a window belongs to: its path in small letters.
    fn exe(&self, h: HWND) -> String {
        win::proc_info(win::pid_of(h)).0.to_lowercase()
    }
    /// Is this Windows Hello's dialog? Only Windows' own programs may say so.
    fn is_dialog(&self, h: HWND, owner: HWND) -> bool {
        if self.own(h) {
            return false;
        }
        let exe = self.exe(h);
        let ours = !owner.is_invalid() && unsafe { GetWindow(h, GW_OWNER) }.unwrap_or_default() == owner;
        of_windows(&exe) && (ours || exe.ends_with("\\credentialuibroker.exe") || exe.ends_with("\\creddialoghost.exe") || class_of(h) == "Credential Dialog Xaml Host")
    }
    fn guard(&self, up: bool, below: Option<HWND>) {
        session::guard::locked(up);
        session::guard::black(below);
    }
}
struct Real;
impl Sys for Real {}

fn of_windows(exe: &str) -> bool {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase();
    exe.starts_with(&format!("{root}\\"))
}
/// The shell's own small windows: the volume read-out, the touch keyboard, toasts.
fn of_the_shell(exe: &str) -> bool {
    let name = exe.rsplit('\\').next().unwrap_or("");
    of_windows(exe) && ["explorer.exe", "shellexperiencehost.exe", "shellhost.exe", "startmenuexperiencehost.exe", "searchhost.exe", "textinputhost.exe", "tabtip.exe", "osk.exe", "magnify.exe", "narrator.exe", "sndvol.exe"].contains(&name)
}
fn class_of(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
    String::from_utf16_lossy(&b[..n])
}

/// Every top-level window from the top down, until `f` says false. (EnumWindows leaves out the
/// windows Windows keeps above all others.)
fn walk(mut f: impl FnMut(HWND) -> bool) {
    unsafe {
        let mut h = GetTopWindow(None).unwrap_or_default();
        for _ in 0..4000 {
            if h.is_invalid() || !f(h) {
                return;
            }
            h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
        }
    }
}
/// Can it be seen on one of these displays?
fn seen(h: HWND, mons: &[Mon]) -> bool {
    unsafe {
        let mut r = RECT::default();
        IsWindowVisible(h).as_bool()
            && !IsIconic(h).as_bool()
            && GetWindowRect(h, &mut r).is_ok()
            && r.right > r.left
            && r.bottom > r.top
            && mons.iter().any(|m| r.left < m.rc.right && r.right > m.rc.left && r.top < m.rc.bottom && r.bottom > m.rc.top)
            && !win::cloaked(h)
    }
}
const WALL: &str = "MacDesktopWallpaper";
const BOOT: &str = "MacDesktopBoot";

/// The live wallpaper's window while it is up above everything.
fn wall_up() -> Option<HWND> {
    unsafe {
        let mut at = None;
        while let Ok(h) = FindWindowExW(None, at, w!("MacDesktopWallpaper"), None) {
            if h.is_invalid() {
                return None;
            }
            if win::pid_of(h) == std::process::id() && IsWindowVisible(h).as_bool() && GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
                return Some(h);
            }
            at = Some(h);
        }
        None
    }
}

/// Where the live wallpaper has to go while the lock is up: right below this window (see
/// wall/mod.rs). 0 = on top, as for the idle screen.
static OVER_WALL: AtomicIsize = AtomicIsize::new(0);
pub fn wallpaper_below() -> Option<HWND> {
    match OVER_WALL.load(Relaxed) {
        0 => None,
        h => Some(HWND(h as *mut _)),
    }
}

// ------------------------------------------------------------------ what it shows, what it says
/// Why the lock comes up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// the user wants it
    User,
    /// nobody was there for a while
    Idle,
    /// the app was started again and its lock was up when it ended
    Restart,
}

/// What the app has to do, from tick().
#[derive(Clone, PartialEq, Debug)]
pub enum LockAct {
    /// everything is covered now: close what is open, stop what nobody can see
    Locked,
    /// the user is back and the covers are about to leave: bars and Dock to where they belong
    Unlocked,
    /// the live wallpaper between the covers (wall::Cmd::Spotlight), or back to the desktop
    WallpaperUp(bool),
    /// the real lock was asked for (it is done already) and why
    WindowsLock(&'static str),
    /// prev, playpause or next
    Media(&'static str),
}

/// Notifications that wait, by app: never what they say.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Note {
    pub app: String,
    /// for the icon function of paint()
    pub icon: String,
    pub n: u32,
}

/// What the lock shows, from the app on every tick.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Info {
    pub user: String,
    pub clock24: bool,
    /// the appearance.liquidGlass setting
    pub glass: bool,
    pub media: Option<Media>,
    pub notes: Vec<Note>,
    /// name, and when it rings (util::now() time)
    pub timers: Vec<(String, f64)>,
    /// percent, charging; None = no battery
    pub battery: Option<(u32, bool)>,
    /// the live wallpaper runs: the lock asks for it
    pub live: bool,
    /// minutes until the real lock takes over (lock.windowsAfter), 0 = never
    pub windows_after: u32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Pill,
    Windows,
    Prev,
    Play,
    Next,
    Card,
}

/// The time as the clock shows it.
#[derive(Clone, PartialEq, Debug, Default)]
struct Time {
    date: String,
    time: String,
}
impl Time {
    fn of(t: &SYSTEMTIME, clock24: bool) -> Time {
        const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
        let h = if clock24 { t.wHour as u32 } else { (t.wHour as u32 + 11) % 12 + 1 };
        Time {
            date: format!("{}, {} {}", DAYS[t.wDayOfWeek as usize % 7], super::MONTHS_LONG[(t.wMonth as usize + 11) % 12], t.wDay),
            time: if clock24 { format!("{h:02}:{:02}", t.wMinute) } else { format!("{h}:{:02}", t.wMinute) },
        }
    }
}

// ------------------------------------------------------------------ values on their way
/// A value that glides, fast at first. The composition engine runs the same curve by itself.
#[derive(Clone, Copy, Debug)]
struct Glide {
    from: f32,
    to: f32,
    t0: f64,
    dur: f64,
}
impl Glide {
    const fn still(v: f32) -> Glide {
        Glide { from: v, to: v, t0: 0.0, dur: 0.001 }
    }
    fn at(&self, t: f64) -> f32 {
        let q = 1.0 - clamp(((t - self.t0) / self.dur) as f32, 0.0, 1.0);
        self.from + (self.to - self.from) * (1.0 - q * q * q)
    }
    fn go(&mut self, t: f64, to: f32, dur: f64, wait: f64) {
        *self = Glide { from: self.at(t), to, t0: t + wait, dur: dur.max(0.001) };
    }
    fn done(&self, t: f64) -> bool {
        t >= self.t0 + self.dur
    }
    /// The rest of the way from `t` on, for the composition engine.
    unsafe fn curve(&self, gpu: &Gpu, t: f64) -> Result<IDCompositionAnimation> {
        let a = gpu.dcomp.CreateAnimation()?;
        let wait = (self.t0 - t).max(0.0);
        if wait > 0.0 {
            a.AddCubic(0.0, self.from, 0.0, 0.0, 0.0)?;
        }
        let q = 1.0 - clamp(((t - self.t0) / self.dur) as f32, 0.0, 1.0);
        let (d, s) = (self.to - self.from, self.dur as f32);
        a.AddCubic(wait, self.from + d * (1.0 - q * q * q), d * 3.0 * q * q / s, -d * 3.0 * q / (s * s), d / (s * s * s))?;
        a.End(wait + self.dur * q as f64, self.to)?;
        Ok(a)
    }
}

// ------------------------------------------------------------------ the windows
/// One of the lock's windows: on top, nothing drawn by Windows itself.
unsafe fn window(title: PCWSTR, focus: bool) -> HWND {
    let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | if focus { WINDOW_EX_STYLE(0) } else { WS_EX_NOACTIVATE };
    let h = CreateWindowExW(ex, w!("MacDesktopUI"), title, WS_POPUP, 0, 0, 8, 8, None, None, Some(GetModuleHandleW(None).unwrap_or_default().into()), None).unwrap_or_default();
    FLAGS.with(|f| f.borrow_mut().insert(h.0 as isize, Flags { noactivate: !focus, tracking: false }));
    h
}
unsafe fn close(h: HWND) {
    let _ = DestroyWindow(h);
    FLAGS.with(|f| f.borrow_mut().remove(&(h.0 as isize)));
}

/// A node of the composition whose opacity and place can glide.
struct Node {
    v: IDCompositionVisual,
    fade: IDCompositionEffectGroup,
}
impl Node {
    unsafe fn new(gpu: &Gpu) -> Result<Node> {
        let (v, fade) = (gpu.dcomp.CreateVisual()?, gpu.dcomp.CreateEffectGroup()?);
        v.SetEffect(&fade)?;
        v.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
        Ok(Node { v, fade })
    }
    unsafe fn opacity(&self, gpu: &Gpu, g: &Glide, t: f64) -> Result<()> {
        if g.done(t) || g.from == g.to {
            self.fade.SetOpacity2(g.to)
        } else {
            self.fade.SetOpacity(&g.curve(gpu, t)?)
        }
    }
    /// `y` px from the top, plus what `g` says.
    unsafe fn slide(&self, gpu: &Gpu, y: f32, g: &Glide, t: f64) -> Result<()> {
        if g.done(t) || g.from == g.to {
            self.v.SetOffsetY2(y + g.to)
        } else {
            self.v.SetOffsetY(&Glide { from: y + g.from, to: y + g.to, ..*g }.curve(gpu, t)?)
        }
    }
}

/// The texture a paint goes to.
unsafe fn texture_of(p: &Paint) -> Option<ID3D11Texture2D> {
    p.gpu.dc.GetTarget().ok()?.cast::<ID2D1Bitmap1>().ok()?.GetSurface().ok()?.cast().ok()
}

/// A picture of our own in a node, smaller than what it covers if it is soft anyway.
struct Layer {
    node: Node,
    swap: IDXGISwapChain1,
    off: Option<Offscreen>,
    w: u32,
    h: u32,
    /// kept between frames (drawn often)
    keep: bool,
}
impl Layer {
    unsafe fn new(gpu: &Gpu, w: u32, h: u32, opaque: bool, keep: bool) -> Result<Layer> {
        let (w, h) = (w.max(1), h.max(1));
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: if opaque { DXGI_ALPHA_MODE_IGNORE } else { DXGI_ALPHA_MODE_PREMULTIPLIED },
            ..Default::default()
        };
        let swap = gpu.factory.CreateSwapChainForComposition(&gpu.device, &desc, None)?;
        let node = Node::new(gpu)?;
        node.v.SetContent(&swap)?;
        Ok(Layer { node, swap, off: None, w, h, keep })
    }
    fn draw(&mut self, gpu: &Gpu, origin: (f32, f32), scale: f32, f: &mut dyn FnMut(&mut Paint)) -> Result<()> {
        let off = match self.off.take() {
            Some(o) => o,
            None => gpu.offscreen(self.w, self.h)?,
        };
        let mut tex = None;
        gpu.paint(&off.rt, self.w, self.h, origin, scale, true, &mut |p| {
            tex = unsafe { texture_of(p) };
            p.reset_transform();
            f(p);
        });
        if let Some(t) = tex {
            unsafe {
                gpu.ctx.CopyResource(&self.swap.GetBuffer::<ID3D11Texture2D>(0)?, &t);
                self.swap.Present(0, DXGI_PRESENT(0)).ok()?;
            }
        }
        if self.keep {
            self.off = Some(off);
        }
        Ok(())
    }
}

/// How much smaller the soft pictures are drawn.
const SMALL: i32 = 4;

/// The two windows of a display.
struct Screen {
    mon: Mon,
    back: HWND,
    front: HWND,
    _targets: [IDCompositionTarget; 2],
    root: IDCompositionVisual,
    picture: Layer,
    /// the same picture once more, in front of the live wallpaper until that one runs
    soft: Node,
    shade: Layer,
}
impl Screen {
    unsafe fn new(gpu: &Gpu, m: &Mon) -> Result<Screen> {
        let (w, h) = (m.rc.right - m.rc.left, m.rc.bottom - m.rc.top);
        let small = (((w + SMALL - 1) / SMALL) as u32, ((h + SMALL - 1) / SMALL) as u32);
        let picture = Layer::new(gpu, small.0, small.1, true, false)?;
        let shade = Layer::new(gpu, small.0, small.1, false, false)?;
        let soft = Node::new(gpu)?;
        soft.v.SetContent(&picture.swap)?;
        // enlarged to the display and a little beyond: at its edge a picture is half clear
        let over = SMALL as f32;
        let (kx, ky) = ((w as f32 + 2.0 * over) / small.0 as f32, (h as f32 + 2.0 * over) / small.1 as f32);
        for v in [&picture.node.v, &soft.v, &shade.node.v] {
            v.SetTransform2(&Matrix3x2 { M11: kx, M12: 0.0, M21: 0.0, M22: ky, M31: -over, M32: -over })?;
        }
        let root = gpu.dcomp.CreateVisual()?;
        root.AddVisual(&soft.v, true, None)?;
        root.AddVisual(&shade.node.v, true, &soft.v)?;
        let (back, front) = (window(w!("Lock Back"), false), window(w!("Lock Front"), false));
        let targets = (|| {
            let a = gpu.dcomp.CreateTargetForHwnd(back, true)?;
            a.SetRoot(&picture.node.v)?;
            let b = gpu.dcomp.CreateTargetForHwnd(front, true)?;
            b.SetRoot(&root)?;
            Ok([a, b])
        })();
        match targets {
            Ok(t) => {
                for x in [back, front] {
                    let _ = SetWindowPos(x, None, m.rc.left, m.rc.top, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
                }
                Ok(Screen { mon: *m, back, front, _targets: t, root, picture, soft, shade })
            }
            Err(e) => {
                close(back);
                close(front);
                Err(e)
            }
        }
    }
    unsafe fn close(&self) {
        close(self.back);
        close(self.front);
    }
    fn same(&self, m: &Mon) -> bool {
        self.mon.rc == m.rc && self.mon.scale == m.scale
    }
}

/// What the main display shows: three pictures, each drawn when something in it changes.
struct Face {
    at: Place,
    clock: Layer,
    chips: Layer,
    foot: Layer,
}

/// Where the parts are on a display (DIPs).
#[derive(Clone, Copy, PartialEq, Debug)]
struct Place {
    w: f32,
    h: f32,
    /// the size of the digits
    size: f32,
    clock: R,
    chips: R,
    foot: R,
}
const FOOT: (f32, f32) = (460.0, 410.0);
/// Room for the shadow around the digits.
const PAD: f32 = 44.0;
/// The digits of Inter are this high.
const CAP: f32 = 0.727;
fn place(m: &Mon) -> Place {
    let (w, h) = ((m.rc.right - m.rc.left) as f32 / m.scale, (m.rc.bottom - m.rc.top) as f32 / m.scale);
    // as wide as the display allows (a display on its side), as high as looks right
    let size = clamp(h * 0.145, 84.0, 224.0).min(w / 3.4);
    let top = (h * 0.082).round();
    let date = 40.0;
    let clock = R::new(((w - (size * 3.4).min(w)) / 2.0).round(), top, (size * 3.4).min(w).round(), (date + size * CAP + 2.0 * PAD).round());
    let chips = R::new(((w - w.min(980.0)) / 2.0).round(), (top + date + size * CAP + PAD + h * 0.022).round(), w.min(980.0).round(), 56.0);
    let fw = FOOT.0.min(w);
    let foot = R::new(((w - fw) / 2.0).round(), (h - FOOT.1 - (h * 0.026).min(36.0)).round(), fw, FOOT.1);
    Place { w, h, size, clock, chips, foot }
}

struct Wins {
    screens: Vec<Screen>,
    face: Option<Face>,
    floor: HWND,
    _floor: (IDCompositionTarget, Layer),
    /// has the keyboard, and owns the dialog of Windows Hello: a dot nobody sees
    anchor: HWND,
    hooks: Vec<HWINEVENTHOOK>,
    through: bool,
}

thread_local! {
    /// a window appeared or came to the front, or another desktop did
    static LOOK: Cell<bool> = const { Cell::new(false) };
    static SWITCHED: Cell<bool> = const { Cell::new(false) };
}
unsafe extern "system" fn happened(_: HWINEVENTHOOK, e: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
    if e == EVENT_SYSTEM_DESKTOPSWITCH {
        SWITCHED.set(true);
    }
    if e == EVENT_SYSTEM_DESKTOPSWITCH || (obj == OBJID_WINDOW.0 && child == CHILDID_SELF as i32 && GetAncestor(h, GA_ROOT) == h) {
        LOOK.set(true);
    }
}

impl Wins {
    unsafe fn open(gpu: &Gpu, mons: &[Mon]) -> Result<Wins> {
        let mut black = Layer::new(gpu, 1, 1, true, false)?;
        black.draw(gpu, (0.0, 0.0), 1.0, &mut |p| p.fill(R::new(0.0, 0.0, 1.0, 1.0), C::black(1.0)))?;
        const FAR: f32 = 16000.0;
        black.node.v.SetTransform2(&Matrix3x2 { M11: 2.0 * FAR, M12: 0.0, M21: 0.0, M22: 2.0 * FAR, M31: 0.0, M32: 0.0 })?;
        black.node.fade.SetOpacity2(0.0)?;
        let floor = window(w!("Lock Floor"), false);
        let target = gpu.dcomp.CreateTargetForHwnd(floor, true).and_then(|t| t.SetRoot(&black.node.v).map(|_| t));
        let target = match target {
            Ok(t) => t,
            Err(e) => {
                close(floor);
                return Err(e);
            }
        };
        let _ = SetWindowPos(floor, None, -FAR as i32, -FAR as i32, 2 * FAR as i32, 2 * FAR as i32, SWP_NOACTIVATE | SWP_NOZORDER);
        let anchor = window(w!("Lock"), true);
        let mut w = Wins { screens: vec![], face: None, floor, _floor: (target, black), anchor, hooks: vec![], through: false };
        if let Err(e) = w.fit(gpu, mons) {
            w.close();
            return Err(e);
        }
        w.hooks = [EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_DESKTOPSWITCH].map(|e| SetWinEventHook(e, e, None, Some(happened), 0, 0, WINEVENT_OUTOFCONTEXT)).to_vec();
        Ok(w)
    }

    /// Covers for exactly these displays. Those that are right stay as they are.
    unsafe fn fit(&mut self, gpu: &Gpu, mons: &[Mon]) -> Result<bool> {
        if self.screens.len() == mons.len() && self.screens.iter().zip(mons).all(|(s, m)| s.same(m)) {
            return Ok(false);
        }
        let mut old: Vec<Option<Screen>> = std::mem::take(&mut self.screens).into_iter().map(Some).collect();
        let main = old.first().and_then(|s| s.as_ref()).map(|s| s.front);
        let mut failed = None;
        for m in mons {
            let known = old.iter_mut().find(|s| s.as_ref().is_some_and(|s| s.same(m))).and_then(|s| s.take());
            match known.map(Ok).unwrap_or_else(|| Screen::new(gpu, m)) {
                Ok(s) => self.screens.push(s),
                Err(e) => failed = Some(e),
            }
        }
        // the clock goes with the main display
        if self.screens.first().map(|s| s.front) != main {
            self.face = None;
        }
        for s in old.into_iter().flatten() {
            s.close();
        }
        if let Some(e) = failed {
            return Err(e);
        }
        let Some(s) = self.screens.first() else { return Err(Error::from(E_FAIL)) };
        if self.face.is_none() {
            let at = place(&s.mon);
            let k = s.mon.scale;
            let layer = |r: R| Layer::new(gpu, (r.w * k).round() as u32, (r.h * k).round() as u32, false, true);
            let f = Face { at, clock: layer(at.clock)?, chips: layer(at.chips)?, foot: layer(at.foot)? };
            let mut below = &s.shade.node.v;
            for (l, r) in [(&f.clock, at.clock), (&f.chips, at.chips), (&f.foot, at.foot)] {
                l.node.v.SetOffsetX2((r.x * k).round())?;
                s.root.AddVisual(&l.node.v, true, below)?;
                below = &l.node.v;
            }
            let rc = s.mon.rc;
            let _ = SetWindowPos(self.anchor, None, (rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2, 2, 2, SWP_NOACTIVATE | SWP_NOZORDER);
            self.face = Some(f);
        }
        Ok(true)
    }

    fn ours(&self, h: HWND) -> bool {
        h == self.floor || h == self.anchor || self.screens.iter().any(|s| s.back == h || s.front == h)
    }

    /// Order from the top down, each right below the one before, so that nothing of anybody
    /// else shows in between.
    unsafe fn stack(&self, over: &[HWND], under: Option<HWND>, wall: Option<HWND>, show: bool) {
        let quiet = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        let mut after = under.unwrap_or(HWND_TOPMOST);
        // (windows of other threads: never wait for them)
        for &h in over {
            let _ = SetWindowPos(h, Some(after), 0, 0, 0, 0, quiet | SWP_ASYNCWINDOWPOS);
            after = h;
        }
        let f = if show { quiet | SWP_SHOWWINDOW } else { quiet };
        for h in self.screens.iter().map(|s| s.front).chain([self.anchor]) {
            let _ = SetWindowPos(h, Some(after), 0, 0, 0, 0, f);
            after = h;
        }
        if let Some(h) = wall {
            let _ = SetWindowPos(h, Some(after), 0, 0, 0, 0, quiet | SWP_ASYNCWINDOWPOS);
            after = h;
        }
        for h in self.screens.iter().map(|s| s.back).chain([self.floor]) {
            let _ = SetWindowPos(h, Some(after), 0, 0, 0, 0, f);
            after = h;
        }
    }

    /// Clicks fall through to what is below, or not.
    unsafe fn set_through(&mut self, on: bool) {
        if self.through == on {
            return;
        }
        self.through = on;
        for h in self.screens.iter().flat_map(|s| [s.front, s.back]).chain([self.floor]) {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            if ex & WS_EX_LAYERED.0 == 0 {
                SetWindowLongPtrW(h, GWL_EXSTYLE, (ex | WS_EX_LAYERED.0) as isize);
                let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            }
            let ex = ex | WS_EX_LAYERED.0;
            SetWindowLongPtrW(h, GWL_EXSTYLE, if on { ex | WS_EX_TRANSPARENT.0 } else { ex & !WS_EX_TRANSPARENT.0 } as isize);
        }
    }

    unsafe fn close(&mut self) {
        for h in self.hooks.drain(..) {
            let _ = UnhookWinEvent(h);
        }
        for s in self.screens.drain(..) {
            s.close();
        }
        self.face = None;
        close(self.floor);
        close(self.anchor);
    }
}

// ------------------------------------------------------------------ the lock
enum St {
    Off,
    /// the covers come in
    Closing,
    Up,
    /// Windows Hello was asked
    Asking { ask: Box<dyn Ask>, dialog: Option<f64>, gone: Option<f64> },
    /// the real lock was asked for, and is again at this time if it does not come
    Handing(f64),
    /// the real lock is in front of ours
    Behind { polled: f64 },
    /// the user is back; the time when the covers begin to fade, once it is known
    Opening { fade: Option<f64> },
}

const CLOSE: f64 = 0.34;
const OPEN: f64 = 0.45;
/// So long may a window of somebody else keep the focus or stay above before Windows is locked.
const PATIENCE: f64 = 1.5;
/// The volume read-out and the like go by themselves.
const SHELL_PATIENCE: f64 = 8.0;
/// Windows Hello did not show anything by then; its dialog went and no answer came; it was
/// open and nobody typed.
const NO_DIALOG: f64 = 10.0;
const NO_ANSWER: f64 = 4.0;
const NOBODY: f64 = 120.0;

pub struct Lock {
    sys: Box<dyn Sys>,
    notify: HWND,
    msg: u32,
    st: St,
    /// when this state began, and when the lock came up
    at: f64,
    since: f64,
    mons: Vec<Mon>,
    wins: Option<Wins>,
    /// the covers cannot be made: the real lock has to do
    broken: bool,
    info: Info,
    acts: Vec<LockAct>,
    // --- on their way
    back: Glide,
    soft: Glide,
    shade: Glide,
    face: Glide,
    rise: Glide,
    floor: f32,
    moved: bool,
    // --- windows
    before: HWND,
    friends: Vec<HWND>,
    dialog: Option<HWND>,
    t_watch: f64,
    /// windows that cannot be got below ours: since when
    stuck: Vec<(HWND, f64)>,
    /// they were there before the lock and do no harm (a screen magnifier)
    known: Vec<HWND>,
    /// moved out of sight, with their old place
    away: Vec<(HWND, RECT)>,
    alien: Option<f64>,
    refocus: f64,
    fights: Vec<f64>,
    /// the live wallpaper: asked for, and seen since
    wall_asked: bool,
    wall_seen: Option<f64>,
    // --- what is drawn
    time: Time,
    second: i64,
    hint: (&'static str, f64),
    want: bool,
    cool: f64,
    hover: Option<Hit>,
    press: Option<Hit>,
    hits: Hits<Hit>,
    draw_soft: bool,
    draw_clock: bool,
    draw_chips: bool,
    draw_foot: bool,
    seen_ver: u64,
    t_glass: f64,
    t_spin: f64,
    looks: Option<Looks>,
    digits: Option<Digits>,
}

impl Lock {
    /// `notify` is the app's message window, `msg` the lock's own number: what is posted there
    /// comes back as Ev::App(msg, ..), for event().
    pub fn new(notify: HWND, msg: u32) -> Lock {
        Lock::with(Box::new(Real), notify, msg)
    }
    pub fn with(sys: Box<dyn Sys>, notify: HWND, msg: u32) -> Lock {
        NOTIFY.store(notify.0 as isize, Relaxed);
        MSG.store(msg, Relaxed);
        Lock {
            sys,
            notify,
            msg,
            st: St::Off,
            at: 0.0,
            since: 0.0,
            mons: vec![],
            wins: None,
            broken: false,
            info: Info::default(),
            acts: vec![],
            back: Glide::still(0.0),
            soft: Glide::still(1.0),
            shade: Glide::still(0.0),
            face: Glide::still(0.0),
            rise: Glide::still(0.0),
            floor: 0.0,
            moved: false,
            before: HWND::default(),
            friends: vec![],
            dialog: None,
            t_watch: 0.0,
            stuck: vec![],
            known: vec![],
            away: vec![],
            alien: None,
            refocus: 0.0,
            fights: vec![],
            wall_asked: false,
            wall_seen: None,
            time: Time::default(),
            second: 0,
            hint: ("", 0.0),
            want: false,
            cool: 0.0,
            hover: None,
            press: None,
            hits: Hits::default(),
            draw_soft: false,
            draw_clock: false,
            draw_chips: false,
            draw_foot: false,
            seen_ver: 0,
            t_glass: 0.0,
            t_spin: 0.0,
            looks: None,
            digits: None,
        }
    }

    pub fn is_up(&self) -> bool {
        !matches!(self.st, St::Off)
    }
    /// The state changes in the next frames: tick() and paint() at the display's rate.
    pub fn animating(&self) -> bool {
        matches!(self.st, St::Closing | St::Opening { .. })
    }
    /// The longest the app may wait before the next tick() (ms); None = the lock is open.
    pub fn wait(&self) -> Option<u32> {
        match self.st {
            St::Off => None,
            St::Closing | St::Opening { .. } => Some(8),
            St::Asking { .. } => Some(60),
            St::Behind { .. } => Some(500),
            _ => Some(if self.wall_asked && self.info.live { 100 } else { 200 }),
        }
    }
    /// One of the app's own windows that may stay above the lock (the volume read-out).
    pub fn above(&mut self, h: HWND) {
        if !self.friends.contains(&h) {
            self.friends.push(h);
        }
    }

    /// The displays, whenever they may have changed. The first one is the main one.
    pub fn layout(&mut self, mons: &[Mon]) {
        // while a PC sleeps or a display is switched there may be none for a moment
        if !mons.is_empty() {
            self.mons = mons.to_vec();
        }
    }

    fn state(&mut self, st: St, t: f64) {
        self.st = st;
        self.at = t;
        self.draw_foot = true;
    }

    // -------------------------------------------------------------- up
    /// Lock. Twice is once; while the covers leave they come back.
    pub fn lock(&mut self, why: Why) {
        let t = self.sys.now();
        if self.mons.is_empty() {
            self.mons = self.sys.displays();
        }
        if self.sys.hello().is_none() {
            self.sys.probe();
        }
        match self.st {
            St::Off | St::Opening { .. } => {}
            _ => return,
        }
        crate::log!("[lock] {why:?}");
        if self.sys.cannot_cover() {
            // a game that has the display for itself, or somebody far away: only Windows can
            self.sys.lock_windows();
            self.acts.push(LockAct::WindowsLock("no cover possible"));
            return;
        }
        if self.sys.windows_locked() == Some(true) {
            return self.behind(t);
        }
        self.cover(t);
        self.state(St::Closing, t);
        // when the app came back from a crash the desktop must not be seen first
        let quick = why == Why::Restart;
        let now = if quick { 0.001 } else { CLOSE };
        self.back.go(t, 1.0, now, 0.0);
        self.shade.go(t, 1.0, now + 0.1, 0.0);
        self.face.go(t, 1.0, 0.5, if quick { 0.0 } else { 0.08 });
        self.rise.go(t, 0.0, 0.6, if quick { 0.0 } else { 0.08 });
    }

    /// What closing and "Windows locked by itself" have in common.
    fn cover(&mut self, t: f64) {
        if matches!(self.st, St::Off) {
            self.since = t;
            self.before = self.sys.foreground();
            self.broken = false;
            self.hint = ("", 0.0);
            self.known.clear();
            self.stuck.clear();
            self.fights.clear();
            self.alien = None;
            self.wall_asked = false;
            self.wall_seen = None;
            self.back = Glide::still(0.0);
            self.shade = Glide::still(0.0);
            self.face = Glide::still(0.0);
            self.rise = Glide::still(26.0);
            // the idle screen is up: the live wallpaper stays where it is, the rest comes to it
            self.soft = Glide::still(if wall_up().is_some() { 0.0 } else { 1.0 });
        }
        self.want = false;
        self.floor = 0.0;
        self.moved = true;
        self.draw_soft = true;
        self.draw_clock = true;
        self.draw_chips = true;
        self.draw_foot = true;
        self.t_watch = 0.0;
        UP.store(true, Relaxed);
        self.sys.guard(true, None);
    }

    /// The real lock is in front: ours stands behind it, for the moment the user signs in.
    fn behind(&mut self, t: f64) {
        self.unask();
        if matches!(self.st, St::Off | St::Opening { .. }) {
            self.cover(t);
        }
        self.back = Glide::still(1.0);
        self.shade = Glide::still(1.0);
        self.face = Glide::still(1.0);
        self.rise = Glide::still(0.0);
        self.floor = 1.0;
        self.moved = true;
        self.state(St::Behind { polled: t }, t);
        // from here on Windows itself protects the desktop
        self.sys.guard(false, None);
    }

    /// WTS session events: 7 = Windows is locked, 8 = the user signed in, 1 to 4 = the session
    /// went to another place. Only call it while the Mac lock is wanted (lock.mac).
    pub fn session(&mut self, code: u32) {
        let t = self.sys.now();
        if self.mons.is_empty() {
            self.mons = self.sys.displays();
        }
        match code {
            7 if self.is_up() || !self.sys.cannot_cover() => self.behind(t),
            8 if self.is_up() => {
                let quick = self.sys.cannot_cover();
                self.open(t, "signed in to Windows");
                if quick {
                    self.shut(); // somebody looks from far away: no animation over the wire
                }
            }
            3 if self.is_up() => self.hand_over(t, "the session is used from another PC"),
            _ => {}
        }
    }

    // -------------------------------------------------------------- the question
    fn say(&mut self, t: f64, text: &'static str) {
        self.hint = (text, t + 6.0);
        self.draw_foot = true;
    }

    /// Ask Windows Hello.
    fn prompt(&mut self) {
        let t = self.sys.now();
        match self.st {
            St::Up if t >= self.cool => {}
            St::Closing => {
                self.want = true; // as soon as everything is covered
                return;
            }
            St::Asking { .. } => {
                if let Some(d) = self.dialog {
                    self.sys.focus(d);
                }
                return;
            }
            _ => return,
        }
        let Some(w) = &self.wins else { return };
        let owner = w.anchor;
        if self.sys.hello() == Some(false) {
            return self.no_hello(t, "Windows Hello is not set up");
        }
        unsafe {
            let _ = EnableWindow(owner, true);
        }
        self.sys.focus(owner); // so that the dialog may take the focus from us
        let ask = self.sys.ask(owner, "Unlock Mac Desktop", self.notify, WM_APP + self.msg);
        self.state(St::Asking { ask, dialog: None, gone: None }, t);
        self.t_watch = 0.0;
    }

    /// Windows Hello cannot help: the real lock does. Where a policy took that away and there
    /// is no Hello either, nothing on this PC asks for a password: neither does this.
    fn no_hello(&mut self, t: f64, why: &'static str) {
        if self.sys.can_lock() {
            self.hand_over(t, why);
        } else {
            self.open(t, "nothing on this PC can ask");
        }
    }

    fn unask(&mut self) {
        if let St::Asking { ask, .. } = &self.st {
            ask.cancel();
        }
        self.dialog = None;
        DIALOG.store(0, Relaxed);
        if let Some(w) = &self.wins {
            unsafe {
                // the verifier switches the owner of its dialog off, and it may be gone
                let _ = EnableWindow(w.anchor, true);
            }
        }
    }

    /// Give up on ours: Windows locks. Its sign-in opens both.
    fn hand_over(&mut self, t: f64, why: &'static str) {
        if matches!(self.st, St::Off | St::Handing(_) | St::Behind { .. }) {
            return;
        }
        crate::log!("[lock] Windows takes over: {why}");
        self.unask();
        self.acts.push(LockAct::WindowsLock(why));
        self.sys.lock_windows();
        self.state(St::Handing(t + 1.0), t);
    }

    // -------------------------------------------------------------- open again
    fn open(&mut self, t: f64, why: &'static str) {
        if matches!(self.st, St::Off | St::Opening { .. }) {
            return;
        }
        crate::log!("[lock] open: {why}");
        let behind = matches!(self.st, St::Behind { .. });
        self.unask();
        UP.store(false, Relaxed);
        OVER_WALL.store(0, Relaxed);
        self.sys.guard(false, None);
        // after the real lock the user should see where the sign-in led to, for a moment
        let wait = if behind { 0.3 } else { 0.0 };
        self.face.go(t, 0.0, 0.3, wait);
        self.rise.go(t, -30.0, 0.45, wait);
        // the live wallpaper goes back to the desktop behind the soft picture
        if self.soft.at(t) < 1.0 {
            self.soft.go(t, 1.0, 0.14, wait);
            self.draw_soft = true;
        }
        self.moved = true;
        self.acts.push(LockAct::Unlocked);
        self.state(St::Opening { fade: None }, t + wait);
    }

    /// Everything of the lock is gone.
    fn shut(&mut self) {
        unsafe {
            for (h, r) in self.away.drain(..) {
                let _ = SetWindowPos(h, None, r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
            if let Some(mut w) = self.wins.take() {
                w.close();
            }
        }
        if std::mem::take(&mut self.wall_asked) {
            self.acts.push(LockAct::WallpaperUp(false));
        }
        self.digits = None;
        self.looks = None;
        self.hover = None;
        self.press = None;
        self.hits.clear();
        UP.store(false, Relaxed);
        DIALOG.store(0, Relaxed);
        OVER_WALL.store(0, Relaxed);
        self.sys.guard(false, None);
        self.st = St::Off;
    }

    // -------------------------------------------------------------- what stands in front
    fn look(&self) -> Look {
        let mut l = Look::default();
        let Some(w) = &self.wins else { return l };
        l.wall = wall_up();
        let (mut fronts, mut backs, mut wall) = (0, 0, false);
        walk(|h| {
            if let Some(s) = w.screens.iter().find(|s| s.front == h || s.back == h) {
                if s.front == h {
                    fronts += 1;
                    l.wrong |= backs > 0 || wall;
                } else {
                    backs += 1;
                    l.wrong |= fronts < w.screens.len();
                    if backs == w.screens.len() {
                        l.wrong |= l.wall.is_some() && !wall;
                        return false;
                    }
                }
                return true;
            }
            if h == w.anchor || h == w.floor {
                return true;
            }
            if Some(h) == l.wall {
                wall = true;
                l.wrong |= fronts < w.screens.len() || backs > 0;
                return true;
            }
            if !seen(h, &self.mons) {
                return true;
            }
            // the start screen of a sign-in that is still going on: black, and gone soon
            if class_of(h) == BOOT && self.sys.exe(h) == own_exe() {
                l.boot = Some(h);
                return true;
            }
            if self.friends.contains(&h) {
                l.friends.push(h);
                l.wrong |= fronts > 0;
                return true;
            }
            if self.sys.is_dialog(h, w.anchor) {
                if l.dialog.is_none() {
                    l.dialog = Some(h);
                    l.wrong |= fronts > 0;
                }
                return true;
            }
            if class_of(h) == WALL && self.sys.own(h) {
                return true;
            }
            l.strangers.push(h);
            l.wrong |= !self.known.contains(&h) && !self.stuck.iter().any(|s| s.0 == h);
            true
        });
        l
    }

    /// Everything of ours back above everything else.
    fn restack(&self, l: &Look, show: bool) {
        if let Some(w) = &self.wins {
            let over: Vec<HWND> = l.dialog.into_iter().chain(l.friends.iter().copied()).collect();
            unsafe { w.stack(&over, l.boot, l.wall, show) };
            OVER_WALL.store(w.screens.last().map(|s| s.front).unwrap_or(w.anchor).0 as isize, Relaxed);
        }
    }

    /// Nobody may come in front and nobody may have the keyboard but us and Windows Hello.
    fn watch(&mut self, t: f64) {
        if self.wins.is_none() || !matches!(self.st, St::Closing | St::Up | St::Asking { .. }) {
            return;
        }
        if SWITCHED.take() || self.sys.elsewhere() {
            return self.hand_over(t, "another desktop came up");
        }
        let mut l = self.look();
        if l.wrong {
            if l.strangers.iter().any(|&h| !self.sys.own(h) && !self.known.contains(&h)) {
                self.fights.push(t);
            }
            self.restack(&l, false);
            l = self.look();
        }
        self.dialog = l.dialog;
        DIALOG.store(l.dialog.map(|h| h.0 as isize).unwrap_or(0), Relaxed);
        self.wall_seen = l.wall.map(|_| self.wall_seen.unwrap_or(t));

        // those that are still above us are of a kind Windows keeps there
        let first = t - self.since < 0.6;
        self.stuck.retain(|s| l.strangers.contains(&s.0));
        for &h in &l.strangers {
            if self.known.contains(&h) || self.sys.own(h) {
                continue;
            }
            let exe = self.sys.exe(h);
            let toast = exe.ends_with("\\shellexperiencehost.exe") && of_windows(&exe) && class_of(h) == "Windows.UI.Core.CoreWindow";
            if first && !toast {
                self.known.push(h);
                continue;
            }
            let since = match self.stuck.iter().find(|s| s.0 == h) {
                Some(s) => s.1,
                None => {
                    self.stuck.push((h, t));
                    if toast {
                        self.put_away(h);
                    }
                    t
                }
            };
            let calm = of_the_shell(&exe) && self.sys.foreground() != h;
            if t - since > if calm && !toast { SHELL_PATIENCE } else { PATIENCE } {
                return self.hand_over(t, "a window stays in front");
            }
        }

        // the keyboard
        let Some(anchor) = self.wins.as_ref().map(|w| w.anchor) else { return };
        let fg = self.sys.foreground();
        let ours = fg == anchor || Some(fg) == self.dialog || (!fg.is_invalid() && self.sys.is_dialog(fg, anchor));
        let want = self.dialog.unwrap_or(anchor);
        if ours {
            self.alien = None;
            if fg != want && matches!(self.st, St::Asking { .. }) && t >= self.refocus {
                self.refocus = t + 0.5;
                self.sys.focus(want);
            }
        } else {
            let own = fg.is_invalid() || self.sys.own(fg);
            let since = *self.alien.get_or_insert(t);
            if !own && t - since > PATIENCE {
                return self.hand_over(t, "another program has the keyboard");
            }
            if t >= self.refocus {
                self.refocus = t + 0.4;
                if !own {
                    self.fights.push(t);
                }
                self.sys.focus(want);
            }
        }
        self.fights.retain(|f| t - f < 10.0);
        if self.fights.len() > 12 {
            self.hand_over(t, "another program keeps coming in front");
        }
    }

    /// A toast shows a message to everybody who walks by: out of sight until the user is back.
    fn put_away(&mut self, h: HWND) {
        unsafe {
            let mut r = RECT::default();
            if GetWindowRect(h, &mut r).is_err() {
                return;
            }
            if !self.away.iter().any(|a| a.0 == h) {
                self.away.push((h, r));
            }
            let below = self.mons.iter().map(|m| m.rc.bottom).max().unwrap_or(0) + 200;
            let _ = SetWindowPos(h, None, r.left, below, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        }
    }

    // -------------------------------------------------------------- time
    /// Once in every turn of the app's loop, before paint(). Returns what the app has to do.
    pub fn tick(&mut self, t: f64, info: &Info) -> Vec<LockAct> {
        if !self.is_up() {
            return std::mem::take(&mut self.acts);
        }
        self.notice(t, info);
        let answer = match &self.st {
            St::Asking { ask, .. } => ask.answer(),
            _ => None,
        };
        if let Some(a) = answer {
            self.answered(t, a);
        }
        if LOOK.take() || t >= self.t_watch {
            self.t_watch = t + 0.25;
            self.watch(t);
        }
        let covered = self.wins.is_some() && self.back.done(t);
        if (self.broken || (self.wins.is_none() && t - self.since > 3.0)) && !matches!(self.st, St::Handing(_) | St::Behind { .. } | St::Opening { .. }) {
            self.hand_over(t, "the covers could not be made");
        }
        match &mut self.st {
            St::Closing if covered => {
                self.floor = 1.0;
                self.moved = true;
                self.acts.push(LockAct::Locked);
                self.state(St::Up, t);
                self.sys.guard(true, self.wins.as_ref().map(|w| w.floor));
                if std::mem::take(&mut self.want) {
                    self.prompt();
                }
            }
            St::Asking { dialog, gone, .. } => {
                let (since, there) = (self.at, self.dialog.is_some());
                if there {
                    dialog.get_or_insert(t);
                    *gone = None;
                } else if dialog.is_some() {
                    gone.get_or_insert(t);
                }
                let (dialog, gone) = (*dialog, *gone);
                if gone.is_some_and(|g| t - g > NO_ANSWER) {
                    self.hand_over(t, "Windows Hello left without an answer");
                } else if dialog.is_none() && t - since > NO_DIALOG {
                    self.hand_over(t, "Windows Hello does not come up");
                } else if dialog.is_some_and(|d| t - d > NOBODY) {
                    self.unask();
                    self.state(St::Up, t);
                }
            }
            St::Handing(next) => {
                if self.sys.windows_locked() == Some(true) {
                    self.behind(t);
                } else if t - self.at > 6.0 {
                    crate::util::log_once("[lock] Windows does not lock");
                    self.state(St::Up, t);
                    self.say(t, "Windows could not be locked");
                } else if t >= *next {
                    *next = t + 1.0;
                    self.sys.lock_windows();
                }
            }
            St::Behind { polled } => {
                // the event can get lost while the PC sleeps
                if t - *polled > 1.0 {
                    *polled = t;
                    if self.sys.windows_locked() == Some(false) && t - self.at > 3.0 {
                        self.open(t, "Windows is open");
                    }
                }
            }
            St::Opening { fade } => {
                let start = match *fade {
                    Some(f) => f,
                    // first the soft picture over everything, then the live wallpaper goes back
                    // to the desktop and gets a moment to draw there
                    None if t < self.at + 0.14 => return std::mem::take(&mut self.acts),
                    None if self.wall_asked || wall_up().is_some() => {
                        if std::mem::take(&mut self.wall_asked) {
                            self.acts.push(LockAct::WallpaperUp(false));
                            self.wall_seen = Some(t);
                        }
                        if wall_up().is_some() && t - self.wall_seen.unwrap_or(t) < 0.8 {
                            return std::mem::take(&mut self.acts);
                        }
                        self.wall_seen = None;
                        t + 0.2
                    }
                    None => t,
                };
                *fade = Some(start);
                if t >= start && self.back.to == 1.0 {
                    // the soft picture in front goes at once: the same one is right behind it
                    self.soft = Glide::still(0.0);
                    self.floor = 0.0;
                    self.back.go(t, 0.0, OPEN, 0.0);
                    self.shade.go(t, 0.0, OPEN, 0.0);
                    self.moved = true;
                    unsafe {
                        if let Some(w) = &mut self.wins {
                            w.set_through(true);
                        }
                        if IsWindow(Some(self.before)).as_bool() && IsWindowVisible(self.before).as_bool() && !self.sys.own(self.before) {
                            let _ = SetForegroundWindow(self.before);
                        }
                    }
                }
                if self.back.to == 0.0 && self.back.done(t) {
                    self.shut();
                }
            }
            _ => {}
        }
        if matches!(self.st, St::Up | St::Asking { .. }) {
            self.with_wallpaper(t);
            let after = self.info.windows_after as f64 * 60.0;
            if after > 0.0 && t - self.since > after && matches!(self.st, St::Up) {
                self.hand_over(t, "the time set for it is over");
            }
        }
        std::mem::take(&mut self.acts)
    }

    fn answered(&mut self, t: f64, a: Hello) {
        crate::log!("[lock] Windows Hello: {a:?}");
        match a {
            Hello::Verified => self.open(t, "it is the user"),
            Hello::Canceled => {
                self.unask();
                self.cool = t + 0.4;
                self.state(St::Up, t);
                if let Some(w) = &self.wins {
                    self.sys.focus(w.anchor);
                }
            }
            Hello::Missing | Hello::Failed => self.no_hello(t, "Windows Hello cannot be asked"),
            Hello::Busy | Hello::TooMany => self.hand_over(t, "Windows Hello does not take any more"),
        }
    }

    /// The live wallpaper comes up behind the soft picture, and when it runs that one clears.
    fn with_wallpaper(&mut self, t: f64) {
        if self.info.live != self.wall_asked {
            self.wall_asked = self.info.live;
            self.acts.push(LockAct::WallpaperUp(self.info.live));
        }
        let want = if self.wall_seen.is_some_and(|s| t - s > 0.2) { 0.0 } else { 1.0 };
        if self.soft.to != want {
            self.soft.go(t, want, if want == 0.0 { 0.7 } else { 0.1 }, 0.0);
            self.moved = true;
        }
    }

    /// What has to be drawn again.
    fn notice(&mut self, t: f64, info: &Info) {
        let now = Time::of(&super::local_time(), info.clock24);
        if now != self.time {
            self.time = now;
            self.draw_clock = true;
        }
        if *info != self.info {
            let i = &self.info;
            self.draw_chips |= i.notes != info.notes || i.timers != info.timers || i.battery != info.battery;
            self.draw_foot |= i.user != info.user || i.media != info.media;
            if i.glass != info.glass {
                self.draw_chips = true;
                self.draw_foot = true;
            }
            self.info = info.clone();
        }
        if !self.info.timers.is_empty() && self.second != t as i64 {
            self.second = t as i64;
            self.draw_chips = true;
        }
        if !self.hint.0.is_empty() && t > self.hint.1 {
            self.hint = ("", 0.0);
            self.draw_foot = true;
        }
        if matches!(self.st, St::Asking { .. } | St::Handing(_)) && t - self.t_spin > 0.08 {
            self.t_spin = t;
            self.draw_foot = true;
        }
    }

    // -------------------------------------------------------------- input
    /// The app's events, before it looks at them itself: true = this one was the lock's.
    pub fn event(&mut self, e: &Ev) -> bool {
        match *e {
            Ev::App(n, what, _) if n == self.msg => {
                match what {
                    KEY => self.prompt(),
                    WIN_L => self.hand_over(self.sys.now(), "Win+L"),
                    _ => {} // an answer: tick() takes it
                }
                return true;
            }
            Ev::Display | Ev::Dpi(..) if self.is_up() => {
                let m = self.sys.displays();
                self.layout(&m);
                return false; // the app has work of its own with it
            }
            _ => {}
        }
        let h = match *e {
            Ev::Move(h, ..) | Ev::Down(h, ..) | Ev::Up(h, ..) | Ev::Wheel(h, ..) | Ev::Leave(h) | Ev::Key(h, ..) | Ev::Char(h, ..) | Ev::Active(h, ..) => h,
            _ => return false,
        };
        let Some(w) = self.wins.as_ref().filter(|w| w.ours(h)) else { return false };
        // buttons are only on the main display
        let main = w.screens.first().filter(|s| s.front == h).map(|s| s.mon.scale);
        let at = |x: f32, y: f32| main.and_then(|k| self.hits.at(x / k, y / k));
        match *e {
            Ev::Move(_, x, y) => {
                let over = at(x, y);
                if over != self.hover {
                    self.hover = over;
                    self.draw_foot = true;
                }
            }
            Ev::Leave(_) => {
                self.draw_foot |= self.hover.take().is_some();
            }
            Ev::Down(_, x, y, 0) => {
                self.press = at(x, y);
                self.draw_foot = true;
                if self.press.is_none() {
                    self.prompt();
                }
            }
            Ev::Down(_, _, _, _) => self.prompt(),
            Ev::Up(_, x, y, 0) => {
                let pressed = self.press.take();
                self.draw_foot = true;
                if pressed.is_some() && at(x, y) == pressed {
                    match pressed {
                        Some(Hit::Pill) => self.prompt(),
                        Some(Hit::Windows) => self.hand_over(self.sys.now(), "the user wants Windows' sign-in"),
                        Some(Hit::Prev) => self.acts.push(LockAct::Media("prev")),
                        Some(Hit::Play) => self.acts.push(LockAct::Media("playpause")),
                        Some(Hit::Next) => self.acts.push(LockAct::Media("next")),
                        _ => {}
                    }
                }
            }
            Ev::Key(_, vk, true) if !matches!(vk, 0x1b | 0x10..=0x12 | 0xa0..=0xa5 | 0x14 | 0x90 | 0x91 | 0x5b | 0x5c) => self.prompt(),
            _ => {}
        }
        true
    }

    // -------------------------------------------------------------- drawing
    /// After tick(), in the same turn of the loop: makes the windows when they are wanted and
    /// draws what has changed. `icon` draws the icon of a Note (false = it has none).
    pub fn paint(&mut self, gpu: &Gpu, svgs: &Svgs, icon: &mut dyn FnMut(&mut Paint, R, &str) -> bool) {
        if !self.is_up() || self.broken {
            return;
        }
        if let Err(e) = self.draw(gpu, svgs, icon) {
            crate::log!("[lock] {e}{}", if session::gpu_lost(&gpu.device) { " (the graphics driver was reset)" } else { "" });
            self.broken = true;
        }
    }

    fn draw(&mut self, gpu: &Gpu, svgs: &Svgs, icon: &mut dyn FnMut(&mut Paint, R, &str) -> bool) -> Result<()> {
        let t = self.sys.now();
        let mut fresh = false;
        unsafe {
            if self.wins.is_none() {
                self.wins = Some(Wins::open(gpu, &self.mons)?);
                fresh = true;
            } else if let Some(w) = &mut self.wins {
                if w.fit(gpu, &self.mons)? {
                    fresh = true;
                }
            }
        }
        if fresh {
            self.draw_soft = true;
            self.draw_clock = true;
            self.draw_chips = true;
            self.draw_foot = true;
            self.moved = true;
        }
        let looks = self.looks.get_or_insert_with(|| Looks::new(gpu));
        let Some(w) = &mut self.wins else { return Ok(()) };

        // glass shows the live wallpaper move behind it, a few times a second
        let ver = gpu.backdrop.borrow().ver;
        if ver != self.seen_ver && self.soft.to == 0.0 && t - self.t_glass > 0.12 && !matches!(self.st, St::Behind { .. }) {
            self.seen_ver = ver;
            self.t_glass = t;
            self.draw_clock = true;
            self.draw_chips = true;
            self.draw_foot = true;
        }
        if std::mem::take(&mut self.draw_soft) {
            for s in &mut w.screens {
                let (uv, dark) = (backdrop_of(gpu, &s.mon), shade_for(gpu, &s.mon));
                let k = s.picture.w as f32 / ((s.mon.rc.right - s.mon.rc.left) as f32 / s.mon.scale);
                s.picture.draw(gpu, (0.0, 0.0), k, &mut |p| looks.picture(p, uv))?;
                s.shade.draw(gpu, (0.0, 0.0), k, &mut |p| looks.shade(p, dark))?;
            }
        }
        if let (Some(s), Some(f)) = (w.screens.first(), &mut w.face) {
            let (m, k) = (s.mon, s.mon.scale);
            let origin = |r: R| (m.rc.left as f32 + (r.x * k).round(), m.rc.top as f32 + (r.y * k).round());
            if std::mem::take(&mut self.draw_clock) {
                if self.digits.as_ref().is_none_or(|d| d.text != self.time.time || d.size != f.at.size) {
                    self.digits = Digits::new(gpu, &self.time.time, f.at.size);
                }
                let (time, digits) = (&self.time, self.digits.as_ref());
                f.clock.draw(gpu, origin(f.at.clock), k, &mut |p| looks.clock(p, time, digits, f.at.size))?;
            }
            if std::mem::take(&mut self.draw_chips) {
                let info = &self.info;
                let dim = veil(gpu, &m, f.at.chips, shade_for(gpu, &m));
                f.chips.draw(gpu, origin(f.at.chips), k, &mut |p| chips(p, info, t, dim, icon))?;
            }
            if std::mem::take(&mut self.draw_foot) {
                let v = View {
                    info: &self.info,
                    busy: match self.st {
                        St::Asking { .. } => Some(("Windows Hello", t - self.at)),
                        St::Handing(_) => Some(("Windows sign-in", t - self.at)),
                        _ => None,
                    },
                    hello: self.sys.hello() != Some(false),
                    hint: self.hint.0,
                    hover: self.hover,
                    press: self.press,
                    veil: veils(gpu, &m, f.at.foot),
                };
                let hits = &mut self.hits;
                hits.clear();
                let corner = (f.at.foot.x, f.at.foot.y);
                f.foot.draw(gpu, origin(f.at.foot), k, &mut |p| foot(p, svgs, looks.disc.as_ref(), &v, hits, corner))?;
            }
        }
        if std::mem::take(&mut self.moved) {
            unsafe {
                w._floor.1.node.fade.SetOpacity2(self.floor)?;
                for s in &w.screens {
                    s.picture.node.opacity(gpu, &self.back, t)?;
                    // both pictures come in as one
                    let g = if self.soft.to == 1.0 && self.back.to == 1.0 && self.soft.done(t) { &self.back } else { &self.soft };
                    s.soft.opacity(gpu, g, t)?;
                    s.shade.node.opacity(gpu, &self.shade, t)?;
                }
                if let (Some(f), Some(s)) = (&w.face, w.screens.first()) {
                    let k = s.mon.scale;
                    for (i, (l, r)) in [(&f.clock, f.at.clock), (&f.chips, f.at.chips), (&f.foot, f.at.foot)].into_iter().enumerate() {
                        l.node.opacity(gpu, &self.face, t)?;
                        // the clock comes from above, the rest from below
                        let to = if i < 2 { -0.7 * k } else { k };
                        l.node.slide(gpu, (r.y * k).round(), &Glide { from: self.rise.from * to, to: self.rise.to * to, ..self.rise }, t)?;
                    }
                }
                gpu.dcomp.Commit()?;
            }
        }
        if fresh {
            let l = self.look();
            self.restack(&l, true);
            self.t_watch = 0.0;
            if !matches!(self.st, St::Behind { .. } | St::Opening { .. }) {
                if let (Some(w), None) = (&self.wins, self.dialog) {
                    self.sys.focus(w.anchor);
                }
            }
        }
        Ok(())
    }
}

/// What stands where, from the top down to our lowest cover.
#[derive(Default)]
struct Look {
    /// something is not in its place
    wrong: bool,
    strangers: Vec<HWND>,
    friends: Vec<HWND>,
    dialog: Option<HWND>,
    boot: Option<HWND>,
    wall: Option<HWND>,
}
fn own_exe() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default()
}

// ------------------------------------------------------------------ the look
/// The wallpaper behind the windows is small: smooth between its pixels (cubic).
const SOFT: &str = r#"
float3 smooth_at(float2 w) {
  if (uC.y < .5) return uC.x > .5 ? float3(.10, .10, .14) : float3(.62, .66, .74);
  float2 sz; uBack.GetDimensions(sz.x, sz.y);
  float2 x = w * sz - .5, i = floor(x), f = x - i, g = 1 - f;
  float2 w0 = g * g * g / 6, w1 = (4 - 6 * f * f + 3 * f * f * f) / 6, w3 = f * f * f / 6, w2 = 1 - w0 - w1 - w3;
  float2 s0 = w0 + w1, s1 = w2 + w3;
  float2 a = (i - .5 + w1 / s0) / sz, b = (i + 1.5 + w3 / s1) / sz;
  float3 l = uBack.SampleLevel(lin, float2(a.x, a.y), 0).rgb * s0.x + uBack.SampleLevel(lin, float2(b.x, a.y), 0).rgb * s1.x;
  float3 h = uBack.SampleLevel(lin, float2(a.x, b.y), 0).rgb * s0.x + uBack.SampleLevel(lin, float2(b.x, b.y), 0).rgb * s1.x;
  return l * s0.y + h * s1.y;
}
"#;
/// P[0]: the display's part of the wallpaper. Out of focus, so that nobody sees how small it is.
const PICTURE: &str = r#"
float4 fx(float2 uv, float2 p) {
  float2 sz; uBack.GetDimensions(sz.x, sz.y);
  float3 c = 0; float n = 0;
  for (int i = 0; i < 16; i++) {
    float r = sqrt((i + .5) / 16.), a = i * 2.39996;
    float w = exp(-r * r * 1.6);
    c += smooth_at(P[0].xy + uv * P[0].zw + float2(cos(a), sin(a)) * r * 3.2 / max(sz, 1)) * w;
    n += w;
  }
  c /= n;
  float l = dot(c, float3(.2126, .7152, .0722));
  c = lerp(l.xxx, c, 1.15) * .9;
  return float4(saturate(c + (hash12(p * 7.3) - .5) / 255.), 1);
}
"#;
/// Darker where the writing is. P[0]: how much at the top and at the bottom.
const SHADE: &str = r#"
float4 fx(float2 uv, float2 p) {
  float top = pow(saturate(1 - uv.y / .46), 1.5), low = pow(saturate((uv.y - .5) / .5), 1.35);
  float a = P[0].x * top + P[0].y * low + .05;
  return float4(0, 0, 0, saturate(a + (hash12(p * 5.1 + 3.) - .5) / 255.));
}
"#;
/// The digits, cut from milky glass. uTex: how far the edge is (R, .5 = on it), P[0].x: the
/// distance from black to white, P[0].yz: where the digits begin and end. P[1]: the shadow, how
/// round the edges are, how much they bend what is behind.
const DIGITS: &str = r#"
float sd(float2 uv) { return (uTex.SampleLevel(lin, uv, 0).r - .5) * P[0].x; }
float3 behind(float2 uv) { return smooth_at(uMap.xy + uv * uMap.zw); }
float4 fx(float2 uv, float2 p) {
  float2 e = 1 / uView.xy;
  float d = sd(uv);
  float s = sd(uv - float2(0, 8) * e);
  float sh = P[1].x * pow(saturate(1 - max(s, 0) / 34), 2.8);
  float a = saturate(.5 - d * uView.z);
  if (a <= 0) return float4(0, 0, 0, sh);
  float2 g = float2(sd(uv + float2(1.6, 0) * e) - sd(uv - float2(1.6, 0) * e), sd(uv + float2(0, 1.6) * e) - sd(uv - float2(0, 1.6) * e));
  float2 n = g / max(length(g), 1e-3);
  // flat in the middle, round at the edge: there it bends what is behind
  float t = saturate(1 + d / P[1].y);
  float m = 1 - sqrt(max(1 - t * t, 0));
  float2 bend = -n * m * P[1].z * e;
  float3 c = float3(behind(uv + bend * 1.2).r, behind(uv + bend).g, behind(uv + bend * .8).b);
  float l = dot(c, float3(.2126, .7152, .0722));
  c = lerp(l.xxx, c, 1.7) * 1.15 + .06;
  // full of light at the top, clearer further down
  float y = saturate((uv.y - P[0].y) / (P[0].z - P[0].y));
  float3 body = lerp(c, 1, lerp(.86, .58, y * y * (3 - 2 * y)) - .16 * m);
  float f = dot(n, normalize(float2(-.45, -.89)));
  // the light runs along the edge, and a little of it comes back on the far side
  float edge = smoothstep(2.1, .4, abs(d + 1.0));
  float glow = saturate(1 + d / 7) * saturate(-d);
  body += glow * .12 * saturate(f) - glow * .16 * saturate(-f);
  body = lerp(body, 1, edge * saturate(.16 + .8 * pow(saturate(f), 1.3) + .42 * pow(saturate(-f), 2.5)));
  return float4(saturate(body) * a, a) + float4(0, 0, 0, sh) * (1 - a);
}
"#;
/// The round picture of the user, a little raised. P[0], P[1]: its colours.
const DISC: &str = r#"
float4 fx(float2 uv, float2 p) {
  float2 q = uv * 2 - 1;
  float r = length(q), a = saturate((1 - r) * uView.x * uView.z * .5 + .5);
  float3 c = lerp(P[0].rgb, P[1].rgb, smoothstep(0, 1, uv.y + .08 * q.x));
  float k = smoothstep(.5, 1, r);
  float3 n = normalize(float3(q * k * 1.2, 1));
  c += .16 * exp(-dot(q - float2(-.25, -.62), q - float2(-.25, -.62)) * 2.6);
  c += .34 * pow(saturate(dot(n, normalize(float3(-.42, -.78, .45)))), 6) * k;
  c *= 1 - .3 * k * saturate(dot(n.xy, float2(.3, .8)));
  c += smoothstep(.945, .985, r) * (.12 + .4 * saturate(-q.y - .1 * q.x));
  return float4(saturate(c) * a, a);
}
"#;
fn soft(src: &str) -> String {
    format!("{SOFT}{src}")
}

/// Compile the shaders ahead of time, from a quiet thread.
pub fn warm() {
    for s in [PICTURE, SHADE, DIGITS, DISC] {
        warm_effect(&soft(s));
    }
}

/// The part of the backdrop a display shows (uv: corner and size).
fn backdrop_of(gpu: &Gpu, m: &Mon) -> [f32; 4] {
    let b = gpu.backdrop.borrow();
    let (w, h) = (b.size.0.max(1.0), b.size.1.max(1.0));
    [(m.rc.left as f32 - b.origin.0) / w, (m.rc.top as f32 - b.origin.1) / h, (m.rc.right - m.rc.left) as f32 / w, (m.rc.bottom - m.rc.top) as f32 / h]
}
/// How dark the top and the bottom have to be for white writing on this wallpaper.
fn shade_for(gpu: &Gpu, m: &Mon) -> (f32, f32) {
    let (x, y, w, h) = (m.rc.left as f32, m.rc.top as f32, (m.rc.right - m.rc.left) as f32, (m.rc.bottom - m.rc.top) as f32);
    let luma = |a: f32, b: f32| gpu.backdrop_luma(x + w * 0.3, y + h * a, w * 0.4, h * (b - a)).unwrap_or(0.3);
    (lerp(0.12, 0.42, luma(0.06, 0.3)), lerp(0.24, 0.62, luma(0.68, 0.98)))
}

/// How much of the shade is over this rectangle of the display, and more on a light wallpaper:
/// glass shows the wallpaper as it is, and white writing has to be read on it.
fn veil(gpu: &Gpu, m: &Mon, r: R, dark: (f32, f32)) -> f32 {
    let h = (m.rc.bottom - m.rc.top) as f32 / m.scale;
    let y = r.cy() / h;
    let shade = dark.0 * clamp(1.0 - y / 0.46, 0.0, 1.0).powf(1.5) + dark.1 * clamp((y - 0.5) / 0.5, 0.0, 1.0).powf(1.35) + 0.05;
    let luma = gpu.backdrop_luma(m.rc.left as f32 + r.x * m.scale, m.rc.top as f32 + r.y * m.scale, r.w * m.scale, r.h * m.scale).unwrap_or(0.3);
    clamp(shade + 0.4 * crate::util::smooth(clamp((luma - 0.3) / 0.45, 0.0, 1.0)), 0.0, 0.8)
}

/// The same for the card and for the field of the lower part.
fn veils(gpu: &Gpu, m: &Mon, foot: R) -> (f32, f32) {
    let dark = shade_for(gpu, m);
    let at = |x: f32, y: f32, w: f32, h: f32| veil(gpu, m, R::new(foot.cx() - w / 2.0 + x, foot.y + y, w, h), dark);
    (at(0.0, 24.0, 400.0, 78.0), at(0.0, foot.h - 122.0, 236.0, 38.0))
}

struct Looks {
    picture: Option<Effect>,
    shade: Option<Effect>,
    digits: Option<Effect>,
    disc: Option<Effect>,
}
impl Looks {
    fn new(gpu: &Gpu) -> Looks {
        // the first two are small enough to be compiled on the spot; the digits wait for warm()
        // and are plain until then
        Looks { picture: gpu.effect(&soft(PICTURE)).ok(), shade: gpu.effect(&soft(SHADE)).ok(), digits: gpu.effect_cached(&soft(DIGITS)), disc: gpu.effect_cached(&soft(DISC)) }
    }
    fn picture(&self, p: &mut Paint, uv: [f32; 4]) {
        let r = R::new(0.0, 0.0, p.w, p.h);
        p.fill(r, C::hex("#14141a"));
        if let Some(fx) = &self.picture {
            p.effect(r, fx, &[uv], None);
        }
    }
    fn shade(&self, p: &mut Paint, dark: (f32, f32)) {
        let r = R::new(0.0, 0.0, p.w, p.h);
        match &self.shade {
            Some(fx) => p.effect(r, fx, &[[dark.0, dark.1, 0.0, 0.0]], None),
            None => p.fill(r, C::black(0.2)),
        }
    }
    fn clock(&self, p: &mut Paint, t: &Time, digits: Option<&Digits>, size: f32) {
        let w = p.w;
        for (dy, c) in [(1.0, C::black(0.22)), (0.0, C::white(0.94))] {
            p.text_al(&t.date, 0.0, 2.0 + dy, 26.0, 600, c, w, Align::Center);
        }
        let top = 40.0;
        match (&self.digits, digits) {
            (Some(fx), Some(d)) => {
                let r = R::new(((w - d.w) / 2.0).round(), top, d.w, d.h);
                let k = size / 190.0;
                p.effect(r, fx, &[[RANGE, PAD / d.h, 1.0 - PAD / d.h, 0.0], [0.34, 11.0 * k, 46.0 * k, 0.0]], Some(&d.srv));
            }
            _ => {
                let (glyphs, gw) = spread(p.gpu, &t.time, size);
                for (g, x, dy) in glyphs {
                    p.text(&g, (w - gw) / 2.0 + x, top + PAD - LEAD * size + dy, size, WEIGHT, C::white(0.9), 0.0);
                }
            }
        }
    }
}

const WEIGHT: u32 = 640;
/// From the top of a line of Inter to the top of its digits.
const LEAD: f32 = 0.242;
/// The digits one by one: closer together than in running text, the colon in their middle.
fn spread(gpu: &Gpu, text: &str, size: f32) -> (Vec<(String, f32, f32)>, f32) {
    let mut x = 0.0;
    let mut v = vec![];
    for c in text.chars() {
        let s = c.to_string();
        let w = gpu.measure(&s, size, WEIGHT).0;
        v.push((s, x, if c == ':' { -0.082 * size } else { 0.0 }));
        x += w - 0.03 * size;
    }
    (v, x + 0.03 * size)
}

/// The distance to the edge that the texture can say, from one end to the other (DIPs).
const RANGE: f32 = 64.0;
/// The pixels of its texture for a DIP. Enough for any display: distances can be enlarged
/// without getting soft.
const FINE: f32 = 2.0;
/// The shape of the time as a texture: at every point how far the next edge is.
struct Digits {
    text: String,
    size: f32,
    w: f32,
    h: f32,
    srv: ID3D11ShaderResourceView,
}
impl Digits {
    fn new(gpu: &Gpu, text: &str, size: f32) -> Option<Digits> {
        let (glyphs, w) = spread(gpu, text, size);
        let (w, h) = ((w + 2.0 * PAD).ceil(), (size * CAP + 2.0 * PAD).ceil());
        let (pw, ph) = ((w * FINE) as u32, (h * FINE) as u32);
        let off = gpu.offscreen(pw, ph).ok()?;
        let mut tex = None;
        gpu.paint(&off.rt, pw, ph, (0.0, 0.0), FINE, true, &mut |p| {
            tex = unsafe { texture_of(p) };
            p.reset_transform();
            for (g, x, dy) in &glyphs {
                p.text(g, PAD + x, PAD - LEAD * size + dy, size, WEIGHT, C::white(1.0), 0.0);
            }
        });
        let px = unsafe { read(gpu, &tex?, pw, ph) }.ok()?;
        let cover: Vec<f32> = px.chunks_exact(4).map(|c| c[3] as f32 / 255.0).collect();
        let mut d = distance(&cover, pw as usize, ph as usize);
        even(&mut d, pw as usize, ph as usize);
        let d: Vec<u16> = d.iter().map(|d| (clamp(d / FINE / RANGE + 0.5, 0.0, 1.0) * 65535.0) as u16).collect();
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC { Width: pw, Height: ph, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_R16_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
            let init = D3D11_SUBRESOURCE_DATA { pSysMem: d.as_ptr() as _, SysMemPitch: pw * 2, SysMemSlicePitch: 0 };
            let (mut t, mut srv) = (None, None);
            gpu.device.CreateTexture2D(&desc, Some(&init), Some(&mut t)).ok()?;
            gpu.device.CreateShaderResourceView(&t?, None, Some(&mut srv)).ok()?;
            Some(Digits { text: text.to_string(), size, w, h, srv: srv? })
        }
    }
}
/// (Offscreen::read must not fail; this one may, when the driver is reset.)
unsafe fn read(gpu: &Gpu, tex: &ID3D11Texture2D, w: u32, h: u32) -> Result<Vec<u8>> {
    let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() };
    let mut st = None;
    gpu.device.CreateTexture2D(&desc, None, Some(&mut st))?;
    let st = st.ok_or_else(|| Error::from(E_FAIL))?;
    gpu.ctx.CopyResource(&st, tex);
    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
    gpu.ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        out.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w as usize * 4));
    }
    gpu.ctx.Unmap(&st, 0);
    Ok(out)
}

/// How far every pixel is from the edge of a shape, given how much of each pixel the shape
/// covers: negative inside (Felzenszwalb and Huttenlocher, with the half covered pixels as
/// in TinySDF).
fn distance(cover: &[f32], w: usize, h: usize) -> Vec<f32> {
    const FAR: f32 = 1e10;
    let mut out: Vec<f32> = cover.iter().map(|&a| if a >= 1.0 { 0.0 } else if a <= 0.0 { FAR } else { (0.5 - a).max(0.0).powi(2) }).collect();
    let mut inn: Vec<f32> = cover.iter().map(|&a| if a >= 1.0 { FAR } else if a <= 0.0 { 0.0 } else { (a - 0.5).max(0.0).powi(2) }).collect();
    let n = w.max(h);
    let (mut f, mut v, mut z) = (vec![0.0f32; n], vec![0usize; n], vec![0.0f32; n + 1]);
    let mut line = |g: &mut [f32], at: usize, step: usize, len: usize| {
        for i in 0..len {
            f[i] = g[at + i * step];
        }
        let mut k = 0usize;
        v[0] = 0;
        z[0] = -FAR;
        z[1] = FAR;
        for q in 1..len {
            let cross = |r: usize| (f[q] - f[r] + (q * q) as f32 - (r * r) as f32) / (2.0 * (q as f32 - r as f32));
            let mut s = cross(v[k]);
            while s <= z[k] && k > 0 {
                k -= 1;
                s = cross(v[k]);
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = FAR;
        }
        let mut k = 0usize;
        for q in 0..len {
            while z[k + 1] < q as f32 {
                k += 1;
            }
            let d = q as f32 - v[k] as f32;
            g[at + q * step] = d * d + f[v[k]];
        }
    };
    for g in [&mut out, &mut inn] {
        for x in 0..w {
            line(g, x, w, h);
        }
        for y in 0..h {
            line(g, y * w, 1, w);
        }
    }
    out.iter().zip(&inn).map(|(o, i)| o.max(0.0).sqrt() - i.max(0.0).sqrt()).collect()
}

/// Every value a mean of itself and its neighbours: the light on an edge shows every step in it.
fn even(d: &mut [f32], w: usize, h: usize) {
    if w < 3 || h < 3 {
        return;
    }
    for y in 0..h {
        let row = &mut d[y * w..(y + 1) * w];
        let mut before = row[0];
        for x in 1..w - 1 {
            let v = row[x];
            row[x] = (before + 2.0 * v + row[x + 1]) / 4.0;
            before = v;
        }
    }
    let mut above = d[..w].to_vec();
    for y in 1..h - 1 {
        for x in 0..w {
            let v = d[y * w + x];
            d[y * w + x] = (above[x] + 2.0 * v + d[(y + 1) * w + x]) / 4.0;
            above[x] = v;
        }
    }
}

/// The glass of the small things on the lock: as dark as what is around it (`veil`), then a
/// little lighter.
fn pane(radius: f32, liquid: bool, bright: f32, veil: f32) -> Glass {
    let b = 0.1 + bright;
    let a = 1.0 - (1.0 - veil) * (1.0 - b);
    let c = b / a.max(0.001);
    Glass { radius, band: 11.0, disp: if liquid { 20.0 } else { 0.0 }, frost: if liquid { 0.45 } else { 0.85 }, tint: C::new(c, c, c, a), rim: 1.0, shadow: 0.22, shadow_blur: 16.0, shadow_y: 5.0, opacity: 1.0, pointer: None }
}
fn words(p: &mut Paint, s: &str, r: R, size: f32, weight: u32, c: C, a: Align) -> f32 {
    p.text_in(s, r.off(0.0, 0.7), size, weight, C::black(0.25 * c.a), a);
    p.text_in(s, r, size, weight, c, a)
}
fn left(sec: f64) -> String {
    let s = sec.max(0.0).ceil() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// A row of small capsules below the clock: what waits, what runs down, the battery.
fn chips(p: &mut Paint, i: &Info, t: f64, veil: f32, icon: &mut dyn FnMut(&mut Paint, R, &str) -> bool) {
    const H: f32 = 34.0;
    enum What<'a> {
        Note(&'a Note),
        More(usize),
        Timer(&'a str, f64),
        Battery(u32, bool),
    }
    let mut v: Vec<What> = vec![];
    v.extend(i.timers.iter().take(3).map(|x| What::Timer(&x.0, x.1 - t)));
    v.extend(i.notes.iter().take(5).map(What::Note));
    if i.notes.len() > 5 {
        v.push(What::More(i.notes.len() - 5));
    }
    v.extend(i.battery.map(|b| What::Battery(b.0, b.1)));
    let text = |w: &What| match w {
        What::Note(n) => (n.app.chars().take(18).collect::<String>(), n.n.to_string()),
        What::More(n) => (format!("{n} more"), String::new()),
        What::Timer(name, s) => (name.chars().take(18).collect(), left(*s)),
        What::Battery(b, _) => (format!("{b} %"), String::new()),
    };
    let mut row: Vec<(What, String, String, f32, f32)> = v
        .into_iter()
        .map(|x| {
            let (a, b) = text(&x);
            let mark = match x {
                What::More(_) => 0.0,
                What::Battery(..) => 30.0,
                _ => 26.0,
            };
            let wa = p.gpu.measure(&a, 13.0, 550).0;
            let wb = if b.is_empty() { 0.0 } else { p.gpu.measure(&b, 13.0, 700).0 + 8.0 };
            (x, a, b, wa, 14.0 + mark + wa + wb + 14.0)
        })
        .collect();
    let mut wide = row.iter().map(|r| r.4 + 10.0).sum::<f32>() - 10.0;
    while wide > p.w - 20.0 && row.len() > 1 {
        if let Some(r) = row.pop() {
            wide -= r.4 + 10.0;
        }
    }
    let mut x = ((p.w - wide) / 2.0).round();
    let y = (p.h - H) / 2.0;
    for (what, a, b, wa, w) in row {
        let r = R::new(x, y, w.round(), H);
        p.glass(r, &pane(H / 2.0, i.glass, 0.03, veil));
        let mut at = r.x + 14.0;
        let c = C::white(0.95);
        match what {
            What::Note(n) => {
                let ic = R::new(at - 3.0, y + 7.0, 20.0, 20.0);
                if !icon(p, ic, &n.icon) {
                    super::generic_icon(p, ic, &n.app);
                }
                at += 26.0 - 3.0;
            }
            What::Timer(..) => {
                // a small clock
                let (cx, cy) = (at + 8.0, y + H / 2.0);
                p.circle_stroke(cx, cy, 7.4, 1.5, c);
                p.line(cx, cy, cx, cy - 4.4, 1.5, c);
                p.line(cx, cy, cx + 3.0, cy + 1.6, 1.5, c);
                at += 24.0;
            }
            What::Battery(pc, on) => {
                super::menubar::battery(p, at, y + H / 2.0 - 6.0, pc as f32, on, c);
                at += 30.0;
            }
            What::More(_) => {}
        }
        p.text_in(&a, R::new(at, y, wa + 4.0, H), 13.0, 550, c, Align::Left);
        if !b.is_empty() {
            p.text_in(&b, R::new(at + wa + 8.0, y, 80.0, H), 13.0, 700, C::white(1.0), Align::Left);
        }
        x += r.w + 10.0;
    }
}

struct View<'a> {
    info: &'a Info,
    /// what is being waited for, and how long
    busy: Option<(&'static str, f64)>,
    hello: bool,
    hint: &'a str,
    hover: Option<Hit>,
    press: Option<Hit>,
    /// how dark the shade is behind the card and behind the field
    veil: (f32, f32),
}

/// The lower part: what plays, who is signed in, how to get in.
fn foot(p: &mut Paint, svgs: &Svgs, disc: Option<&Effect>, v: &View, hits: &mut Hits<Hit>, corner: (f32, f32)) {
    let (w, h) = (p.w, p.h);
    let cx = w / 2.0;
    let mut hit = |r: R, a: Hit| hits.add(r.off(corner.0, corner.1), a);
    let on = |a: Hit| if v.press == Some(a) { 2 } else if v.hover == Some(a) { 1 } else { 0 };

    // --- what plays
    if let Some(m) = &v.info.media {
        let r = R::new(cx - 200.0, 24.0, 400.0, 78.0);
        hit(r, Hit::Card);
        p.glass(r, &pane(22.0, v.info.glass, 0.0, v.veil.0));
        let art = R::new(r.x + 13.0, r.y + 13.0, 52.0, 52.0);
        p.shadow(art, 11.0, 0.3, 10.0, 3.0);
        p.gradient_rrect(art, 11.0, C::hex("#ff6482"), C::hex("#e8264f"));
        p.rrect_stroke(art, 11.0, 0.8, C::white(0.22));
        p.svg(svgs.g("music"), art.inset(14.0), C::white(0.96));
        let tx = art.r() + 13.0;
        let bx = r.r() - 116.0;
        let title = if m.title.is_empty() { "Playing" } else { &m.title };
        let two = !m.artist.is_empty();
        let ty = if two { r.y + 19.0 } else { r.y + 29.0 };
        p.text_in(title, R::new(tx, ty, bx - tx - 8.0, 20.0), 14.0, 650, C::white(0.97), Align::Left);
        if two {
            p.text_in(&m.artist, R::new(tx, ty + 20.0, bx - tx - 8.0, 18.0), 12.5, 450, C::white(0.72), Align::Left);
        }
        for (i, (g, a)) in [("prev", Hit::Prev), (if m.playing { "pause" } else { "play" }, Hit::Play), ("next", Hit::Next)].into_iter().enumerate() {
            let b = R::new(bx + i as f32 * 35.0, r.cy() - 17.0, 34.0, 34.0);
            hit(b, a);
            let s = on(a);
            if s > 0 {
                p.circle(b.cx(), b.cy(), 17.0, C::white(if s == 2 { 0.26 } else { 0.14 }));
            }
            let d = if a == Hit::Play { 7.5 } else { 9.0 };
            p.svg(svgs.g(g), b.inset(d), C::white(0.97));
        }
    }

    // --- who
    let ay = h - 212.0;
    let face = R::new(cx - 42.0, ay - 42.0, 84.0, 84.0);
    p.shadow(face, 42.0, 0.34, 22.0, 7.0);
    // a colour that belongs to the name
    let hue = v.info.user.bytes().fold(5u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) as usize;
    let (a, b) = [("#93b4e6", "#3f5fa8"), ("#a9a4ee", "#5a4fb0"), ("#84c9cf", "#2f7f8f"), ("#e8a0b4", "#a8486c"), ("#e9bd8d", "#ad6b3c"), ("#a9b6c8", "#566379")][hue % 6];
    let (a, b) = (C::hex(a), C::hex(b));
    match disc {
        Some(fx) => p.effect(face, fx, &[[a.r, a.g, a.b, 1.0], [b.r, b.g, b.b, 1.0]], None),
        None => p.gradient_rrect(face, 42.0, a, b),
    }
    let initial: String = v.info.user.trim().chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    p.text_in(&initial, face.off(0.0, 1.2), 38.0, 600, C::black(0.18), Align::Center);
    p.text_in(&initial, face, 38.0, 600, C::white(1.0), Align::Center);
    words(p, &v.info.user, R::new(20.0, ay + 52.0, w - 40.0, 28.0), 20.0, 650, C::white(0.98), Align::Center);

    // --- how
    let pill = R::new(cx - 118.0, h - 122.0, 236.0, 38.0);
    let s = on(Hit::Pill);
    p.glass(pill, &pane(19.0, v.info.glass, [0.05, 0.12, 0.2][s], v.veil.1));
    p.rrect_stroke(pill, 19.0, 0.8, C::white(if s > 0 { 0.4 } else { 0.24 }));
    let (text, busy) = match v.busy {
        Some((what, _)) => (what, true),
        None => (if v.hello { "Enter PIN" } else { "Sign in with Windows" }, false),
    };
    let mark = R::new(pill.x + 14.0, pill.cy() - 8.0, 16.0, 16.0);
    if busy {
        spinner(p, mark.cx(), mark.cy(), 7.5, v.busy.map(|b| b.1).unwrap_or(0.0) as f32);
    } else {
        p.svg(svgs.g("lock"), mark.off(0.0, -0.5), C::white(0.9));
        hit(pill, Hit::Pill);
        let go = R::new(pill.r() - 31.0, pill.cy() - 12.0, 24.0, 24.0);
        p.circle(go.cx(), go.cy(), 12.0, C::white([0.14, 0.24, 0.34][s]));
        p.svg(svgs.g("chevR"), go.inset(6.0).off(0.6, 0.0), C::white(0.95));
    }
    p.text_in(text, R::new(pill.x + 39.0, pill.y, pill.w - 78.0, pill.h), 14.0, 500, C::white(if busy { 0.75 } else { 0.92 }), Align::Left);
    let hint = match (v.hint, busy) {
        ("", true) => "",
        ("", false) => "Click or press any key",
        (h, _) => h,
    };
    words(p, hint, R::new(0.0, h - 76.0, w, 20.0), 13.0, 500, C::white(0.78), Align::Center);

    // --- the way out
    let s = on(Hit::Windows);
    let text = "Use Windows sign-in";
    let lw = p.gpu.measure(text, 12.5, 500).0;
    let r = R::new(cx - lw / 2.0 - 12.0, h - 42.0, lw + 24.0, 26.0);
    hit(r, Hit::Windows);
    if s > 0 {
        p.rrect(r, 13.0, C::white(if s == 2 { 0.22 } else { 0.12 }));
    }
    words(p, text, r, 12.5, 500, C::white(if s > 0 { 1.0 } else { 0.7 }), Align::Center);
}

/// The waiting wheel of a Mac: eight strokes, the brightest runs round.
fn spinner(p: &mut Paint, x: f32, y: f32, r: f32, t: f32) {
    for i in 0..8 {
        let a = i as f32 / 8.0 * std::f32::consts::TAU;
        let age = (t * 1.1 - i as f32 / 8.0).rem_euclid(1.0);
        let (s, c) = a.sin_cos();
        p.line(x + s * r * 0.48, y - c * r * 0.48, x + s * r, y - c * r, 1.9, C::white(0.95 - 0.72 * age));
    }
}

// ------------------------------------------------------------------ preview
/// `MacDesktop.exe --lock-preview <dir> [picture.png]...`: the whole lock screen as pictures.
pub fn cli(args: &[String]) -> bool {
    let Some(i) = args.iter().position(|a| a == "--lock-preview") else { return false };
    preview(std::path::Path::new(args.get(i + 1).map(|s| s.as_str()).unwrap_or("lock-preview")));
    true
}

/// A wallpaper for the previews: soft waves, P[0].x = by day.
const PAPER: &str = r#"
float4 fx(float2 uv, float2 p) {
  float2 q = float2((uv.x * P[0].z + P[0].y) * 1.78, uv.y);
  float day = P[0].x;
  float3 c = lerp(lerp(float3(.05, .06, .16), float3(.46, .16, .42), pow(uv.y, 1.3)), lerp(float3(.45, .70, .96), float3(.98, .88, .80), pow(uv.y, 1.1)), day);
  float2 s = q - float2(1.32, .34);
  c += lerp(float3(.75, .30, .45), float3(1, .85, .6), day) * exp(-dot(s, s) * 9) * .8;
  for (int i = 0; i < 6; i++) {
    float k = i / 5.;
    float y = .46 + .11 * i + .07 * sin(q.x * (2.1 + .5 * i) + i * 1.9) + .03 * sin(q.x * (5.3 - .4 * i) + i * 4.1);
    float d = q.y - y;
    float3 night = lerp(float3(.55, .20, .55), float3(.03, .04, .16), k), noon = lerp(float3(.55, .78, .95), float3(.10, .38, .55), k);
    float3 h = lerp(night, noon, day) * (1.25 - .9 * saturate(d * 3.2)) + .10 * exp(-abs(d) * 60);
    c = lerp(c, h, smoothstep(-.0008, .0008, d));
  }
  return float4(saturate(c), 1);
}
"#;

fn preview(dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(dir);
    super::set_capture(true);
    let Ok(gpu) = Gpu::new() else { return crate::log!("[lock] no GPU") };
    let t = std::time::Instant::now();
    warm();
    crate::log!("[lock] shaders ready after {:.0} ms", t.elapsed().as_secs_f32() * 1000.0);
    let svgs = Svgs::load();
    let Ok(paper) = gpu.effect(PAPER) else { return };
    let looks = Looks::new(&gpu);
    let mon = |x: i32, y: i32, w: i32, h: i32, scale: f32| Mon { rc: RECT { left: x, top: y, right: x + w, bottom: y + h }, work: RECT::default(), primary: x == 0, scale };
    let music = Some(Media { title: "Weightless (Ambient Transmission)".into(), artist: "Marconi Union".into(), playing: true, app: String::new() });
    let notes = vec![Note { app: "WhatsApp".into(), icon: String::new(), n: 3 }, Note { app: "Discord".into(), icon: String::new(), n: 12 }, Note { app: "Outlook".into(), icon: String::new(), n: 1 }];
    let now = 1000.0;
    let plain = Info { user: "Marko Horvat".into(), clock24: true, glass: true, live: true, ..Default::default() };
    let full = Info { media: music.clone(), notes, timers: vec![("Pasta".into(), now + 541.0)], battery: Some((78, true)), ..plain.clone() };
    let time = Time { date: "Thursday, December 31".into(), time: "21:47".into() };

    // one display as it looks once everything has settled, or on its way (how much of the covers, how much of the writing)
    let shot = |name: &str, m: Mon, day: f32, main: bool, info: &Info, busy: Option<(&'static str, f64)>, time: &Time, back: f32, face: f32, small: u32| {
        let (w, h) = ((m.rc.right - m.rc.left) as u32, (m.rc.bottom - m.rc.top) as u32);
        // small, as the app has it: every pixel the mean of 4 x 4
        let two = w == 2560;
        let all = (if two { 5120.0 } else { w as f32 }, h as f32);
        let (sw, sh) = (if two { 640 } else { 320 }, if two { 180 } else { (320 * h / w).max(8) });
        if let Ok(o) = gpu.offscreen(sw * 4, sh * 4) {
            gpu.paint(&o.rt, sw * 4, sh * 4, (0.0, 0.0), 1.0, true, &mut |p| p.effect(R::new(0.0, 0.0, p.w, p.h), &paper, &[[day, 0.0, if two { 2.0 } else { 1.0 }, 0.0]], None));
            let (_, _, px) = shrink(&o.read(&gpu), sw * 4, sh * 4, 4);
            gpu.set_backdrop(sw, sh, &px, (0.0, 0.0), all);
        }
        let Ok(off) = gpu.offscreen(w, h) else { return };
        let (uv, dark) = (backdrop_of(&gpu, &m), shade_for(&gpu, &m));
        let at = place(&m);
        let digits = Digits::new(&gpu, &time.time, at.size);
        let started = std::time::Instant::now();
        gpu.paint(&off.rt, w, h, (m.rc.left as f32, m.rc.top as f32), m.scale, true, &mut |p| {
            p.reset_transform();
            let all = R::new(0.0, 0.0, p.w, p.h);
            if back < 1.0 {
                // some desktop
                p.fill(all, C::hex("#2b5876"));
                for (x, y, c) in [(0.1, 0.14, "#f4f4f6"), (0.42, 0.2, "#1e1e22")] {
                    p.rrect(R::new(p.w * x, p.h * y, p.w * 0.4, p.h * 0.55), 12.0, C::hex(c));
                }
            }
            p.alpha = back;
            if info.live {
                let n = if two { 2.0 } else { 1.0 };
                p.effect(all, &paper, &[[day, uv[0] * n, uv[2] * n, 0.0]], None);
            } else {
                looks.picture(p, uv);
            }
            looks.shade(p, dark);
            p.alpha = 1.0;
            if main {
                let (pw, ph) = (p.w, p.h);
                p.alpha = face;
                let rise = (1.0 - face) * 26.0;
                for (i, r) in [at.clock, at.chips, at.foot].into_iter().enumerate() {
                    (p.w, p.h) = (r.w, r.h);
                    p.translate(r.x, r.y + if i < 2 { -0.7 * rise } else { rise });
                    match i {
                        0 => looks.clock(p, time, digits.as_ref(), at.size),
                        1 => chips(p, info, now, veil(&gpu, &m, r, dark), &mut |_, _, _| false),
                        _ => foot(p, &svgs, looks.disc.as_ref(), &View { info, busy, hello: true, hint: "", hover: None, press: None, veil: veils(&gpu, &m, r) }, &mut Hits::default(), (0.0, 0.0)),
                    }
                    p.reset_transform();
                }
                p.alpha = 1.0;
                (p.w, p.h) = (pw, ph);
            }
            if busy.is_some() {
                // Windows Hello's own dialog, roughly
                let r = R::new(p.w / 2.0 - 228.0, p.h / 2.0 - 190.0, 456.0, 380.0);
                p.shadow(r, 8.0, 0.5, 40.0, 14.0);
                p.rrect(r, 8.0, C::hex("#2b2b2b"));
                p.text_in("Windows Security", R::new(r.x + 24.0, r.y + 20.0, 300.0, 20.0), 13.0, 400, C::white(0.8), Align::Left);
                p.text_in("(Windows Hello asks here)", r, 16.0, 500, C::white(0.8), Align::Center);
            }
        });
        gpu.finish();
        let ms = started.elapsed().as_secs_f32() * 1000.0;
        let px = off.read(&gpu);
        let path = dir.join(format!("{name}.png"));
        if small > 1 {
            let (sw, sh, spx) = shrink(&px, w, h, small);
            let _ = save_png(&gpu.wic, &path, sw, sh, &spx, true);
        } else {
            let _ = save_png(&gpu.wic, &path, w, h, &px, true);
        }
        crate::log!("[lock] {name}: {w}x{h}, drawn in {ms:.1} ms");
    };
    let (a, b) = (mon(0, 0, 2560, 1440, 1.0), mon(2560, 0, 2560, 1440, 1.0));
    shot("lock-dark", a, 0.0, true, &plain, None, &time, 1.0, 1.0, 1);
    shot("lock-dark-second", b, 0.0, false, &plain, None, &time, 1.0, 1.0, 2);
    shot("lock-dark-music", a, 0.0, true, &full, None, &time, 1.0, 1.0, 1);
    shot("lock-light", a, 1.0, true, &plain, None, &time, 1.0, 1.0, 1);
    shot("lock-light-second", b, 1.0, false, &plain, None, &time, 1.0, 1.0, 2);
    shot("lock-light-music", a, 1.0, true, &full, None, &time, 1.0, 1.0, 1);
    shot("lock-prompt", a, 0.0, true, &full, Some(("Windows Hello", 0.7)), &time, 1.0, 1.0, 2);
    // without the live wallpaper the soft picture is all there is
    shot("lock-static", a, 0.0, true, &Info { live: false, media: music.clone(), ..plain.clone() }, None, &time, 1.0, 1.0, 2);
    // a laptop, a display at 200 %, one on its side
    let am = Time { date: "Sunday, June 7".into(), time: "9:05".into() };
    shot("lock-laptop", mon(0, 0, 1366, 768, 1.0), 1.0, true, &full, None, &am, 1.0, 1.0, 1);
    shot("lock-200", mon(0, 0, 2880, 1800, 2.0), 0.0, true, &full, None, &time, 1.0, 1.0, 2);
    shot("lock-portrait", mon(0, 0, 1080, 1920, 1.0), 0.0, true, &full, None, &am, 1.0, 1.0, 1);
    // coming and going
    let mut g = Glide::still(0.0);
    let mut f = Glide::still(0.0);
    g.go(0.0, 1.0, CLOSE, 0.0);
    f.go(0.0, 1.0, 0.5, 0.08);
    for (i, t) in [0.04, 0.1, 0.18, 0.3, 0.6].into_iter().enumerate() {
        shot(&format!("closing-{i}-{t:.2}s"), a, 0.0, true, &Info { live: false, ..full.clone() }, None, &time, g.at(t), f.at(t).max(0.0), 4);
    }
    g.go(1.0, 0.0, OPEN, 0.0);
    f.go(1.0, 0.0, 0.3, 0.0);
    for (i, t) in [0.05, 0.12, 0.25, 0.4].into_iter().enumerate() {
        shot(&format!("opening-{i}-{t:.2}s"), a, 0.0, true, &Info { live: false, ..full.clone() }, None, &time, g.at(1.0 + t), f.at(1.0 + t), 4);
    }
}
/// Every pixel the mean of n x n.
fn shrink(px: &[u8], w: u32, h: u32, n: u32) -> (u32, u32, Vec<u8>) {
    let (sw, sh) = (w / n, h / n);
    let mut out = vec![0u8; (sw * sh * 4) as usize];
    for y in 0..sh {
        for x in 0..sw {
            for c in 0..4 {
                let mut s = 0u32;
                for j in 0..n {
                    for i in 0..n {
                        s += px[(((y * n + j) * w + x * n + i) * 4 + c) as usize] as u32;
                    }
                }
                out[((y * sw + x) * 4 + c) as usize] = (s / (n * n)) as u8;
            }
        }
    }
    (sw, sh, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A PC that is not this one: nothing here is ever locked.
    struct World {
        t: f64,
        /// Windows is locked, and whether it does that when it is asked to
        locked: bool,
        obeys: bool,
        asked_windows: u32,
        can_lock: bool,
        cannot_cover: bool,
        hello: Option<bool>,
        answer: Option<Hello>,
        cancelled: u32,
        guarded: bool,
    }
    #[derive(Clone)]
    struct Fake(Rc<RefCell<World>>);
    impl Ask for Fake {
        fn answer(&self) -> Option<Hello> {
            self.0.borrow().answer
        }
        fn cancel(&self) {
            self.0.borrow_mut().cancelled += 1;
        }
    }
    impl Sys for Fake {
        fn now(&self) -> f64 {
            self.0.borrow().t
        }
        fn displays(&self) -> Vec<Mon> {
            let rc = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
            vec![Mon { rc, work: rc, primary: true, scale: 1.0 }]
        }
        fn cannot_cover(&self) -> bool {
            self.0.borrow().cannot_cover
        }
        fn lock_windows(&self) -> bool {
            let mut w = self.0.borrow_mut();
            w.asked_windows += 1;
            w.locked |= w.obeys;
            w.obeys
        }
        fn can_lock(&self) -> bool {
            self.0.borrow().can_lock
        }
        fn windows_locked(&self) -> Option<bool> {
            Some(self.0.borrow().locked)
        }
        fn elsewhere(&self) -> bool {
            false
        }
        fn hello(&self) -> Option<bool> {
            self.0.borrow().hello
        }
        fn probe(&self) {}
        fn ask(&self, _: HWND, _: &str, _: HWND, _: u32) -> Box<dyn Ask> {
            Box::new(self.clone())
        }
        fn foreground(&self) -> HWND {
            HWND::default()
        }
        fn focus(&self, _: HWND) {}
        fn own(&self, _: HWND) -> bool {
            true
        }
        fn exe(&self, _: HWND) -> String {
            String::new()
        }
        fn is_dialog(&self, _: HWND, _: HWND) -> bool {
            false
        }
        fn guard(&self, up: bool, _: Option<HWND>) {
            self.0.borrow_mut().guarded = up;
        }
    }

    fn start() -> (Fake, Lock) {
        let w = Fake(Rc::new(RefCell::new(World { t: 100.0, locked: false, obeys: true, asked_windows: 0, can_lock: true, cannot_cover: false, hello: Some(true), answer: None, cancelled: 0, guarded: false })));
        let l = Lock::with(Box::new(w.clone()), HWND::default(), 1);
        (w, l)
    }
    /// The time goes on by so many seconds; what the app was told to do meanwhile.
    fn run(w: &Fake, l: &mut Lock, secs: f64) -> Vec<LockAct> {
        let mut v = vec![];
        for _ in 0..(secs * 20.0).round() as i32 {
            w.0.borrow_mut().t += 0.05;
            let t = w.0.borrow().t;
            v.extend(l.tick(t, &Info::default()));
        }
        v
    }
    /// Covered, and Windows Hello is asked. (There are no windows here, so the lock must not
    /// wait for its covers.)
    fn asking() -> (Fake, Lock) {
        let (w, mut l) = start();
        l.lock(Why::User);
        l.since = f64::MAX;
        l.state(St::Asking { ask: Box::new(w.clone()), dialog: None, gone: None }, 100.0);
        (w, l)
    }
    fn open(v: &[LockAct]) -> bool {
        v.contains(&LockAct::Unlocked)
    }

    #[test]
    fn it_opens_for_the_user_only() {
        let (w, mut l) = asking();
        assert!(!open(&run(&w, &mut l, 5.0)) && l.is_up());
        w.0.borrow_mut().answer = Some(Hello::Verified);
        assert!(open(&run(&w, &mut l, 2.0)));
        assert!(!l.is_up() && !w.0.borrow().guarded && w.0.borrow().asked_windows == 0);
    }

    #[test]
    fn a_no_is_a_no() {
        let (w, mut l) = asking();
        w.0.borrow_mut().answer = Some(Hello::Canceled);
        assert!(!open(&run(&w, &mut l, 30.0)));
        assert!(matches!(l.st, St::Up) && w.0.borrow().guarded && w.0.borrow().asked_windows == 0);
        for a in [Hello::Busy, Hello::TooMany, Hello::Missing, Hello::Failed] {
            let (w, mut l) = asking();
            w.0.borrow_mut().answer = Some(a);
            let v = run(&w, &mut l, 2.0);
            assert!(!open(&v) && matches!(v[..], [LockAct::WindowsLock(_)]), "{a:?}: {v:?}");
            assert!(w.0.borrow().locked && matches!(l.st, St::Behind { .. }));
        }
    }

    #[test]
    fn windows_takes_over_when_nothing_comes() {
        // Hello shows nothing
        let (w, mut l) = asking();
        assert!(run(&w, &mut l, 9.0).is_empty());
        assert!(matches!(run(&w, &mut l, 3.0)[..], [LockAct::WindowsLock(_)]));
        // it stays locked until the sign-in, and only that opens it
        assert!(!open(&run(&w, &mut l, 60.0)) && l.is_up());
        w.0.borrow_mut().locked = false;
        l.session(8);
        assert!(open(&run(&w, &mut l, 2.0)) && !l.is_up());
    }

    #[test]
    fn no_covers_no_lock_of_ours() {
        let (w, mut l) = start();
        l.lock(Why::Idle);
        assert!(l.is_up() && w.0.borrow().guarded);
        let v = run(&w, &mut l, 4.0);
        assert!(matches!(v[..], [LockAct::WindowsLock(_)]) && w.0.borrow().locked);
        // a game has the display, or somebody is far away: at once
        let (w, mut l) = start();
        w.0.borrow_mut().cannot_cover = true;
        l.lock(Why::User);
        assert!(!l.is_up() && w.0.borrow().locked);
    }

    #[test]
    fn it_never_opens_because_windows_would_not_lock() {
        let (w, mut l) = asking();
        {
            let mut w = w.0.borrow_mut();
            w.obeys = false;
            w.answer = Some(Hello::TooMany);
        }
        let v = run(&w, &mut l, 5.0);
        assert!(!open(&v) && w.0.borrow().asked_windows >= 4, "it is asked again and again");
        w.0.borrow_mut().answer = None;
        assert!(!open(&run(&w, &mut l, 20.0)) && matches!(l.st, St::Up) && w.0.borrow().guarded);
    }

    #[test]
    fn the_lock_of_windows_and_ours() {
        // Win+L without ours: ours stands behind it and goes with it
        let (w, mut l) = start();
        w.0.borrow_mut().locked = true;
        l.session(7);
        assert!(l.is_up() && !open(&run(&w, &mut l, 10.0)));
        // the event of the sign-in got lost
        w.0.borrow_mut().locked = false;
        assert!(open(&run(&w, &mut l, 4.0)) && !l.is_up());
        // the session goes to another PC while ours is up
        let (w, mut l) = asking();
        l.session(3);
        assert!(w.0.borrow().locked && w.0.borrow().cancelled == 1);
        // a sign-in nobody waited for does nothing
        let (_, mut l) = start();
        l.session(8);
        assert!(!l.is_up());
    }

    #[test]
    fn keys_behind_the_lock() {
        let none = Mods { alt: false, ctrl: false, altgr: false, win: false };
        assert!(decide(b'A' as u32, none, false) == Verdict::Ask);
        assert!(decide(b'A' as u32, none, true) == Verdict::Pass);
        assert!(decide(0x1b, none, false) == Verdict::Take);
        for typing in [false, true] {
            assert!(decide(0x09, Mods { alt: true, ..none }, typing) == Verdict::Take, "Alt+Tab");
            assert!(decide(0x73, Mods { alt: true, ..none }, typing) == Verdict::Take, "Alt+F4");
            assert!(decide(0x1b, Mods { ctrl: true, ..none }, typing) == Verdict::Take, "Ctrl+Esc");
            assert!(decide(b'R' as u32, Mods { win: true, ..none }, typing) == Verdict::Take, "Win+R");
            assert!(decide(b'L' as u32, Mods { win: true, ..none }, typing) == Verdict::Windows, "Win+L");
        }
        assert!(decide(b'Q' as u32, Mods { alt: true, ctrl: true, altgr: true, ..none }, true) == Verdict::Pass, "AltGr writes");
    }
}
