// The start-up screen: at a fresh sign-in the displays are black with the star and a thin bar
// until the desktop is ready, instead of showing Windows assembling itself. The cover is a
// process of its own (`MacDesktop.exe --boot-cover <pid of the app>`): its memory is gone when
// it leaves, and it goes on moving while the app is busy starting.
//   the app       start() -> Cover { progress, finish }; warm() once, any time later
//   the process   black windows on every display before any GPU work, then the star and the bar,
//                 drawn by a thread of their own. It stays above what opens, never takes the
//                 focus, and leaves by itself in any case: after 25 s, when the app is gone, on
//                 a click or a key.
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::Arc;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::gfx::{Effect, Gpu, Paint, C, R};
use crate::sys::session::{self, Shared};
use crate::sys::win;
use crate::util::{approach, clamp, data_dir, lerp, smooth};

// ------------------------------------------------------------------ the app's side
/// What the two processes tell each other. All zero at first.
#[repr(C)]
struct Block {
    /// how far the app is (the bits of an f32)
    progress: AtomicU32,
    /// it is ready
    done: AtomicU32,
    /// 1 = the displays are black, 2 = the cover has left
    state: AtomicU32,
}
fn name(pid: u32) -> String {
    format!("Local\\MacDesktopBoot.{pid}")
}

/// The start-up screen, seen from the app. Dropping it is the same as finish().
pub struct Cover {
    block: Shared<Block>,
}
impl Cover {
    /// How far the start is, 0..1. The bar follows smoothly and never goes back.
    pub fn progress(&self, v: f32) {
        self.block.it.progress.store(clamp(v, 0.0, 1.0).to_bits(), Relaxed);
    }
    /// The desktop is ready: the bar fills up, the star leaves and the black fades away.
    pub fn finish(&self) {
        self.block.it.done.store(1, SeqCst);
    }
    /// The displays are black: nothing the app opens from now on is seen.
    pub fn up(&self) -> bool {
        self.block.it.state.load(SeqCst) == 1
    }
    /// It has left (or somebody clicked it away).
    pub fn gone(&self) -> bool {
        self.block.it.state.load(SeqCst) == 2
    }
}
impl Drop for Cover {
    fn drop(&mut self) {
        self.finish();
    }
}

/// Is this the start after a sign-in, not one in the middle of the day? `shown` is the sign-in
/// the last start-up screen was for.
fn fresh(since: f64, logon: i64, shown: &str, remote: bool, safe: bool) -> bool {
    !remote && !safe && (0.0..180.0).contains(&since) && shown.trim().parse() != Ok(logon)
}

/// Put the start-up screen up, once for every sign-in. Returns within a few milliseconds.
/// None = not this time: the app starts as it always did.
pub fn start(sound: bool) -> Option<Cover> {
    let f = session::facts()?;
    let file = data_dir().join("boot");
    if !fresh(f.since_logon(), f.logon, &std::fs::read_to_string(&file).unwrap_or_default(), session::remote(), session::safe_mode()) {
        return None;
    }
    let block = Shared::create(&name(std::process::id()))?;
    let _ = std::fs::write(&file, f.logon.to_string());
    let args = format!("--boot-cover {}{}", std::process::id(), if sound { " --sound" } else { "" });
    let _ = std::thread::Builder::new().name("boot cover".into()).stack_size(256 * 1024).spawn(move || {
        if session::spawn(&args, None).is_none() {
            log!("[boot] no start-up screen: the process did not start");
        }
    });
    Some(Cover { block })
}

/// Compile the star for the next start (on a quiet thread; nothing to do once it is there).
/// The start-up screen itself never waits for the compiler: it draws a flat star then.
pub fn warm() {
    let _ = std::thread::Builder::new().name("boot star".into()).stack_size(8 << 20).spawn(|| unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        crate::gfx::warm_effect(STAR);
    });
}

// ------------------------------------------------------------------ the course of events
/// Seconds.
#[derive(Clone, Copy)]
struct Limits {
    /// the star is there for at least this long, or this long without one
    least: f64,
    least_dark: f64,
    /// a click or a key takes the cover away after this
    poke: f64,
    /// it begins to leave after this, whatever the app says
    most: f64,
}
const LIMITS: Limits = Limits { least: 2.1, least_dark: 3.0, poke: 2.0, most: 23.6 };

/// The bar: follows the app without jumps, creeps on when the app says nothing for a while,
/// never goes back.
#[derive(Default)]
struct Bar {
    v: f32,
    speed: f32,
    goal: f32,
    quiet: f32,
}
impl Bar {
    fn step(&mut self, dt: f32, told: f32, done: bool) -> f32 {
        if done {
            // full in about a third of a second, from wherever it is
            self.goal = 1.0;
            self.speed = approach(self.speed, 3.4 * (1.02 - self.v) + 0.9, 16.0, dt);
        } else {
            // the last bit is only for being done; and a wait still looks like work
            let told = told.min(1.0) * 0.94;
            if told > self.goal {
                self.goal = told;
                self.quiet = 0.0;
            }
            self.quiet += dt;
            if self.quiet > 0.4 {
                self.goal += (0.955 - self.goal).max(0.0) * 0.085 * dt;
            }
            self.speed = approach(self.speed, (self.goal - self.v).max(0.0) * 2.6, 7.0, dt);
        }
        self.v = (self.v + self.speed * dt).min(if done { 1.0 } else { self.goal.max(self.v) });
        self.v
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    /// the star turns, the bar fills
    Run,
    /// the bar is full, for a moment
    Full,
    /// star and bar leave
    Leave,
    /// the black fades
    Fade,
    Over,
}
/// What happens when, without any window.
struct Show {
    lim: Limits,
    /// since the start, since the phase began, since the star was there
    t: f64,
    at: f64,
    star: f64,
    phase: Phase,
    bar: Bar,
    /// leaving in a hurry
    fast: bool,
}
/// How it looks at one moment.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Look {
    /// opacity of the star and the bar
    star: f32,
    bar: f32,
    /// how full the bar is
    full: f32,
    /// the star grows a little while it leaves
    size: f32,
    black: f32,
}
impl Show {
    fn new(lim: Limits) -> Show {
        Show { lim, t: 0.0, at: 0.0, star: -1.0, phase: Phase::Run, bar: Bar::default(), fast: false }
    }
    fn go(&mut self, p: Phase) {
        self.phase = p;
        self.at = 0.0;
    }
    /// `drawn`: the star has been on the display; `gone`: the app is not there any more;
    /// `poked`: somebody clicked or pressed a key.
    fn step(&mut self, dt: f64, told: f32, done: bool, drawn: bool, gone: bool, poked: bool) -> Look {
        self.t += dt;
        self.at += dt;
        if drawn {
            self.star = if self.star < 0.0 { 0.0 } else { self.star + dt };
        }
        let early = matches!(self.phase, Phase::Run | Phase::Full);
        if gone && self.phase != Phase::Over && !(self.phase == Phase::Fade && self.fast) {
            // nothing comes any more: away with it at once
            self.fast = true;
            if self.phase != Phase::Fade {
                self.star = -1.0;
                self.go(Phase::Fade);
            }
        } else if early && ((poked && self.t >= self.lim.poke) || self.t >= self.lim.most) {
            self.fast = poked;
            self.go(Phase::Leave);
        }
        let long_enough = if self.star >= 0.0 { self.star >= self.lim.least } else { self.t >= self.lim.least_dark };
        // an app that is ready early lets the bar run along with the time that is left
        let told = if done { told.max(self.star as f32 / self.lim.least as f32) } else { told };
        let full = self.bar.step(dt as f32, told, done && long_enough || self.phase != Phase::Run);
        let (leave, fade) = if self.fast { (0.18, 0.4) } else { (0.36, 0.72) };
        match self.phase {
            Phase::Run if done && long_enough && full >= 0.999 => self.go(Phase::Full),
            Phase::Full if self.at >= 0.26 => self.go(Phase::Leave),
            Phase::Leave if self.at >= leave => self.go(Phase::Fade),
            Phase::Fade if self.at >= fade => self.go(Phase::Over),
            _ => {}
        }
        // in: the star first, the bar a moment later
        let (mut star, mut bar) = if self.star >= 0.0 { (smooth(self.star as f32 / 0.7), smooth((self.star as f32 - 0.35) / 0.5)) } else { (0.0, 0.0) };
        let (mut size, mut black) = (lerp(0.94, 1.0, 1.0 - (1.0 - clamp(self.star as f32 / 1.1, 0.0, 1.0)).powi(3)), 1.0);
        match self.phase {
            Phase::Leave => {
                let k = (self.at / leave) as f32;
                star *= 1.0 - smooth((k - 0.15) / 0.85);
                bar *= 1.0 - smooth(k / 0.7);
                size *= 1.0 + 0.05 * k * k;
            }
            Phase::Fade => {
                (star, bar) = (0.0, 0.0);
                black = 1.0 - smooth((self.at / fade) as f32);
            }
            Phase::Over => (star, bar, black) = (0.0, 0.0, 0.0),
            _ => {}
        }
        Look { star, bar, full, size, black }
    }
}

// ------------------------------------------------------------------ the picture
/// The window of the star and the bar, in DIPs, and where in it they are.
const VIEW: (f32, f32) = (440.0, 520.0);
const STAR_AT: (f32, f32, f32) = (220.0, 200.0, 300.0); // centre and side of its square
const BAR_AT: R = R::new(110.0, 432.0, 220.0, 5.0);
/// How far down the display the star stands.
const HIGH: f32 = 0.435;

/// The mark as a solid of brushed metal: an astroid with a ridge along every ray, turning in a
/// dark studio with two soft lights and a third that sweeps across. P[0] = turn, nod, time,
/// where the sweep is.
pub const STAR: &str = r#"
static const float EX = .575, EZ = 1.5, TH = .32, RND = .00034;
float3x3 turn() {
  float a = P[0].x, b = P[0].y;
  float3x3 ry = float3x3(cos(a), 0, sin(a), 0, 1, 0, -sin(a), 0, cos(a));
  float3x3 rx = float3x3(1, 0, 0, 0, cos(b), -sin(b), 0, sin(b), cos(b));
  return mul(rx, ry);
}
// < 0 inside: |x|^EX + |y|^EX + |z / TH|^EZ = 1, the ridges a little rounded
float body(float3 q) {
  float2 a = pow(q.xy * q.xy + RND, EX * .5);
  return a.x + a.y + pow(abs(q.z / TH), EZ) - 1.;
}
float3 slope(float3 q) {
  float2 g = EX * q.xy * pow(q.xy * q.xy + RND, EX * .5 - 1.);
  return float3(g, EZ / TH * sign(q.z) * pow(abs(q.z / TH) + 1e-5, EZ - 1.));
}
// a soft box of light in the direction n, `size` wide and high, brightest in its middle
float box(float3 d, float3 n, float3 u, float2 size, float soft) {
  float k = dot(d, n);
  if (k <= .02) return 0.;
  float2 q = float2(dot(d, cross(n, u)), dot(d, u)) / k;
  float2 e = smoothstep(size + soft, size - soft, abs(q));
  return e.x * e.y * (.62 + .38 * exp(-dot(q, q) * 1.6));
}
float3 studio(float3 d) {
  float3 c = lerp(float3(.010, .011, .016), float3(.12, .135, .18), smoothstep(-.75, 1., d.y));
  c += float3(1., .975, .94) * 1.75 * box(d, normalize(float3(-.55, .60, .58)), normalize(float3(.32, .68, -.44)), float2(.66, .36), .42);
  c += float3(.70, .80, 1.) * .95 * box(d, normalize(float3(.92, .10, .38)), float3(0, 1, 0), float2(.22, .9), .3);
  c += float3(1., .90, .87) * .30 * box(d, normalize(float3(-.35, -.80, .48)), normalize(float3(.1, .5, .85)), float2(.8, .3), .45);
  float s = dot(d, normalize(float3(.93, .36, 0))) - P[0].w;
  c += float3(1., .99, .97) * (3.2 * exp(-s * s * 160.) + .5 * exp(-s * s * 14.)) * smoothstep(-.45, .3, d.z);
  return c;
}
float3 shade(float3 q, float3x3 m, float3 dw) {
  float3 n = normalize(slope(q));
  // brushed from the middle towards the points: fine lines that spread the light across them
  float an = atan2(q.y, q.x), r = length(q.xy);
  float3 across = normalize(float3(-q.y, q.x, 0) + 1e-5);
  float line_ = (vnoise(float2(an * 260., r * 3.)) - .5) + .6 * (vnoise(float2(an * 700. + 9., r * 6.)) - .5);
  line_ *= smoothstep(.02, .22, r);
  float3 c = 0;
  static const float w[5] = { .12, .23, .30, .23, .12 };
  for (int i = 0; i < 5; i++) {
    float3 k = normalize(n + across * ((i - 2) * .085 + line_ * .075));
    c += studio(reflect(dw, mul(m, k))) * w[i];
  }
  c *= 1. + line_ * .22;
  float3 nw = mul(m, n);
  float f = pow(1. - saturate(-dot(nw, dw)), 5.);
  c *= lerp(float3(.80, .815, .85), 1., f);
  // where the rays meet it shadows itself a little; the edge keeps a hairline of light
  c *= lerp(.62, 1., smoothstep(.0, .26, r));
  c += float3(.5, .58, .8) * .10 * smoothstep(.4, .0, abs(nw.z)) * smoothstep(-.4, .8, nw.y);
  return c;
}
float4 look(float2 e, float3x3 m) {
  // e: -1..1 over the square; a long lens
  float3 ro = float3(0, 0, 7.), rd = normalize(float3(e * 1.09, -7.));
  float3 o = mul(ro, m), d = mul(rd, m);
  // the slab it lies in
  float ta = 5.7, tb = 8.3;
  if (abs(d.z) > 1e-4) {
    float2 z = (float2(-TH, TH) - o.z) / d.z;
    ta = max(ta, min(z.x, z.y)); tb = min(tb, max(z.x, z.y));
  }
  if (ta >= tb) return 0;
  float t = ta;
  [loop] for (int i = 0; i < 96; i++) {
    float3 q = o + d * t;
    float f = body(q), g = length(slope(q)) + .35;
    if (f < .0006) {
      for (int j = 0; j < 3; j++) { float3 h = o + d * t; t -= clamp(body(h) / min(dot(slope(h), d), -.05), -.02, .02); }
      return float4(shade(o + d * t, m, rd), 1.);
    }
    t += max(f / g * .65, .0026);
    if (t > tb) break;
  }
  return 0;
}
float4 fx(float2 uv, float2 p) {
  float3x3 m = turn();
  float2 e = (uv * 2. - 1.) * float2(1, -1);
  float px = 2. / (uView.x * uView.z);
  float4 c = 0;
  static const float2 at[4] = { float2(-.375, -.125), float2(.125, -.375), float2(.375, .125), float2(-.125, .375) };
  for (int i = 0; i < 4; i++) {
    float4 l = look(e + at[i] * px, m);
    // toned one by one: a bright facet does not eat the edge beside it
    c += float4(pow(aces(l.rgb * 1.25), 1. / 2.2) * l.a, l.a) * .25;
  }
  // a breath of light around it
  float r = length(e);
  float g = pow(saturate(1. - r), 3.) * .10 + exp(-r * r * 26.) * .10;
  float3 halo = max(float3(.62, .72, 1.) * g + (hash12(p * uView.z) - .5) / 300., 0.);
  return float4(c.rgb + halo * (1. - c.a), saturate(c.a + g * (1. - c.a)));
}
"#;

/// The star and the bar, `t` seconds after the star appeared.
fn paint(p: &mut Paint, star: Option<&Effect>, logo: &str, l: Look, t: f32) {
    let (cx, cy, side) = STAR_AT;
    if l.star > 0.002 {
        let s = side * l.size;
        let r = R::new(cx - s / 2.0, cy - s / 2.0, s, s);
        p.alpha = l.star;
        match star {
            Some(fx) => {
                // it comes round to the front, then sways slowly; the light crosses it now and then
                let turn = -0.95 * (-t * 1.15).exp() + 0.62 * (t * 0.62 - 0.35).sin() * smooth(t / 2.4);
                let nod = 0.10 + 0.06 * (t * 0.47 + 1.0).sin();
                let sweep = -1.5 + 3.0 * ((t + 0.25) / 2.6).fract();
                p.effect(r, fx, &[[turn, nod, t, sweep]], None);
            }
            None => p.svg(logo, r.inset(s * 0.02), C::white(0.94)),
        }
        p.alpha = 1.0;
    }
    if l.bar > 0.002 {
        let b = BAR_AT;
        p.alpha = l.bar;
        p.rrect(b, b.h / 2.0, C::white(0.17));
        // a sliver is a dot first: the round ends stay round
        p.rrect(R::new(b.x, b.y, b.h + (b.w - b.h) * l.full, b.h), b.h / 2.0, C::white(0.95));
        p.alpha = 1.0;
    }
}

// ------------------------------------------------------------------ the process
/// What the windows' thread and the drawing thread share.
#[derive(Default)]
struct Stage {
    /// the look, as the bits of f32
    look: [AtomicU32; 4],
    /// window size in px, px per DIP
    size: [AtomicU32; 2],
    scale: AtomicU32,
    drawn: AtomicBool,
    stop: AtomicBool,
}
impl Stage {
    fn put(&self, l: &Look) {
        for (a, v) in self.look.iter().zip([l.star, l.bar, l.full, l.size]) {
            a.store(v.to_bits(), Relaxed);
        }
    }
    fn get(&self) -> Look {
        let v = |i: usize| f32::from_bits(self.look[i].load(Relaxed));
        Look { star: v(0), bar: v(1), full: v(2), size: v(3), black: 1.0 }
    }
}

thread_local! {
    static POKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static DISPLAYS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static RAISE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// Tests have no other process whose windows could come up above: theirs count too.
static OWN_COUNT: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
thread_local! {
    /// displays a test makes up
    static FAKE: std::cell::RefCell<Option<Vec<super::Mon>>> = const { std::cell::RefCell::new(None) };
}
fn displays() -> Vec<super::Mon> {
    #[cfg(test)]
    if let Some(v) = FAKE.with(|f| f.borrow().clone()) {
        return v;
    }
    super::monitors()
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_KEYDOWN | WM_SYSKEYDOWN => {
            POKED.set(true);
            LRESULT(0)
        }
        WM_INPUT => {
            // the cover has no focus, so keys come this way; only that one went down matters
            use windows::Win32::UI::Input::*;
            let (mut d, mut n) = (RAWINPUT::default(), std::mem::size_of::<RAWINPUT>() as u32);
            let got = GetRawInputData(HRAWINPUT(l.0 as *mut _), RID_INPUT, Some(&mut d as *mut _ as _), &mut n, std::mem::size_of::<RAWINPUTHEADER>() as u32);
            if got != u32::MAX && d.header.dwType == RIM_TYPEKEYBOARD.0 && d.data.keyboard.Flags & 1 == 0 {
                POKED.set(true);
            }
            DefWindowProcW(h, m, w, l)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => {
            // no pointer over a start-up screen
            let _ = SetCursor(None);
            LRESULT(1)
        }
        WM_DISPLAYCHANGE => {
            DISPLAYS.set(true);
            LRESULT(0)
        }
        WM_CLOSE => LRESULT(0),
        _ => DefWindowProcW(h, m, w, l),
    }
}
/// A window of any program appeared or came to the front.
unsafe extern "system" fn shown(_: HWINEVENTHOOK, _: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
    if obj == OBJID_WINDOW.0 && child == CHILDID_SELF as i32 && GetAncestor(h, GA_ROOT) == h {
        RAISE.set(true);
    }
}

/// The black windows and, above them, the clear one of the star.
struct Windows {
    black: Vec<HWND>,
    star: HWND,
    alpha: u8,
    through: bool,
}
impl Windows {
    unsafe fn make(ex: WINDOW_EX_STYLE, title: PCWSTR) -> HWND {
        CreateWindowExW(ex | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED, w!("MacDesktopBoot"), title, WS_POPUP, 0, 0, 8, 8, None, None, Some(GetModuleHandleW(None).unwrap_or_default().into()), None).unwrap_or_default()
    }
    unsafe fn open(stage: &Stage) -> Windows {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: GetModuleHandleW(None).unwrap_or_default().into(),
            lpszClassName: w!("MacDesktopBoot"),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let mut w = Windows { black: vec![], star: HWND::default(), alpha: 255, through: false };
        w.layout(stage);
        w.star = Self::make(WS_EX_NOREDIRECTIONBITMAP, w!("Mac Desktop Start"));
        let _ = SetLayeredWindowAttributes(w.star, COLORREF(0), 255, LWA_ALPHA);
        w.layout(stage);
        w
    }
    /// A black window on every display, the star on the main one.
    unsafe fn layout(&mut self, stage: &Stage) {
        let mons = displays();
        while self.black.len() > mons.len() {
            let _ = DestroyWindow(self.black.pop().unwrap_or_default());
        }
        for (i, m) in mons.iter().enumerate() {
            let rc = (m.rc.left, m.rc.top, m.rc.right - m.rc.left, m.rc.bottom - m.rc.top);
            if i == self.black.len() {
                let h = Self::make(WINDOW_EX_STYLE(0), w!("Mac Desktop Start Black"));
                let _ = SetLayeredWindowAttributes(h, COLORREF(0), self.alpha, LWA_ALPHA);
                self.black.push(h);
            }
            // black from the first frame on: painted now, not when a message comes round
            let below = if self.star.is_invalid() { HWND_TOPMOST } else { self.star };
            let _ = SetWindowPos(self.black[i], Some(below), rc.0, rc.1, rc.2, rc.3, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let _ = UpdateWindow(self.black[i]);
        }
        if let (Some(m), false) = (mons.first(), self.star.is_invalid()) {
            let (w, h) = ((VIEW.0 * m.scale).round() as i32, (VIEW.1 * m.scale).round() as i32);
            stage.scale.store(m.scale.to_bits(), Relaxed);
            stage.size[0].store(w as u32, Relaxed);
            stage.size[1].store(h as u32, SeqCst);
            let x = m.rc.left + (m.rc.right - m.rc.left - w) / 2;
            let y = m.rc.top + ((m.rc.bottom - m.rc.top) as f32 * HIGH - STAR_AT.1 * m.scale).round() as i32;
            let _ = SetWindowPos(self.star, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }
    /// Is anything that can be seen above one of ours?
    unsafe fn covered(&self) -> bool {
        let me = std::process::id();
        let mut h = GetTopWindow(None).unwrap_or_default();
        let mut left = self.black.len() + 1;
        for _ in 0..2000 {
            if h.is_invalid() {
                return false;
            }
            if h == self.star || self.black.contains(&h) {
                left -= 1;
                if left == 0 {
                    return false;
                }
            } else if IsWindowVisible(h).as_bool() && (win::pid_of(h) != me || OWN_COUNT.load(Relaxed)) && !win::cloaked(h) {
                let mut r = RECT::default();
                let _ = GetWindowRect(h, &mut r);
                if r.right > r.left && r.bottom > r.top {
                    return true;
                }
            }
            h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
        }
        false
    }
    /// Back above everything: the star first, so that the black never covers it.
    unsafe fn raise(&self) {
        let f = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        let _ = SetWindowPos(self.star, Some(HWND_TOPMOST), 0, 0, 0, 0, f);
        for &b in &self.black {
            let _ = SetWindowPos(b, Some(self.star), 0, 0, 0, 0, f);
        }
    }
    unsafe fn fade(&mut self, black: f32) {
        let a = (clamp(black, 0.0, 1.0) * 255.0).round() as u8;
        if a == self.alpha {
            return;
        }
        self.alpha = a;
        for &b in &self.black {
            let _ = SetLayeredWindowAttributes(b, COLORREF(0), a, LWA_ALPHA);
        }
        // half way the desktop can be used already
        if a < 150 && !self.through {
            self.through = true;
            for &b in self.black.iter().chain([&self.star]) {
                let ex = GetWindowLongPtrW(b, GWL_EXSTYLE);
                SetWindowLongPtrW(b, GWL_EXSTYLE, ex | WS_EX_TRANSPARENT.0 as isize);
            }
        }
    }
    unsafe fn close(&mut self) {
        for b in self.black.drain(..).chain([self.star]) {
            let _ = DestroyWindow(b);
        }
        self.star = HWND::default();
    }
}

/// Draws the star's window until it is told to stop.
fn draw(hwnd: isize, stage: &Stage) {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    let gpu = match Gpu::new() {
        Ok(g) => g,
        Err(e) => {
            log!("[boot] no GPU, black only: {e}");
            return;
        }
    };
    let star = gpu.effect_cached(STAR);
    let svgs = super::Svgs::load();
    let size = || (stage.size[0].load(SeqCst).max(1), stage.size[1].load(SeqCst).max(1));
    let (w, h) = size();
    let Ok(mut surf) = gpu.surface(HWND(hwnd as *mut _), w, h) else { return };
    let t0 = std::time::Instant::now();
    while !stage.stop.load(Relaxed) {
        let (w, h) = size();
        surf.resize(&gpu, w, h);
        let (l, t) = (stage.get(), t0.elapsed().as_secs_f32());
        surf.draw(&gpu, (0.0, 0.0), f32::from_bits(stage.scale.load(Relaxed)).max(0.5), true, &mut |p| paint(p, star.as_ref(), svgs.g("logo"), l, t));
        gpu.end_frame();
        stage.drawn.store(true, SeqCst);
        // in step with the display, but not more than 60 or so a second: the app needs the PC now
        let at = std::time::Instant::now();
        while at.elapsed().as_millis() < 12 {
            if unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.is_err() {
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
        }
    }
}

/// The cover itself: returns when it has left. `block` is the app's word, `app` its process.
unsafe fn run(app: HANDLE, block: &Block, lim: Limits, sound: Option<Vec<u8>>, probe: &mut dyn FnMut(&Windows, &Show)) {
    let stage = Arc::new(Stage::default());
    let mut wins = Windows::open(&stage);
    block.state.store(1, SeqCst);
    POKED.set(false);
    // this thread only looks after the windows: nothing of the GPU can hold it up
    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    let hooks = [(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW), (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_OBJECT_UNCLOAKED, EVENT_OBJECT_UNCLOAKED)].map(|(a, b)| SetWinEventHook(a, b, None, Some(shown), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS));
    {
        use windows::Win32::UI::Input::*;
        let k = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 6, dwFlags: RIDEV_INPUTSINK, hwndTarget: wins.star };
        let _ = RegisterRawInputDevices(&[k], std::mem::size_of::<RAWINPUTDEVICE>() as u32);
    }
    let (s2, h) = (stage.clone(), wins.star.0 as isize);
    let drawing = std::thread::Builder::new().name("boot draw".into()).stack_size(8 << 20).spawn(move || draw(h, &s2)).ok();

    let mut show = Show::new(lim);
    let mut last = std::time::Instant::now();
    let mut looked = 0.0;
    let mut playing = None;
    loop {
        MsgWaitForMultipleObjectsEx(None, 12, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        if DISPLAYS.take() {
            wins.layout(&stage);
        }
        if RAISE.take() || show.t - looked > 0.1 {
            looked = show.t;
            if wins.covered() {
                wins.raise();
            }
        }
        let drawn = stage.drawn.load(SeqCst);
        if drawn && playing.is_none() {
            if let Some(wav) = &sound {
                play(wav);
            }
            playing = Some(std::time::Instant::now());
        }
        // a PC that was busy for a second does not make the star jump
        let dt = last.elapsed().as_secs_f64().min(0.25);
        last = std::time::Instant::now();
        let gone = WaitForSingleObject(app, 0) == WAIT_OBJECT_0;
        let look = show.step(dt, f32::from_bits(block.progress.load(Relaxed)), block.done.load(SeqCst) != 0, drawn, gone, POKED.take());
        stage.put(&look);
        wins.fade(look.black);
        probe(&wins, &show);
        if show.phase == Phase::Over {
            break;
        }
    }
    for h in hooks {
        let _ = UnhookWinEvent(h);
    }
    stage.stop.store(true, SeqCst);
    wins.close();
    block.state.store(2, SeqCst);
    if let Some(d) = drawing {
        let _ = d.join();
    }
    // the chord rings on after the black has gone
    if let (Some(_), Some(at)) = (&sound, playing) {
        std::thread::sleep(std::time::Duration::from_secs_f32(LENGTH + 0.2).saturating_sub(at.elapsed()));
    }
}

/// `MacDesktop.exe --boot-cover <pid> [--sound]`, `--boot-preview <dir>`, `--boot-test`.
pub fn cli(args: &[String]) -> bool {
    let after = |s: &str| args.iter().position(|a| a == s).map(|i| args.get(i + 1).cloned().unwrap_or_default());
    if let Some(pid) = after("--boot-cover") {
        let Some(pid) = pid.parse::<u32>().ok() else { return true };
        unsafe {
            let Ok(app) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return true };
            let Some(block) = Shared::<Block>::open(&name(pid)) else { return true };
            run(app, block.it, LIMITS, args.iter().any(|a| a == "--sound").then(chord), &mut |_, _| {});
        }
        return true;
    }
    if let Some(dir) = after("--boot-preview") {
        preview(Path::new(if dir.is_empty() { "." } else { &dir }));
        return true;
    }
    if after("--boot-dummy").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(30));
        return true;
    }
    if after("--boot-test").is_some() {
        let _ = std::thread::spawn(|| unsafe { test_process() }).join();
        return true;
    }
    false
}

/// `--boot-test`: the real process on a desktop nobody sees, without the sound: how soon the
/// displays are black, what it costs, and that it leaves when it is told to and when the app dies.
unsafe fn test_process() {
    use windows::Win32::System::ProcessStatus::*;
    use windows::Win32::System::StationsAndDesktops::*;
    let desk = w!("MacDesktopBootTest");
    let Ok(d) = CreateDesktopW(desk, None, None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None) else { return };
    if SetThreadDesktop(d).is_err() {
        return;
    }
    let ms = |t: std::time::Instant| t.elapsed().as_secs_f32() * 1000.0;
    for dies in [false, true] {
        // stands in for the app: a process that is told what to do by being ended
        let Some(app) = session::spawn("--boot-dummy", Some("MacDesktopBootTest")) else { return };
        let Some(block) = Shared::<Block>::create(&name(app.pid)) else { return };
        let cover = Cover { block };
        let t = std::time::Instant::now();
        let Some(p) = session::spawn(&format!("--boot-cover {}", app.pid), Some("MacDesktopBootTest")) else { return };
        while !cover.up() && t.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_micros(500));
        }
        log!("[boot test] black after {:.0} ms", ms(t));
        for i in 1..=5 {
            std::thread::sleep(std::time::Duration::from_millis(500));
            cover.progress(i as f32 / 5.0);
        }
        let (mut m, mut c) = (PROCESS_MEMORY_COUNTERS_EX::default(), [FILETIME::default(); 4]);
        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, false, p.pid) {
            let _ = GetProcessMemoryInfo(h, &mut m as *mut _ as _, std::mem::size_of_val(&m) as u32);
            let [a, b, k, u] = &mut c;
            let _ = GetProcessTimes(h, a, b, k, u);
            let _ = CloseHandle(h);
        }
        let cpu = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e4;
        log!("[boot test] after {:.1} s: {:.0} MB private, {:.0} ms of processor time", t.elapsed().as_secs_f32(), m.PrivateUsage as f64 / 1048576.0, cpu(c[2]) + cpu(c[3]));
        let t = std::time::Instant::now();
        if dies {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, app.pid) {
                let _ = TerminateProcess(h, 1);
                let _ = CloseHandle(h);
            }
        } else {
            cover.finish();
        }
        while !cover.gone() && t.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let left = ms(t);
        while p.running() && t.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        log!("[boot test] {}: left after {left:.0} ms, process gone after {:.0} ms", if dies { "the app died" } else { "ready" }, ms(t));
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, app.pid) {
            let _ = TerminateProcess(h, 1);
            let _ = CloseHandle(h);
        }
    }
}

// ------------------------------------------------------------------ the chord
const RATE: usize = 44100;
/// Seconds.
const LENGTH: f32 = 2.6;

/// The start-up chord as a WAV file: D A F# C# E A, struck softly from the bottom up, a little
/// apart left and right, in a small room. All of it is made here.
fn chord() -> Vec<u8> {
    let n = (LENGTH * RATE as f32) as usize;
    let mut dry = [vec![0f32; n], vec![0f32; n]];
    // (pitch, level, starts at, decays with, partials)
    let notes: [(f32, f32, f32, f32, usize); 8] = [
        (73.42, 0.95, 0.00, 1.30, 5),
        (110.00, 0.62, 0.02, 1.15, 5),
        (185.00, 0.55, 0.05, 1.05, 4),
        (277.18, 0.36, 0.09, 0.95, 4),
        (329.63, 0.34, 0.13, 0.95, 3),
        (440.00, 0.30, 0.17, 0.90, 3),
        (880.00, 0.050, 0.26, 0.80, 1),
        (1318.51, 0.026, 0.33, 0.70, 1),
    ];
    let tau = std::f32::consts::TAU;
    for (k, (f, level, at, decay, partials)) in notes.into_iter().enumerate() {
        let start = (at * RATE as f32) as usize;
        let attack = 0.085 + 0.05 * (k as f32 / 7.0);
        for (side, out) in dry.iter_mut().enumerate() {
            // the two sides are a hair out of tune: wide, and slowly alive
            let detune = 1.0 + (if side == 0 { -1.0 } else { 1.0 }) * (0.0007 + 0.00012 * k as f32);
            let pan = 1.0 + (if (k + side) % 2 == 0 { 0.16 } else { -0.16 }) * (k > 0) as u8 as f32;
            for h in 1..=partials {
                let fh = f * h as f32 * detune;
                let amp = level * pan / (h as f32).powf(1.9);
                let fall = decay / (1.0 + 0.45 * (h - 1) as f32);
                let w = tau * fh / RATE as f32;
                let phase = 0.6 * h as f32 + k as f32;
                for (i, o) in out[start..].iter_mut().enumerate() {
                    let t = i as f32 / RATE as f32;
                    let rise = smooth(t / attack);
                    *o += (w * i as f32 + phase).sin() * amp * rise * (-t / fall).exp();
                }
            }
        }
    }
    // a small room: four echoes that feed themselves and two that blur them, on each side
    let mut wet = [vec![0f32; n], vec![0f32; n]];
    for side in 0..2 {
        let x = &dry[side];
        for (d, g) in [(1557, 0.74), (1687, 0.72), (1811, 0.70), (2017, 0.68)] {
            let d = d + side * 37;
            let mut buf = vec![0f32; d];
            let mut low = 0.0;
            for i in 0..n {
                let y = buf[i % d];
                low = y * 0.62 + low * 0.38;
                buf[i % d] = x[i] + low * g;
                wet[side][i] += y * 0.25;
            }
        }
        for d in [347 + side * 11, 113 + side * 7] {
            let mut buf = vec![0f32; d];
            for v in wet[side].iter_mut().enumerate() {
                let (i, v) = v;
                let y = buf[i % d];
                let s = *v + y * 0.6;
                buf[i % d] = s;
                *v = y - s * 0.6;
            }
        }
    }
    let mix = |s: usize, i: usize| (dry[s][i] + wet[s][i] * 0.55) * smooth((n - i) as f32 / RATE as f32 / 0.7);
    let peak = (0..n).map(|i| mix(0, i).abs().max(mix(1, i).abs())).fold(1e-6, f32::max);
    let gain = 0.27 / peak;
    let bytes = n * 4;
    let mut w = Vec::with_capacity(44 + bytes);
    w.extend(b"RIFF");
    w.extend((36 + bytes as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    for v in [1u16, 2] {
        w.extend(v.to_le_bytes()); // PCM, two channels
    }
    w.extend((RATE as u32).to_le_bytes());
    w.extend((RATE as u32 * 4).to_le_bytes());
    for v in [4u16, 16] {
        w.extend(v.to_le_bytes());
    }
    w.extend(b"data");
    w.extend((bytes as u32).to_le_bytes());
    for i in 0..n {
        for s in 0..2 {
            w.extend(((mix(s, i) * gain * 32767.0).round() as i16).to_le_bytes());
        }
    }
    w
}
/// The caller keeps `wav` until it has ended.
fn play(wav: &[u8]) {
    use windows::Win32::Media::Audio::*;
    unsafe {
        let _ = PlaySoundW(PCWSTR(wav.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT | SND_SYSTEM);
    }
}

// ------------------------------------------------------------------ previews
/// `--boot-preview <dir>`: the whole sequence as pictures (nothing opens), and the chord.
fn preview(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let gpu = Gpu::new().expect("gpu");
    let t = std::time::Instant::now();
    let star = gpu.effect(STAR).map_err(|e| log!("star: {e}")).ok();
    log!("[boot] star ready in {:.0} ms", t.elapsed().as_secs_f32() * 1000.0);
    let svgs = super::Svgs::load();
    let _ = std::fs::write(dir.join("chord.wav"), chord());

    // the star alone, large, from its first moment on
    let (cw, ch) = (6u32, 2u32);
    let (vw, vh) = (VIEW.0 as u32, 420u32);
    if let Ok(off) = gpu.offscreen(vw * cw, vh * ch) {
        let mut took = 0.0f32;
        gpu.paint(&off.rt, vw * cw, vh * ch, (0.0, 0.0), 1.0, true, &mut |p| {
            p.fill(R::new(0.0, 0.0, p.w, p.h), C::black(1.0));
        });
        let mut px = vec![0u8; (vw * cw * vh * ch * 4) as usize];
        for i in 0..cw * ch {
            let t = 0.45 + i as f32 * 0.42;
            let Ok(one) = gpu.offscreen(vw, vh) else { continue };
            let l = Look { star: 1.0, bar: 0.0, full: 0.0, size: 1.0, black: 1.0 };
            let at = std::time::Instant::now();
            gpu.paint(&one.rt, vw, vh, (0.0, 0.0), 1.0, true, &mut |p| {
                p.fill(R::new(0.0, 0.0, p.w, p.h), C::black(1.0));
                paint(p, star.as_ref(), svgs.g("logo"), l, t);
            });
            gpu.finish();
            took = took.max(at.elapsed().as_secs_f32() * 1000.0);
            let s = one.read(&gpu);
            let (ox, oy) = ((i % cw * vw) as usize, (i / cw * vh) as usize);
            for y in 0..vh as usize {
                let a = ((oy + y) * (vw * cw) as usize + ox) * 4;
                px[a..a + vw as usize * 4].copy_from_slice(&s[y * vw as usize * 4..(y + 1) * vw as usize * 4]);
            }
        }
        let _ = crate::gfx::save_png(&gpu.wic, &dir.join("star.png"), vw * cw, vh * ch, &px, true);
        log!("[boot] a frame of the star: {took:.1} ms at most");
    }

    // the sequence: an app that needs 3.4 s, drawn over a made-up desktop that shows at the end
    let (w, h) = (1280u32, 720u32);
    let mut show = Show::new(LIMITS);
    let shots = [0.05, 0.45, 0.8, 1.4, 2.4, 3.3, 3.75, 4.02, 4.2, 4.4, 4.6, 4.9];
    let (mut n, mut t) = (0, 0.0f64);
    while n < shots.len() && t < 30.0 {
        let dt = 1.0 / 60.0;
        t += dt;
        let l = show.step(dt, (t / 3.4) as f32, t > 3.4, t > 0.2, false, false);
        if t < shots[n] {
            continue;
        }
        let Ok(off) = gpu.offscreen(w, h) else { break };
        gpu.paint(&off.rt, w, h, (0.0, 0.0), 0.5, true, &mut |p| {
            let (dw, dh) = (p.w, p.h);
            p.gradient_rrect(R::new(0.0, 0.0, dw, dh), 0.0, C::hex("#3d2a6b"), C::hex("#e0708a"));
            p.fill(R::new(0.0, 0.0, dw, 28.0), C::white(0.25));
            p.rrect(R::new(dw / 2.0 - 420.0, dh - 92.0, 840.0, 76.0), 22.0, C::white(0.3));
            p.fill(R::new(0.0, 0.0, dw, dh), C::black(l.black));
            p.translate((dw - VIEW.0) / 2.0, dh * HIGH - STAR_AT.1);
            paint(p, star.as_ref(), svgs.g("logo"), l, (t - 0.2) as f32);
            p.reset_transform();
        });
        let _ = crate::gfx::save_png(&gpu.wic, &dir.join(format!("boot-{n:02}-{:.2}s.png", shots[n])), w, h, &off.read(&gpu), true);
        log!("[boot] {t:.2} s {:?} {l:?}", show.phase);
        n += 1;
    }
    // and what it looks like before the star has ever been compiled
    if let Ok(off) = gpu.offscreen(w, h) {
        gpu.paint(&off.rt, w, h, (0.0, 0.0), 0.5, true, &mut |p| {
            let (dw, dh) = (p.w, p.h);
            p.fill(R::new(0.0, 0.0, dw, dh), C::black(1.0));
            p.translate((dw - VIEW.0) / 2.0, dh * HIGH - STAR_AT.1);
            paint(p, None, svgs.g("logo"), Look { star: 1.0, bar: 1.0, full: 0.4, size: 1.0, black: 1.0 }, 1.0);
            p.reset_transform();
        });
        let _ = crate::gfx::save_png(&gpu.wic, &dir.join("boot-flat.png"), w, h, &off.read(&gpu), true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// An app that is ready after `ready` seconds; what was seen, 60 times a second.
    fn course(ready: f64, seconds: f64, more: impl Fn(f64) -> (bool, bool)) -> Vec<(f64, Phase, Look)> {
        let mut s = Show::new(LIMITS);
        let (mut v, mut t) = (vec![], 0.0);
        while t < seconds && s.phase != Phase::Over {
            t += 1.0 / 60.0;
            let (gone, poked) = more(t);
            let l = s.step(1.0 / 60.0, (t / ready) as f32, t >= ready, t > 0.3, gone, poked);
            v.push((t, s.phase, l));
        }
        v
    }

    #[test]
    fn the_start_takes_its_course() {
        let v = course(4.0, 40.0, |_| (false, false));
        // the bar never goes back and never makes a jump that can be seen
        for w in v.windows(2) {
            let d = w[1].2.full - w[0].2.full;
            assert!((-1e-6..0.075).contains(&d), "{d} at {:.2}", w[1].0);
        }
        let end = v.last().unwrap();
        assert_eq!(end.1, Phase::Over);
        assert!((5.2..6.2).contains(&end.0), "{}", end.0);
        // full before anything leaves, and gone from the black before that fades
        assert!(v.iter().filter(|x| x.1 == Phase::Leave).all(|x| x.2.full >= 0.999 && x.2.black == 1.0));
        assert!(v.iter().filter(|x| x.1 == Phase::Fade).all(|x| x.2.star == 0.0 && x.2.bar == 0.0));
        let fade = v.iter().filter(|x| x.1 == Phase::Fade).count() as f64 / 60.0;
        assert!((0.65..0.8).contains(&fade), "{fade}");
        // an app that is ready at once: the star is still seen for two seconds
        let v = course(0.1, 40.0, |_| (false, false));
        assert!((3.0..4.6).contains(&v.last().unwrap().0), "{}", v.last().unwrap().0);
    }

    #[test]
    fn the_bar_never_stands_still_for_long() {
        // the app says a third and then nothing for twelve seconds
        let mut b = Bar::default();
        let (mut last, mut still) = (0.0, 0.0f32);
        for i in 0..12 * 60 {
            let v = b.step(1.0 / 60.0, 0.33, false);
            assert!(v >= last);
            // a 220 px bar moves by a pixel at least every second
            still = if v - last > 1e-5 { 0.0 } else { still + 1.0 / 60.0 };
            assert!(still < 0.7, "{still} s at {i}");
            last = v;
        }
        assert!((0.45..0.95).contains(&last), "{last}");
        // and it is full soon after the app is ready
        let mut n = 0;
        while b.step(1.0 / 60.0, 0.33, true) < 0.999 {
            n += 1;
            assert!(n < 45);
        }
    }

    #[test]
    fn it_leaves_whatever_happens() {
        // the app never gets ready
        let v = course(1e9, 60.0, |_| (false, false));
        let end = v.last().unwrap();
        assert!(end.1 == Phase::Over && end.0 <= 25.0, "{}", end.0);
        // the app is gone: at once
        let v = course(1e9, 60.0, |t| (t > 1.0, false));
        assert!(v.last().unwrap().0 < 1.6, "{}", v.last().unwrap().0);
        // a click: not in the first two seconds, quickly after that
        let v = course(1e9, 60.0, |t| (false, (t - 1.0).abs() < 0.05));
        assert!(v.last().unwrap().0 > 20.0);
        let v = course(1e9, 60.0, |t| (false, (t - 2.5).abs() < 0.05));
        assert!(v.last().unwrap().0 < 3.4, "{}", v.last().unwrap().0);
        // gone while it leaves
        let v = course(3.0, 60.0, |t| (t > 4.2, false));
        assert_eq!(v.last().unwrap().1, Phase::Over);
    }

    #[test]
    fn once_for_every_sign_in() {
        assert!(fresh(20.0, 77, "", false, false));
        assert!(fresh(20.0, 77, "76", false, false));
        assert!(!fresh(20.0, 77, " 77\n", false, false));
        assert!(!fresh(500.0, 77, "", false, false));
        assert!(!fresh(-3.0, 77, "", false, false)); // the clock was set back
        assert!(!fresh(20.0, 77, "", true, false) && !fresh(20.0, 77, "", false, true));
    }

    #[test]
    fn the_chord_is_soft_and_short() {
        let t = std::time::Instant::now();
        let w = chord();
        let took = t.elapsed();
        let _ = std::fs::create_dir_all(data_dir());
        std::fs::write(data_dir().join("chord.wav"), &w).unwrap();
        assert_eq!((&w[..4], &w[8..16], &w[36..40]), (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]));
        let u32_at = |i: usize| u32::from_le_bytes(w[i..i + 4].try_into().unwrap()) as usize;
        assert_eq!((u32_at(4) + 8, u32_at(40) + 44), (w.len(), w.len()));
        let v: Vec<f32> = w[44..].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32767.0).collect();
        let (l, r): (Vec<f32>, Vec<f32>) = (v.iter().step_by(2).copied().collect(), v.iter().skip(1).step_by(2).copied().collect());
        let secs = l.len() as f32 / RATE as f32;
        let peak = v.iter().fold(0f32, |a, b| a.max(b.abs()));
        let rms = |a: &[f32]| (a.iter().map(|x| x * x).sum::<f32>() / a.len() as f32).sqrt();
        println!("{secs:.2} s, peak {peak:.3} ({:.1} dBFS), rms {:.3}, made in {:.0} ms", 20.0 * peak.log10(), rms(&v), took.as_secs_f32() * 1000.0);
        assert!((2.4..2.8).contains(&secs) && (0.2..0.3).contains(&peak));
        // it comes softly, is loudest early on, and ends in silence without a click
        let part = |a: f32, b: f32| rms(&l[(a * RATE as f32) as usize..(b * RATE as f32) as usize]);
        println!("0-20 ms {:.4}, 0.1-0.4 s {:.3}, 1.2-1.5 s {:.3}, 2.2-2.4 s {:.3}, last 20 ms {:.5}", part(0.0, 0.02), part(0.1, 0.4), part(1.2, 1.5), part(2.2, 2.4), part(2.58, 2.6));
        assert!(part(0.0, 0.02) < 0.02 && part(0.1, 0.4) > part(1.2, 1.5) && part(1.2, 1.5) > part(2.2, 2.4) && part(2.58, 2.6) < 0.002);
        // stereo, no constant in it, and no jump between two samples
        assert!(l.iter().zip(&r).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max) > 0.02);
        assert!((l.iter().sum::<f32>() / l.len() as f32).abs() < 0.002);
        assert!(l.windows(2).all(|w| (w[1] - w[0]).abs() < 0.05));
        // the notes are there, and nothing between them
        let tone = |f: f32| {
            let k = std::f32::consts::TAU * f / RATE as f32;
            let (a, b) = l.iter().take(RATE).enumerate().fold((0f32, 0f32), |(a, b), (i, x)| (a + x * (k * i as f32).cos(), b + x * (k * i as f32).sin()));
            (a * a + b * b).sqrt() / RATE as f32 * 2.0
        };
        let notes = [73.42, 110.0, 185.0, 277.18, 329.63, 440.0].map(tone);
        println!("notes {notes:.3?}, between them {:.4} {:.4}", tone(92.0), tone(233.0));
        assert!(notes.iter().all(|n| *n > 5.0 * tone(233.0).max(tone(92.0)).min(0.004)));
    }

    /// The cover with real windows, on a desktop nobody sees.
    fn on_hidden_desktop(name: &'static str, f: impl FnOnce() + Send + 'static) {
        use windows::Win32::System::StationsAndDesktops::*;
        let n = crate::util::WStr::new(name);
        let desk = unsafe { CreateDesktopW(n.pcwstr(), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None).unwrap() }.0 as isize;
        std::thread::spawn(move || unsafe {
            SetThreadDesktop(HDESK(desk as *mut _)).unwrap();
            f();
        })
        .join()
        .unwrap();
        unsafe {
            let _ = CloseDesktop(HDESK(desk as *mut _));
        }
    }

    #[test]
    fn boot_cover_with_real_windows() {
        on_hidden_desktop("MacDesktopBootUnit", || unsafe {
            OWN_COUNT.store(true, Relaxed);
            super::super::register_class();
            let block = Block { progress: AtomicU32::new(0), done: AtomicU32::new(0), state: AtomicU32::new(0) };
            let app = CreateEventW(None, true, false, None).unwrap();
            let real = super::super::monitors();
            let one = |x: i32, w: i32, h: i32, primary: bool| super::super::Mon { rc: RECT { left: x, top: 0, right: x + w, bottom: h }, work: RECT::default(), primary, scale: 1.0 };
            // somebody else's window, there before, and one that comes up later on top
            let class = w!("MacDesktopUI");
            let make = |x: i32| CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, w!("another program"), WS_POPUP | WS_VISIBLE, x, 40, 300, 200, None, None, None, None).unwrap();
            let before = make(10);
            let under = |a: HWND, b: HWND| {
                // is a below b?
                let mut h = GetTopWindow(None).unwrap_or_default();
                while !h.is_invalid() && h != a && h != b {
                    h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
                }
                h == b
            };
            let rect = |h: HWND| {
                let mut r = RECT::default();
                let _ = GetWindowRect(h, &mut r);
                (r.left, r.top, r.right, r.bottom)
            };
            let (step, later, came) = (Cell::new(0), RefCell::new(HWND::default()), Cell::new(0.0));
            let seen = RefCell::new(vec![]);
            let mut probe = |w: &Windows, s: &Show| {
                let n = step.get();
                if n == 0 && s.t > 0.2 {
                    // every display is black, on top, nothing of it has the focus
                    assert_eq!(w.black.len(), real.len());
                    for (h, m) in w.black.iter().zip(&real) {
                        assert_eq!(rect(*h), (m.rc.left, m.rc.top, m.rc.right, m.rc.bottom));
                        assert!(IsWindowVisible(*h).as_bool() && under(before, *h) && under(*h, w.star));
                    }
                    assert!(!w.black.contains(&GetForegroundWindow()) && GetForegroundWindow() != w.star);
                    assert!(!w.covered());
                    *later.borrow_mut() = make(20);
                    assert!(w.covered());
                    came.set(s.t);
                    step.set(1);
                } else if n == 1 && !w.covered() {
                    seen.borrow_mut().push(format!("back on top after {:.0} ms", (s.t - came.get()) * 1000.0));
                    assert!(w.black.iter().all(|b| under(*later.borrow(), *b)));
                    // a third display is switched on, then only one is left, and it is larger
                    FAKE.with(|f| *f.borrow_mut() = Some(vec![one(0, 1000, 600, true), one(1000, 800, 600, false), one(-900, 900, 700, false)]));
                    let _ = SendMessageW(w.star, WM_DISPLAYCHANGE, None, None);
                    step.set(2);
                } else if n == 2 && w.black.len() == 3 {
                    assert_eq!(rect(w.black[2]), (-900, 0, 0, 700));
                    assert_eq!(rect(w.star), (280, 61, 720, 581)); // in the middle of the main one
                    FAKE.with(|f| *f.borrow_mut() = Some(vec![one(0, 1400, 900, true)]));
                    let _ = SendMessageW(w.star, WM_DISPLAYCHANGE, None, None);
                    step.set(3);
                } else if n == 3 && w.black.len() == 1 {
                    assert_eq!(rect(w.black[0]), (0, 0, 1400, 900));
                    // a click in the first two seconds is taken and does nothing
                    let _ = SendMessageW(w.black[0], WM_LBUTTONDOWN, None, None);
                    step.set(4);
                } else if n == 4 && s.t > 2.1 {
                    assert_eq!(s.phase, Phase::Run);
                    assert_eq!(SendMessageW(w.black[0], WM_MOUSEACTIVATE, None, None).0, MA_NOACTIVATE as isize);
                    let _ = SendMessageW(w.black[0], WM_LBUTTONDOWN, None, None);
                    came.set(s.t);
                    step.set(5);
                }
            };
            let t = std::time::Instant::now();
            run(app, &block, LIMITS, None, &mut probe);
            assert_eq!(step.get(), 5);
            assert_eq!(block.state.load(SeqCst), 2);
            println!("{:?}; clicked at {:.2} s, over at {:.2} s", seen.borrow(), came.get(), t.elapsed().as_secs_f32());
            assert!(t.elapsed().as_secs_f64() - came.get() < 1.2);
            FAKE.with(|f| *f.borrow_mut() = None);

            // the app is ready early: the usual course, and the desktop can be used half way through the fade
            let block = Block { progress: AtomicU32::new(0f32.to_bits()), done: AtomicU32::new(1), state: AtomicU32::new(0) };
            let (alphas, through, drawn) = (RefCell::new(vec![]), Cell::new(false), Cell::new(0.0));
            let t = std::time::Instant::now();
            run(app, &block, LIMITS, None, &mut |w, s| {
                if s.star >= 0.0 && drawn.get() == 0.0 {
                    drawn.set(s.t);
                }
                if s.phase == Phase::Fade {
                    alphas.borrow_mut().push(w.alpha);
                    through.set(GetWindowLongPtrW(w.black[0], GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0);
                }
            });
            let a = alphas.borrow();
            println!("star after {:.2} s, over after {:.2} s, the fade in {} steps", drawn.get(), t.elapsed().as_secs_f32(), a.len());
            assert!(drawn.get() > 0.0 && a.len() > 15 && a.windows(2).all(|w| w[1] <= w[0]) && through.get());

            // the app dies
            let block = Block { progress: AtomicU32::new(0), done: AtomicU32::new(0), state: AtomicU32::new(0) };
            let t = std::time::Instant::now();
            run(app, &block, LIMITS, None, &mut |_, s| {
                if s.t > 0.6 {
                    let _ = SetEvent(app);
                }
            });
            println!("the app died at 0.6 s: over at {:.2} s", t.elapsed().as_secs_f32());
            assert!(t.elapsed().as_secs_f32() < 2.0);
            for h in [before, *later.borrow()] {
                let _ = DestroyWindow(h);
            }
        });
    }
}
