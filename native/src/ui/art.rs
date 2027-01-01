// The shell's own icons (Finder, Launchpad, Trash, ...), and how an icon is drawn with depth:
// a shadow of its own shape, a lean toward the pointer, a light that goes with it.
// The icons are renders of 3D models: how they are made is in the second half of this file.
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};

use windows::core::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows_numerics::{Matrix3x2, Matrix4x4, Vector2};

use crate::gfx::{Gpu, Image, Paint, C, R};
use crate::util::approach;
use crate::wall::gpu::{Tex, G};

// ------------------------------------------------------------------ the icons
/// assets/icons/<key>.png, each loaded when it is first drawn.
#[derive(Default)]
pub struct Art {
    map: HashMap<String, Option<Image>>,
}
impl Art {
    pub fn new() -> Self {
        Art::default()
    }
    /// None for a key without a picture (remembered, so it costs nothing to ask again).
    pub fn get(&mut self, gpu: &Gpu, key: &str) -> Option<&Image> {
        if !self.map.contains_key(key) {
            // keys can come from the settings file: a name, never a path
            let ok = !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric());
            let img = if ok { gpu.load_image(&crate::gfx::asset("icons").join(format!("{key}.png")), 256) } else { None };
            self.map.insert(key.to_string(), img);
        }
        self.map.get(key).and_then(|i| i.as_ref())
    }
    /// Frees the pictures; they load again when they are asked for.
    pub fn clear(&mut self) {
        self.map.clear();
    }
}

// ------------------------------------------------------------------ depth
/// How an icon is seen right now.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    /// where the pointer is, from the icon's middle: -1..1 (None = not on this icon)
    pub hover: Option<(f32, f32)>,
    /// 0 .. 1 pressed down
    pub press: f32,
    /// 0 at rest .. 1 magnified
    pub lift: f32,
    /// on a dark surface
    pub dark: bool,
}

/// Where the pointer is in an icon, the way `Look::hover` wants it.
pub fn pointer_in(r: R, x: f32, y: f32) -> (f32, f32) {
    (((x - r.cx()) / (r.w / 2.0).max(1.0)).clamp(-1.0, 1.0), ((y - r.cy()) / (r.h / 2.0).max(1.0)).clamp(-1.0, 1.0))
}

/// Eases `Look::hover`: an icon leans over when the pointer comes and stands up again when it
/// leaves, instead of snapping. One per window: `begin` once per paint, `at` for each icon,
/// and paint again while `moving` says so.
#[derive(Default)]
pub struct Lean {
    list: Vec<(String, f32, f32)>,
    dt: f32,
    moving: bool,
}
impl Lean {
    pub fn begin(&mut self, dt: f32) {
        self.dt = dt.clamp(0.0, 0.1);
        self.moving = false;
    }
    /// `to`: the pointer in this icon (pointer_in), None when it is somewhere else.
    pub fn at(&mut self, key: &str, to: Option<(f32, f32)>) -> Option<(f32, f32)> {
        let i = match self.list.iter().position(|l| l.0 == key) {
            Some(i) => i,
            None => {
                to?;
                self.list.push((key.to_string(), 0.0, 0.0));
                self.list.len() - 1
            }
        };
        let (x, y) = to.unwrap_or((0.0, 0.0));
        let l = &mut self.list[i];
        l.1 = approach(l.1, x, 16.0, self.dt);
        l.2 = approach(l.2, y, 16.0, self.dt);
        if (l.1 - x).abs() + (l.2 - y).abs() < 0.006 {
            (l.1, l.2) = (x, y);
            if to.is_none() {
                self.list.swap_remove(i);
                return None;
            }
        } else {
            self.moving = true;
        }
        Some((l.1, l.2))
    }
    pub fn moving(&self) -> bool {
        self.moving
    }
}

/// The shadow sheet: SLOTS icons, each with two blurred silhouettes side by side, one close
/// under the icon and a wide soft one. Only alpha, so all of it takes one megabyte.
const CELL: f32 = 64.0;
const COLS: usize = 8;
const SLOTS: usize = 128;
/// the icon's box in its cell; the rest is room for the blur
const BOX: f32 = 42.0;
const BLUR: [f32; 2] = [0.9, 3.0];
/// The picture under the pointer with its light on it, px (at most; it is made at twice the
/// size it is seen at).
const FACE: f32 = 256.0;
/// How far an icon leans (radians) with the pointer at its edge.
const LEAN: f32 = 0.15;

struct Depth {
    dc: ID2D1DeviceContext,
    sheet: ID2D1Bitmap1,
    /// one cell to blur in
    half: ID2D1Bitmap1,
    /// whose silhouettes a slot holds, and when they were last used
    slots: Vec<Option<(ID2D1Bitmap1, u64)>>,
    swept: u64,
    face: ID2D1Bitmap1,
    face_at: u64,
    /// a round soft spot, only alpha
    spot: ID2D1Bitmap1,
    light: ID2D1RadialGradientBrush,
    shade: ID2D1RadialGradientBrush,
    black: ID2D1SolidColorBrush,
}

/// Whose device it was made on, and what was made (None: it did not work, icons stay flat).
type Kept = (*mut std::ffi::c_void, Option<Depth>);
thread_local! {
    // never dropped when the thread ends: by then Direct2D may be gone already
    static DEPTH: RefCell<ManuallyDrop<Kept>> = const { RefCell::new(ManuallyDrop::new((std::ptr::null_mut(), None))) };
}

/// Lets go of all that draw_icon keeps, about 5 MB; the next icon makes it again. (Pictures that
/// are gone and a new Gpu are noticed without this.)
pub fn release() {
    DEPTH.with(|d| {
        if let Ok(mut d) = d.try_borrow_mut() {
            **d = (std::ptr::null_mut(), None);
        }
    });
}

/// How many hold on to this picture.
fn holders(b: &ID2D1Bitmap1) -> u32 {
    let b = ManuallyDrop::new(b.clone());
    let u: &IUnknown = (&*b).into();
    // SAFETY: gives back the reference that clone() took
    unsafe { (u.vtable().Release)(u.as_raw()) }
}

impl Depth {
    unsafe fn new(gpu: &Gpu) -> Result<Depth> {
        let dc = gpu.dc.GetDevice()?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
        let bmp = |w: f32, h: f32, f: DXGI_FORMAT| {
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: f, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                colorContext: ManuallyDrop::new(None),
            };
            dc.CreateBitmap(D2D_SIZE_U { width: w as u32, height: h as u32 }, None, 0, &props)
        };
        let (w, h) = (CELL * 2.0 * COLS as f32, CELL * (SLOTS / COLS) as f32);
        let sheet = bmp(w, h, DXGI_FORMAT_A8_UNORM)?;
        let stop = |at: f32, v: f32, a: f32| D2D1_GRADIENT_STOP { position: at, color: D2D1_COLOR_F { r: v, g: v, b: v, a } };
        let radial = |stops: &[D2D1_GRADIENT_STOP]| -> Result<ID2D1RadialGradientBrush> {
            let rt: &ID2D1RenderTarget = &dc;
            let c = rt.CreateGradientStopCollection(stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            rt.CreateRadialGradientBrush(&D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: Vector2 { X: 0.0, Y: 0.0 }, gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 }, radiusX: 1.0, radiusY: 1.0 }, None, &c)
        };
        let light = radial(&[stop(0.0, 1.0, 1.0), stop(0.25, 1.0, 0.78), stop(0.5, 1.0, 0.40), stop(0.75, 1.0, 0.11), stop(1.0, 1.0, 0.0)])?;
        let spot = bmp(CELL, CELL, DXGI_FORMAT_A8_UNORM)?;
        light.SetCenter(Vector2 { X: CELL / 2.0, Y: CELL / 2.0 });
        light.SetRadiusX(CELL / 2.0);
        light.SetRadiusY(CELL / 2.0);
        dc.SetTarget(&spot);
        dc.BeginDraw();
        dc.Clear(None);
        dc.FillRectangle(&rect(R::new(0.0, 0.0, CELL, CELL)), &light);
        dc.EndDraw(None, None)?;
        dc.SetTarget(None);
        Ok(Depth {
            sheet,
            half: bmp(CELL, CELL, DXGI_FORMAT_A8_UNORM)?,
            slots: vec![],
            swept: 0,
            face: bmp(FACE, FACE, DXGI_FORMAT_B8G8R8A8_UNORM)?,
            face_at: u64::MAX,
            spot,
            light,
            shade: radial(&[stop(0.0, 0.0, 0.0), stop(0.4, 0.0, 0.0), stop(0.7, 0.0, 0.45), stop(1.0, 0.0, 1.0)])?,
            black: dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }, None)?,
            dc,
        })
    }

    /// Slots of pictures that nobody but us holds any more.
    fn sweep(&mut self) {
        for s in self.slots.iter_mut() {
            if s.as_ref().is_some_and(|s| holders(&s.0) <= 1) {
                *s = None;
            }
        }
    }

    /// The slot with this picture's silhouettes, made if there is none yet.
    unsafe fn slot(&mut self, img: &Image, frame: u64) -> Option<usize> {
        if let Some(i) = self.slots.iter().position(|s| s.as_ref().is_some_and(|s| s.0.as_raw() == img.bmp.as_raw())) {
            self.slots[i].as_mut()?.1 = frame;
            return Some(i);
        }
        self.sweep();
        let i = match self.slots.iter().position(|s| s.is_none()) {
            Some(i) => i,
            None if self.slots.len() < SLOTS => {
                self.slots.push(None);
                self.slots.len() - 1
            }
            // the one not drawn for the longest time, but nothing of this frame: it is still
            // waiting to be drawn
            None => self.slots.iter().enumerate().filter_map(|(i, s)| s.as_ref().map(|s| (s.1, i))).filter(|s| s.0 != frame).min()?.1,
        };
        self.slots[i] = None;
        let dc = &self.dc;
        let k = BOX / img.w.max(img.h).max(1) as f32;
        let (w, h) = (img.w as f32, img.h as f32);
        let own = R::new((CELL - w * k) / 2.0, (CELL - h * k) / 2.0, w * k, h * k);
        // blurred across, then down: copies of the silhouette, shifted and weighted. Direct2D has
        // a blur of its own, but that brings some megabytes of effect machinery with it.
        let copies = |mask: &ID2D1Bitmap1, src: Option<R>, at: R, (dx, dy): (f32, f32)| {
            let weight = |j: i32| (-(j as f32 * 0.5).powi(2) / 2.0).exp();
            let all: f32 = (-5..=5).map(weight).sum();
            let src = src.map(rect);
            for j in -5..=5 {
                self.black.SetOpacity(weight(j) / all);
                dc.FillOpacityMask(mask, &self.black, Some(&rect(at.off(dx * j as f32, dy * j as f32))), src.as_ref().map(|r| r as *const _));
            }
        };
        dc.BeginDraw();
        dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED); // what FillOpacityMask asks for
        dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_ADD);
        for (n, blur) in BLUR.iter().enumerate() {
            let c = cell(i, n);
            dc.SetTarget(&self.half);
            dc.Clear(None);
            copies(&img.bmp, Some(R::new(0.0, 0.0, w, h)), own, (blur * 0.5, 0.0));
            dc.SetTarget(&self.sheet);
            dc.PushAxisAlignedClip(&rect(c), D2D1_ANTIALIAS_MODE_ALIASED);
            dc.Clear(None);
            copies(&self.half, None, c, (0.0, blur * 0.5));
            dc.PopAxisAlignedClip();
        }
        dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
        let ok = dc.EndDraw(None, None).is_ok();
        dc.SetTarget(None);
        if !ok {
            return None;
        }
        self.slots[i] = Some((img.bmp.clone(), frame));
        Some(i)
    }

    /// The picture with the light at (hx, hy) on it and darkened by `press`, both through the
    /// picture's own alpha; it takes the first (w, h) pixels of `face`.
    unsafe fn light(&mut self, gpu: &Gpu, img: &Image, (w, h): (f32, f32), (hx, hy): (f32, f32), turn: f32, press: f32) -> Option<()> {
        if self.face_at == gpu.frame.get() {
            // a second one in this frame: the first has to be on its surface before it goes
            let _ = gpu.dc.Flush(None, None);
        }
        self.face_at = gpu.frame.get();
        let dc = &self.dc;
        let (all, src) = (rect(R::new(0.0, 0.0, w, h)), rect(R::new(0.0, 0.0, img.w as f32, img.h as f32)));
        dc.SetTarget(&self.face);
        dc.BeginDraw();
        dc.Clear(None);
        // what FillOpacityMask asks for
        dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
        dc.DrawBitmap(&img.bmp, Some(&all), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
        if turn > 0.002 {
            let at = Vector2 { X: (0.5 + hx * 0.42) * w, Y: (0.5 + hy * 0.42) * h };
            let fill = |b: &ID2D1RadialGradientBrush, r: f32, a: f32| {
                b.SetCenter(at);
                b.SetRadiusX(r * w);
                b.SetRadiusY(r * h);
                b.SetOpacity(a * turn);
                dc.FillOpacityMask(&img.bmp, b, Some(&all), Some(&src));
            };
            fill(&self.shade, 1.45, 0.28);
            // light makes the colours that are there brighter: the picture once more on top of
            // itself, through a soft spot; and only then a little white
            let brush = D2D1_BRUSH_PROPERTIES { opacity: 0.24 * turn, transform: Matrix3x2 { M11: w / img.w as f32, M12: 0.0, M21: 0.0, M22: h / img.h as f32, M31: 0.0, M32: 0.0 } };
            let how = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR };
            if let Ok(own) = dc.CreateBitmapBrush(&img.bmp, Some(&how), Some(&brush)) {
                dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_ADD);
                dc.FillOpacityMask(&self.spot, &own, Some(&rect(R::new(at.X - w, at.Y - h, w * 2.0, h * 2.0))), None);
                dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
            }
            fill(&self.light, 0.66, 0.24);
        }
        if press > 0.0 {
            self.black.SetOpacity(0.36 * press);
            dc.FillOpacityMask(&img.bmp, &self.black, Some(&all), Some(&src));
        }
        let ok = dc.EndDraw(None, None).is_ok();
        dc.SetTarget(None);
        ok.then_some(())
    }
}

fn rect(r: R) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.r(), bottom: r.b() }
}

/// Cell `n` of slot `i` on the shadow sheet.
fn cell(i: usize, n: usize) -> R {
    R::new(((i % COLS) * 2 + n) as f32 * CELL, (i / COLS) as f32 * CELL, CELL, CELL)
}

/// `r` turned in space around its middle, for row vectors: `rx` tips its top away, `ry` turns its
/// right side away; the eye is three times its size in front of it.
fn lean(r: R, rx: f32, ry: f32) -> Matrix4x4 {
    let (cx, cy) = (r.cx(), r.cy());
    let d = r.w.max(r.h).max(1.0) * 3.0;
    let ((sx, kx), (sy, ky)) = (rx.sin_cos(), ry.sin_cos());
    // (x, y) from the middle goes to (x ky, y kx + x sx sy) and by z = y sx - x sy kx away from
    // the eye, which makes it smaller by w = 1 + z / d
    let (wx, wy) = (sy * kx / d, -sx / d);
    let (xx, xy, yy) = (ky, sx * sy, kx);
    let w = 1.0 - cx * wx - cy * wy;
    Matrix4x4 {
        M11: xx + cx * wx,
        M12: xy + cy * wx,
        M14: wx,
        M21: cx * wy,
        M22: yy + cy * wy,
        M24: wy,
        M33: 1.0,
        M41: cx * w - cx * xx,
        M42: cy * w - cx * xy - cy * yy,
        M44: w,
        ..Default::default()
    }
}

/// `r` on whole pixels of the target.
fn on_grid(p: &Paint, r: R) -> R {
    let mut m = Matrix3x2::default();
    unsafe { p.gpu.dc.GetTransform(&mut m) };
    let (kx, ky) = (m.M11 * p.s, m.M22 * p.s);
    if m.M12 != 0.0 || m.M21 != 0.0 || kx <= 0.0 || ky <= 0.0 {
        return r;
    }
    let (ox, oy) = (m.M31 * p.s, m.M32 * p.s);
    R::new(((r.x * kx + ox).round() - ox) / kx, ((r.y * ky + oy).round() - oy) / ky, (r.w * kx).round().max(1.0) / kx, (r.h * ky).round().max(1.0) / ky)
}

/// An icon with its shadow, instead of Paint::image(). `r` is the whole picture (the squircle of
/// an app takes 92 % of it), Paint::alpha fades it like everything else.
pub fn draw_icon(p: &mut Paint, img: &Image, r: R, look: &Look) {
    let (lift, press) = (look.lift.clamp(0.0, 1.0), look.press.clamp(0.0, 1.0));
    let (hx, hy) = look.hover.map_or((0.0, 0.0), |h| (h.0.clamp(-1.0, 1.0), h.1.clamp(-1.0, 1.0)));
    let turn = hx.hypot(hy).min(1.0);
    // on whole pixels while it rests; let go softly when it starts to grow
    let g = on_grid(p, r);
    let k = (1.0 - lift * 8.0).max(0.0);
    let r = R::new(r.x + (g.x - r.x) * k, r.y + (g.y - r.y) * k, r.w + (g.w - r.w) * k, r.h + (g.h - r.h) * k);
    let gpu = p.gpu;
    let frame = gpu.frame.get();
    let done = DEPTH.with(|d| unsafe {
        let mut d = d.try_borrow_mut().ok()?;
        if d.0 != gpu.device.as_raw() {
            let made = Depth::new(gpu);
            if let Err(e) = &made {
                crate::log!("[art] no depth: {e}");
            }
            **d = (gpu.device.as_raw(), made.ok());
        }
        let d = d.1.as_mut()?;
        if frame.wrapping_sub(d.swept) > 300 {
            d.swept = frame;
            d.sweep();
        }
        if let Some(i) = d.slot(img, frame) {
            // pressed, it goes down on its shadow
            let up = lift * (1.0 - press * 0.6);
            let a = p.alpha * (if look.dark { 1.3 } else { 1.0 });
            let room = (CELL / BOX - 1.0) / 2.0;
            let mode = gpu.dc.GetAntialiasMode();
            gpu.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED); // what FillOpacityMask asks for
            for (n, a, dy, grow) in [(1, (0.20 + 0.16 * up) * a, 0.045 + 0.075 * up, 0.05 * up), (0, (0.30 - 0.12 * up) * a, 0.014 + 0.018 * up, 0.0)] {
                let (mx, my) = (r.w * (room + grow), r.h * (room + grow));
                let to = R::new(r.x - mx - hx * r.w * 0.03, r.y - my + (dy - hy * 0.015) * r.h, r.w + mx * 2.0, r.h + my * 2.0);
                d.black.SetOpacity(a.min(1.0));
                gpu.dc.FillOpacityMask(&d.sheet, &d.black, Some(&rect(to)), Some(&rect(cell(i, n))));
            }
            gpu.dc.SetAntialiasMode(mode);
        }
        if turn <= 0.002 && press <= 0.0 {
            return None;
        }
        let to = r.inset2(r.w * 0.03 * press, r.h * 0.03 * press);
        let size = ((to.w * p.s * 2.0).round().clamp(1.0, FACE), (to.h * p.s * 2.0).round().clamp(1.0, FACE));
        d.light(gpu, img, size, (hx, hy), turn, press)?;
        // (a perspective does not go with HIGH_QUALITY_CUBIC: Direct2D gives up on all that follows)
        gpu.dc.DrawBitmap(&d.face, Some(&rect(to)), p.alpha, D2D1_INTERPOLATION_MODE_LINEAR, Some(&rect(R::new(0.0, 0.0, size.0, size.1))), Some(&lean(to, -hy * LEAN, hx * LEAN)));
        Some(())
    });
    if done.is_none() {
        p.image(img, r, 1.0);
    }
}

// ------------------------------------------------------------------ preview
/// Hills of colour, the kind of wallpaper that glass and shadows have to get along with (BGRA).
fn wallpaper(w: usize, h: usize) -> Vec<u8> {
    let bands = [("#2b1a5e", 0.0, 0.0), ("#5b2a9a", 0.22, 0.4), ("#b8358f", 0.38, 1.9), ("#f0603f", 0.55, 3.1), ("#ffb347", 0.70, 4.4), ("#2f9fb8", 0.82, 5.6)];
    let mut px = vec![255u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let mut c = C::hex(bands[0].0);
            for (col, at, ph) in &bands[1..] {
                let edge = at + 0.07 * (u * 5.0 + ph).sin() + 0.03 * (u * 11.0 + ph * 2.0).sin();
                let t = ((v - edge) / 0.05).clamp(0.0, 1.0);
                c = c.mix(C::hex(col).mix(C::white(1.0), (0.25 - (v - edge)).max(0.0) * 0.5), t * t * (3.0 - 2.0 * t));
            }
            for (i, v) in [c.b, c.g, c.r].iter().enumerate() {
                px[(y * w + x) * 4 + i] = (v.clamp(0.0, 1.0) * 255.0) as u8;
            }
        }
    }
    px
}

/// Icons of apps installed here, made the way the icon thread makes them.
fn some_apps(gpu: &Gpu, n: usize) -> Vec<Image> {
    let all = crate::sys::apps::read_index();
    let known = ["chrome", "steam", "discord", "spotify", "whatsapp", "telegram", "visual studio code", "obs", "blender", "firefox", "vlc", "word", "excel", "edge"];
    let mut src: Vec<&str> = known.iter().filter_map(|k| all.iter().find(|a| a.name.to_lowercase().contains(k)).map(|a| a.icon_src.as_str())).collect();
    for a in &all {
        if !src.contains(&a.icon_src.as_str()) {
            src.push(&a.icon_src);
        }
    }
    let size = crate::sys::relief::N as u32;
    src.iter().filter_map(|s| gpu.image_from_pixels(size, size, &unsafe { crate::sys::icons::Raw::of(s) }?.finish()?)).take(n).collect()
}

/// A shelf the way the Dock lays it out, with the pointer at `px` (None = nowhere near).
fn shelf(p: &mut Paint, icons: &[&Image], bottom: f32, ptr: Option<(f32, f32)>, press: f32, dark: bool) {
    let (s, gap, pad) = (52.0, 2.0, 6.0);
    let left = (p.w - icons.len() as f32 * (s + gap) + gap) / 2.0;
    let sizes: Vec<f32> = (0..icons.len())
        .map(|i| {
            let d = ptr.map_or(9.0, |m| (m.0 - (left + i as f32 * (s + gap) + s / 2.0)).abs() / (s * 3.1));
            s * if d < 1.0 { 1.0 + 0.75 * ((std::f32::consts::PI * d).cos() + 1.0) / 2.0 } else { 1.0 }
        })
        .collect();
    let all = sizes.iter().sum::<f32>() + gap * (icons.len() - 1) as f32 + pad * 2.0;
    // the icon under the pointer stays there while the row grows
    let shift = ptr.map_or(0.0, |m| {
        let u = m.0 - left;
        let i = ((u / (s + gap)) as usize).min(icons.len() - 1);
        let under = sizes[..i].iter().map(|z| z + gap).sum::<f32>() + ((u - i as f32 * (s + gap)) / s).clamp(0.0, 1.0) * sizes[i];
        u - under + (all - pad * 2.0 - icons.len() as f32 * (s + gap) + gap) / 2.0
    });
    let bg = R::new((p.w - all) / 2.0 + shift, bottom - s - 16.0, all, s + 16.0);
    p.dark = dark;
    p.glass(bg, &crate::gfx::Glass { radius: 24.0, disp: 38.0, tint: if dark { C::rgba(24, 24, 28, 0.16) } else { C::white(0.1) }, shadow: 0.26, shadow_blur: 17.0, shadow_y: 12.0, pointer: ptr, ..crate::gfx::Glass::new(24.0) });
    let mut x = bg.x + pad;
    for (img, z) in icons.iter().zip(&sizes) {
        let r = R::new(x, bg.b() - 7.0 - z, *z, *z);
        let over = ptr.filter(|m| m.0 >= r.x - gap / 2.0 && m.0 < r.r() + gap / 2.0);
        draw_icon(p, img, r, &Look { hover: over.map(|m| pointer_in(r, m.0, m.1)), press: if over.is_some() { press } else { 0.0 }, lift: (z / s - 1.0) / 0.75, dark });
        x += z + gap;
    }
}

const ALL: [&str; 24] = ["finder", "launchpad", "bagley", "compass", "mail", "calendar", "notes", "photos", "music", "weather", "clock", "store", "calculator", "terminal", "settings", "game", "headphones", "airpods", "lock", "generic", "folder", "downloads", "trash", "trashFull"];

fn preview(out: &Path) {
    let _ = std::fs::create_dir_all(out);
    let Ok(gpu) = Gpu::new() else { return };
    let mut art = Art::new();
    for k in ALL {
        if art.get(&gpu, k).is_none() {
            crate::log!("[art] no picture for {k}");
        }
    }
    let own: Vec<&Image> = ALL.iter().filter_map(|k| art.map.get(*k)?.as_ref()).collect();
    let apps = some_apps(&gpu, 28);
    let paper = wallpaper(480, 270);
    let Some(wall) = gpu.image_from_pixels(480, 270, &paper) else { return };
    let save = |name: &str, w: u32, h: u32, dark: bool, f: &mut dyn FnMut(&mut Paint)| {
        gpu.set_backdrop(480, 270, &paper, (0.0, 0.0), (w as f32, h as f32));
        let Ok(off) = gpu.offscreen(w, h) else { return };
        for _ in 0..2 {
            // (the glass asks for its backdrop once and has it the second time)
            gpu.paint(&off.rt, w, h, (0.0, 0.0), 1.0, dark, &mut |p| {
                p.image(&wall, R::new(0.0, 0.0, w as f32, h as f32), 1.0);
                f(p);
            });
            gpu.end_frame();
        }
        let _ = crate::gfx::save_png(&gpu.wic, &out.join(format!("{name}.png")), w, h, &off.read(&gpu), true);
    };
    // the Dock: at rest, the pointer on an icon, pressed; light and dark
    let row: Vec<&Image> = own[..16].iter().copied().chain(apps.iter().take(8)).chain(own[20..].iter().copied()).collect();
    save("dock", 1720, 1000, false, &mut |p| {
        shelf(p, &row, 110.0, None, 0.0, false);
        shelf(p, &row, 270.0, Some((330.0, 240.0)), 0.0, false);
        shelf(p, &row, 430.0, Some((1100.0, 362.0)), 0.0, false);
        shelf(p, &row, 590.0, Some((1572.0, 560.0)), 0.0, false);
        shelf(p, &row, 720.0, None, 0.0, true);
        shelf(p, &row, 860.0, Some((840.0, 836.0)), 0.0, true);
        shelf(p, &row, 985.0, Some((250.0, 950.0)), 1.0, true);
    });
    // one icon and the pointer all over it
    let few: Vec<&Image> = ["bagley", "notes", "settings", "trashFull"].iter().filter_map(|k| art.map.get(*k)?.as_ref()).chain(apps.iter().take(3)).collect();
    save("lean", 1720, 1130, false, &mut |p| {
        for (j, img) in few.iter().enumerate() {
            for (i, at) in [None, Some((0.0, 0.0)), Some((-1.0, -1.0)), Some((0.0, -1.0)), Some((1.0, -1.0)), Some((1.0, 0.0)), Some((1.0, 1.0)), Some((0.0, 1.0)), Some((-1.0, 0.0)), None].iter().enumerate() {
                let r = R::new(30.0 + i as f32 * 168.0, 20.0 + j as f32 * 158.0, 128.0, 128.0);
                draw_icon(p, img, r, &Look { hover: *at, press: if i == 9 { 1.0 } else { 0.0 }, lift: if i == 0 { 0.0 } else { 1.0 }, dark: false });
            }
        }
    });
    // Launchpad
    save("launchpad", 1720, 900, true, &mut |p| {
        p.glass(R::new(0.0, 0.0, p.w, p.h), &crate::gfx::Glass { radius: 0.5, band: 1.0, disp: 0.0, frost: 1.0, tint: C::rgba(10, 10, 14, 0.42), rim: 0.0, ..crate::gfx::Glass::new(0.5) });
        for (i, img) in own.iter().copied().chain(&apps).enumerate().take(50) {
            let r = R::new(60.0 + (i % 10) as f32 * 162.0, 40.0 + (i / 10) as f32 * 172.0, 96.0, 96.0);
            let look = match i {
                13 => Look { hover: Some((0.7, 0.6)), dark: true, ..Default::default() },
                27 => Look { hover: Some((-0.6, -0.7)), press: 1.0, dark: true, ..Default::default() },
                _ => Look { dark: true, ..Default::default() },
            };
            draw_icon(p, img, r, &look);
        }
    });
}

/// What it costs: a Dock of 30 and a page of 35, CPU and GPU, against the plain image().
fn bench() {
    let Ok(gpu) = Gpu::new() else { return };
    let mut art = Art::new();
    for k in ALL {
        art.get(&gpu, k);
    }
    let own: Vec<&Image> = ALL.iter().filter_map(|k| art.map.get(*k)?.as_ref()).collect();
    let icons: Vec<&Image> = own.iter().copied().cycle().take(35).collect();
    let Ok(off) = gpu.offscreen(1920, 700) else { return };
    let mb = || crate::selftest::mem_mb().0;
    let before = mb();
    type Row<'a> = (&'a str, &'a dyn Fn(&mut Paint));
    let dock = |p: &mut Paint, f: &dyn Fn(&mut Paint, &Image, R, usize)| {
        for (i, img) in icons.iter().take(30).enumerate() {
            f(p, img, R::new(20.0 + i as f32 * 54.0, 100.0, 52.0, 52.0), i);
        }
    };
    let page = |p: &mut Paint, f: &dyn Fn(&mut Paint, &Image, R)| {
        for (i, img) in icons.iter().enumerate() {
            f(p, img, R::new(20.0 + (i % 7) as f32 * 200.0, 10.0 + (i / 7) as f32 * 130.0, 112.0, 112.0));
        }
    };
    let rest = Look::default();
    let rows: [Row; 7] = [
        ("nothing", &|_| ()),
        ("dock, image() and two squircles", &|p| dock(p, &|p, img, r, _| {
            p.squircle(r.inset(2.0).off(0.0, 1.5), C::black(0.1));
            p.squircle(r.inset(1.0).off(0.0, 2.5), C::black(0.05));
            p.image(img, r, 1.0);
        })),
        ("dock, at rest", &|p| dock(p, &|p, img, r, _| draw_icon(p, img, r, &rest))),
        ("dock, magnified, one leaning", &|p| dock(p, &|p, img, r, i| draw_icon(p, img, if (6..13).contains(&i) { r.inset(-12.3) } else { r }, &Look { lift: if (6..13).contains(&i) { 0.7 } else { 0.0 }, hover: (i == 9).then_some((0.4, -0.3)), ..rest }))),
        ("page, image() and a squircle", &|p| page(p, &|p, img, r| {
            p.squircle(r.inset(4.0).off(0.0, 2.0), C::black(0.12));
            p.image(img, r, 1.0);
        })),
        ("page, at rest", &|p| page(p, &|p, img, r| draw_icon(p, img, r, &rest))),
        ("page, all leaning", &|p| page(p, &|p, img, r| draw_icon(p, img, r, &Look { hover: Some((0.4, -0.3)), ..rest }))),
    ];
    for (name, f) in rows {
        let (mut cpu, mut busy, mut first) = (vec![], vec![], 0.0);
        for i in 0..130 {
            let t = std::time::Instant::now();
            let mut spent = 0.0;
            let ms = unsafe {
                timed(&gpu.device, &gpu.ctx, &mut || {
                    gpu.paint(&off.rt, 1920, 700, (0.0, 0.0), 1.0, false, &mut |p| f(p));
                    spent = t.elapsed().as_secs_f32() * 1000.0;
                })
            };
            gpu.end_frame();
            if i == 0 {
                first = spent;
            }
            if i >= 10 {
                cpu.push(spent);
                busy.push(ms);
            }
        }
        cpu.sort_by(f32::total_cmp);
        busy.sort_by(f32::total_cmp);
        crate::log!("[art] {name:<32} CPU {:.3} ms, GPU {:.3} ms (middle of 120 frames; worst CPU {:.2}, the first {first:.1}), memory {:+.1} MB", cpu[60], busy[60], cpu[119], mb() - before);
    }
}

// ------------------------------------------------------------------ baking
// The icons are ray traced once, on the developer's machine, from the shaders in
// native/tools/icons: `--bake-icons <dir> [key,key|all] [samples]`. The picture is traced at
// twice its size in small tiles, a few samples per pass: somebody else may be using the GPU.
const BIG: usize = 512;
const TILE: usize = 128;
const PASS_MS: f32 = 7.0;

fn tools() -> Option<PathBuf> {
    let d = crate::util::exe_dir();
    [d.join("../tools/icons"), d.join("../../tools/icons"), PathBuf::from("tools/icons")].into_iter().find(|p| p.join("common.hlsl").exists())
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BakeCb {
    tile: [f32; 4],
    pass: [f32; 4],
}

/// Run a pass and wait for it; returns how long it kept the GPU busy (ms).
unsafe fn timed(dev: &ID3D11Device, ctx: &ID3D11DeviceContext, f: &mut dyn FnMut()) -> f32 {
    let q = |k: D3D11_QUERY| -> Option<ID3D11Query> {
        let mut q = None;
        dev.CreateQuery(&D3D11_QUERY_DESC { Query: k, MiscFlags: 0 }, Some(&mut q)).ok()?;
        q
    };
    let (Some(dj), Some(a), Some(b)) = (q(D3D11_QUERY_TIMESTAMP_DISJOINT), q(D3D11_QUERY_TIMESTAMP), q(D3D11_QUERY_TIMESTAMP)) else {
        f();
        return 0.0;
    };
    ctx.Begin(&dj);
    ctx.End(&a);
    f();
    ctx.End(&b);
    ctx.End(&dj);
    ctx.Flush();
    let t0 = std::time::Instant::now();
    let mut d = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
    while ctx.GetData(&dj, Some(&mut d as *mut _ as _), std::mem::size_of_val(&d) as u32, 0) != Ok(()) || d.Frequency == 0 {
        if t0.elapsed().as_secs() > 5 {
            return 1000.0;
        }
        std::thread::sleep(std::time::Duration::from_micros(300));
    }
    let (mut ta, mut tb) = (0u64, 0u64);
    let _ = ctx.GetData(&a, Some(&mut ta as *mut _ as _), 8, 0);
    let _ = ctx.GetData(&b, Some(&mut tb as *mut _ as _), 8, 0);
    if d.Disjoint.as_bool() {
        return t0.elapsed().as_secs_f32() * 1000.0;
    }
    tb.saturating_sub(ta) as f32 * 1000.0 / d.Frequency as f32
}

/// The numbers of a float texture.
unsafe fn read_floats(g: &G, t: &Tex) -> Option<Vec<[f32; 4]>> {
    let d = D3D11_TEXTURE2D_DESC { Width: t.w, Height: t.h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_R32G32B32A32_FLOAT, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() };
    let mut st = None;
    g.dev.CreateTexture2D(&d, None, Some(&mut st)).ok()?;
    let st = st?;
    g.ctx.CopyResource(&st, &t.tex);
    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
    g.ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m)).ok()?;
    let mut v = Vec::with_capacity((t.w * t.h) as usize);
    for y in 0..t.h as usize {
        let row = (m.pData as *const u8).add(y * m.RowPitch as usize) as *const [f32; 4];
        v.extend_from_slice(std::slice::from_raw_parts(row, t.w as usize));
    }
    g.ctx.Unmap(&st, 0);
    Some(v)
}

/// Light to a colour for the screen: as it is up to 0.7, then a soft shoulder; a highlight
/// keeps some of its hue instead of clipping channel by channel.
fn develop(c: [f32; 3]) -> [f32; 3] {
    let f = |x: f32| if x < 0.7 { x } else { 0.7 + 0.3 * (1.0 - (-(x - 0.7) / 0.42).exp()) };
    let m = c[0].max(c[1]).max(c[2]).max(1e-6);
    let k = f(m) / m;
    let mut o = [0.0; 3];
    for i in 0..3 {
        let (hue, chan) = (c[i] * k, f(c[i]));
        let v = hue * 0.45 + chan * 0.55;
        o[i] = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    }
    o
}

/// The traced sum -> 256 px premultiplied BGRA (a Mitchell-like filter keeps edges clean).
fn finish(sum: &[[f32; 4]], samples: f32) -> Vec<u8> {
    let n = BIG / 256;
    let px: Vec<[f32; 4]> = sum
        .iter()
        .map(|s| {
            let a = (s[3] / samples).clamp(0.0, 1.0);
            if a < 1e-4 {
                return [0.0; 4];
            }
            let c = develop([s[0] / samples / a, s[1] / samples / a, s[2] / samples / a]);
            [c[0] * a, c[1] * a, c[2] * a, a]
        })
        .collect();
    let w = |d: f32| {
        // Mitchell-Netravali with B = C = 1/3
        let x = d.abs();
        if x < 1.0 { (7.0 * x * x * x - 12.0 * x * x + 16.0 / 3.0) / 6.0 } else if x < 2.0 { (-7.0 / 3.0 * x * x * x + 12.0 * x * x - 20.0 * x + 32.0 / 3.0) / 6.0 } else { 0.0 }
    };
    let mut out = vec![0u8; 256 * 256 * 4];
    let r = 2 * n as i32;
    for y in 0..256i32 {
        for x in 0..256i32 {
            let (cx, cy) = ((x as f32 + 0.5) * n as f32, (y as f32 + 0.5) * n as f32);
            let (mut acc, mut wt) = ([0f32; 4], 0f32);
            for j in (cy as i32 - r)..(cy as i32 + r) {
                for i in (cx as i32 - r)..(cx as i32 + r) {
                    let k = w((i as f32 + 0.5 - cx) / n as f32) * w((j as f32 + 0.5 - cy) / n as f32);
                    wt += k;
                    if i >= 0 && j >= 0 && (i as usize) < BIG && (j as usize) < BIG {
                        let s = px[j as usize * BIG + i as usize];
                        for c in 0..4 {
                            acc[c] += s[c] * k;
                        }
                    }
                }
            }
            let o = (y * 256 + x) as usize * 4;
            let a = (acc[3] / wt).clamp(0.0, 1.0);
            for c in 0..3 {
                out[o + 2 - c] = ((acc[c] / wt).clamp(0.0, a) * 255.0 + 0.5) as u8;
            }
            out[o + 3] = (a * 255.0 + 0.5) as u8;
        }
    }
    out
}

fn bake(out: &Path, keys: Option<&str>, samples: u32) -> Result<()> {
    let Some(dir) = tools() else {
        crate::log!("[art] tools/icons not found");
        return Ok(());
    };
    let _ = std::fs::create_dir_all(out);
    let common = std::fs::read_to_string(dir.join("common.hlsl")).unwrap_or_default();
    let mut list: Vec<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".hlsl")).map(|s| s.to_string())).filter(|n| n != "common").collect();
    list.sort();
    if let Some(k) = keys.filter(|k| *k != "all") {
        list.retain(|n| k.split(',').any(|x| x == n));
    }
    let g = G::new()?;
    let wic: windows::Win32::Graphics::Imaging::IWICImagingFactory = unsafe { windows::Win32::System::Com::CoCreateInstance(&windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER)? };
    let cb = g.cb(std::mem::size_of::<BakeCb>())?;
    let t = TILE as u32;
    let mut pair = [g.tex(t, t, DXGI_FORMAT_R32G32B32A32_FLOAT)?, g.tex(t, t, DXGI_FORMAT_R32G32B32A32_FLOAT)?];
    for key in list {
        if samples == 0 {
            break; // only the sheet
        }
        // icons may share a file: `// uses <name>` on the first line
        let own = std::fs::read_to_string(dir.join(format!("{key}.hlsl"))).unwrap_or_default();
        let base = own.lines().next().and_then(|l| l.strip_prefix("// uses ")).map(|n| std::fs::read_to_string(dir.join(format!("{}.hlsl", n.trim()))).unwrap_or_default()).unwrap_or_default();
        // the icon's #defines have to come before the common part
        let (defs, rest): (Vec<&str>, Vec<&str>) = own.lines().chain(base.lines()).partition(|l| l.starts_with("#define"));
        let src = format!("{}\n{common}\n{}", defs.join("\n"), rest.join("\n"));
        let t0 = std::time::Instant::now();
        let ps = match g.ps(&src, "psBake") {
            Ok(p) => p,
            Err(e) => {
                crate::log!("[art] {key}: {e}");
                continue;
            }
        };
        let compiled = t0.elapsed().as_secs_f32();
        let t0 = std::time::Instant::now();
        let mut sum = vec![[0f32; 4]; BIG * BIG];
        // `fit`: rows times samples that make a short pass; the first one is a small guess
        let (mut fit, mut worst, mut busy, mut passes) = (16f32, 0f32, 0f32, 0u32);
        for ty in 0..BIG / TILE {
            for tx in 0..BIG / TILE {
                g.clear(&pair[0], [0.0; 4]);
                let mut done = 0;
                while done < samples {
                    let n = ((fit / TILE as f32) as u32).clamp(1, 32).min(samples - done);
                    let rows = ((fit / n as f32) as usize).clamp(4, TILE);
                    let mut y = 0;
                    while y < TILE {
                        let to = (y + rows).min(TILE);
                        g.upload(&cb, &BakeCb { tile: [(tx * TILE) as f32, (ty * TILE) as f32, TILE as f32, BIG as f32], pass: [done as f32, n as f32, y as f32, to as f32] });
                        let ms = unsafe { timed(&g.dev, &g.ctx, &mut || g.pass(&ps, &pair[1].rtv, t, t, &[&pair[0].srv], &[&cb], &g.blend_none, 1.0)) };
                        pair.swap(0, 1);
                        worst = worst.max(ms);
                        busy += ms;
                        passes += 1;
                        // quick to shrink, slow to grow
                        let want = PASS_MS / ms.max(0.05) * ((to - y) as f32 * n as f32);
                        fit = if want < fit { want } else { want.min(fit * 1.3) }.clamp(4.0, 4096.0);
                        y = to;
                    }
                    done += n;
                }
                if let Some(px) = unsafe { read_floats(&g, &pair[0]) } {
                    for y in 0..TILE {
                        let o = (ty * TILE + y) * BIG + tx * TILE;
                        sum[o..o + TILE].copy_from_slice(&px[y * TILE..(y + 1) * TILE]);
                    }
                }
            }
        }
        let px = finish(&sum, samples as f32);
        let ok = crate::gfx::save_png(&wic, &out.join(format!("{key}.png")), 256, 256, &px, true).is_ok();
        crate::log!("[art] {key}: {} compile {compiled:.1} s, {samples} samples in {:.1} s ({passes} passes, GPU {:.1} s, longest {worst:.1} ms)", if ok { "ok" } else { "not written" }, t0.elapsed().as_secs_f32(), busy / 1000.0);
    }
    Ok(())
}

/// All baked icons of a folder on one sheet, big and at the sizes they are used at.
fn bake_sheet(dir: &Path, keys: Option<&str>) {
    use crate::gfx::save_png;
    let Ok(gpu) = Gpu::new() else { return };
    let mut list: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".png")).map(|s| s.to_string())).filter(|n| !n.starts_with("sheet")).collect();
    list.sort();
    if let Some(k) = keys.filter(|k| *k != "all") {
        list.retain(|n| k.split(',').any(|x| x == n));
    }
    for (n, part) in list.chunks(8).enumerate() {
        let cols = part.len().min(4);
        let (w, h) = ((cols * 400) as u32, (part.len().div_ceil(4) * 300) as u32);
        let Ok(off) = gpu.offscreen(w, h) else { return };
        let imgs: Vec<Option<Image>> = part.iter().map(|k| gpu.load_image(&dir.join(format!("{k}.png")), 0)).collect();
        gpu.paint(&off.rt, w, h, (0.0, 0.0), 1.0, false, &mut |p| {
            for (i, img) in imgs.iter().enumerate() {
                let (x, y) = ((i % 4) as f32 * 400.0, (i / 4) as f32 * 300.0);
                p.fill(R::new(x, y, 200.0, 300.0), C::hex("#eceef2"));
                p.fill(R::new(x + 200.0, y, 200.0, 300.0), C::hex("#1e2026"));
                p.fill(R::new(x + 2.0, y + 2.0, 268.0, 268.0), C::hex(if i % 2 == 0 { "#dfe3ea" } else { "#2a2d35" }));
                if let Some(img) = img {
                    p.image(img, R::new(x + 8.0, y + 8.0, 256.0, 256.0), 1.0);
                    p.image(img, R::new(x + 288.0, y + 8.0, 96.0, 96.0), 1.0);
                    p.image(img, R::new(x + 310.0, y + 116.0, 52.0, 52.0), 1.0);
                    p.image(img, R::new(x + 320.0, y + 180.0, 32.0, 32.0), 1.0);
                    p.image(img, R::new(x + 206.0, y + 246.0 - 0.0, 52.0, 52.0), 1.0);
                    p.image(img, R::new(x + 142.0, y + 246.0, 52.0, 52.0), 1.0);
                }
                p.text(&part[i], x + 8.0, y + 280.0, 12.0, 500, C::black(0.8), 0.0);
            }
        });
        let px = off.read(&gpu);
        let _ = save_png(&gpu.wic, &dir.join(format!("sheet{n}.png")), w, h, &px, true);
    }
}

pub fn cli(args: &[String]) -> bool {
    if let Some(i) = args.iter().position(|a| a == "--bake-icons") {
        let out = PathBuf::from(args.get(i + 1).cloned().unwrap_or_else(|| ".".into()));
        let samples = args.get(i + 3).and_then(|s| s.parse().ok()).unwrap_or(1024);
        if let Err(e) = bake(&out, args.get(i + 2).map(|s| s.as_str()), samples) {
            crate::log!("[art] bake: {e}");
        }
        bake_sheet(&out, args.get(i + 2).map(|s| s.as_str()));
        return true;
    }
    if let Some(i) = args.iter().position(|a| a == "--art-preview") {
        // the shell is asked for icons
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED); }
        preview(&PathBuf::from(args.get(i + 1).cloned().unwrap_or_else(|| ".".into())));
        return true;
    }
    if args.iter().any(|a| a == "--art-bench") {
        bench();
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu() -> Gpu {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        Gpu::new().unwrap()
    }
    /// What `f` draws on nothing: (alpha, brightness) by position.
    fn drawn(gpu: &Gpu, f: &mut dyn FnMut(&mut Paint)) -> impl Fn(usize, usize) -> (u8, u8) {
        let off = gpu.offscreen(200, 200).unwrap();
        gpu.paint(&off.rt, 200, 200, (0.0, 0.0), 1.0, false, f);
        gpu.end_frame();
        let px = off.read(gpu);
        move |x, y| {
            let i = (y * 200 + x) * 4;
            (px[i + 3], px[i].max(px[i + 1]).max(px[i + 2]))
        }
    }
    const AT: R = R { x: 50.0, y: 40.0, w: 100.0, h: 100.0 };

    #[test]
    fn every_icon_is_there_and_a_miss_is_remembered() {
        let gpu = gpu();
        let mut art = Art::new();
        for k in ALL {
            let img = art.get(&gpu, k).unwrap_or_else(|| panic!("no {k}"));
            assert_eq!((img.w, img.h), (256, 256), "{k}");
            let img = art.map[k].as_ref().unwrap();
            let at = drawn(&gpu, &mut |p| p.image(img, AT, 1.0));
            assert!(at(100, 90).0 > 200, "{k} has a middle");
            assert!([(51, 41), (148, 41), (51, 138), (148, 138)].iter().all(|c| at(c.0, c.1).0 < 8), "{k} has clean corners");
        }
        assert!(art.get(&gpu, "nosuch").is_none() && art.map.contains_key("nosuch"));
        assert!(art.get(&gpu, "../icons/mail").is_none(), "a key is a name, not a path");
        art.clear();
        assert!(art.map.is_empty() && art.get(&gpu, "mail").is_some());
    }

    #[test]
    fn a_shadow_has_the_shape_of_its_icon() {
        let gpu = gpu();
        let mut art = Art::new();
        let look = |lift| Look { lift, ..Default::default() };
        for k in ["mail", "trash"] {
            let img = art.get(&gpu, k).unwrap();
            let flat = drawn(&gpu, &mut |p| p.image(img, AT, 1.0));
            let rest = drawn(&gpu, &mut |p| draw_icon(p, img, AT, &look(0.0)));
            let up = drawn(&gpu, &mut |p| draw_icon(p, img, AT, &look(1.0)));
            // under its lower edge there is only shadow, black, and more of it when it is lifted
            let y = (100..160).find(|&y| flat(100, y).0 == 0).unwrap() + 2;
            assert!(rest(100, y).0 > 20 && rest(100, y).1 == 0, "{k} at rest {:?}", rest(100, y));
            assert!(up(100, y + 6).0 > rest(100, y + 6).0 + 10, "{k} lifted {:?} {:?}", up(100, y + 6), rest(100, y + 6));
            // the corner a plate would fill: a can has none
            let corner = up(60, 123).0;
            assert!(if k == "mail" { corner > 200 } else { corner < 10 }, "{k} corner {corner}");
        }
        // fading takes the shadow along
        let img = art.get(&gpu, "mail").unwrap();
        let at = drawn(&gpu, &mut |p| {
            p.alpha = 0.0;
            draw_icon(p, img, AT, &Look { hover: Some((0.5, 0.5)), press: 1.0, lift: 1.0, dark: true });
        });
        assert!((0..200).all(|y| (0..200).all(|x| at(x, y).0 == 0)));
    }

    #[test]
    fn at_rest_it_sits_on_whole_pixels() {
        let gpu = gpu();
        let mut art = Art::new();
        let img = art.get(&gpu, "calendar").unwrap();
        let mut shot = |x: f32, y: f32, move_by: f32| {
            let at = drawn(&gpu, &mut |p| {
                p.translate(move_by, 0.0);
                draw_icon(p, img, R::new(x, y, 52.0, 52.0), &Look::default());
                p.reset_transform();
            });
            (0..200 * 200).map(|i| at(i % 200, i / 200)).collect::<Vec<_>>()
        };
        let sharp = shot(60.0, 70.0, 0.0);
        assert!(sharp == shot(60.4, 69.7, 0.0));
        assert!(sharp == shot(50.2, 70.0, 10.1), "also when everything is moved");
        assert!(sharp != shot(61.0, 70.0, 0.0));
    }

    #[test]
    fn it_leans_shines_and_darkens() {
        let gpu = gpu();
        let mut art = Art::new();
        let img = art.get(&gpu, "terminal").unwrap();
        let mut shot = |look: Look| {
            drawn(&gpu, &mut |p| {
                draw_icon(p, img, AT, &look);
                // whatever comes after a leaning icon has to be drawn as well
                p.fill(R::new(0.0, 0.0, 10.0, 10.0), C::white(1.0));
            })
        };
        let lift = |hover, press| Look { hover, press, lift: 1.0, dark: false };
        let (rest, right, down) = (shot(lift(None, 0.0)), shot(lift(Some((1.0, 0.0)), 0.0)), shot(lift(None, 1.0)));
        for s in [&rest, &right, &down] {
            assert_eq!(s(5, 5), (255, 255));
        }
        // the screen of the terminal is one colour: brighter where the pointer is
        assert!(right(128, 110).1 > rest(128, 110).1 + 15, "{:?} {:?}", right(128, 110), rest(128, 110));
        assert!(right(66, 60).1 <= rest(66, 60).1 + 3);
        // its right side is further away: the plate begins lower there than on the left
        let top = |s: &dyn Fn(usize, usize) -> (u8, u8), x: usize| (30..90).find(|&y| s(x, y).1 > 60).unwrap();
        assert_eq!(top(&rest, 75), top(&rest, 124));
        assert!(top(&right, 124) > top(&right, 75), "{} {}", top(&right, 124), top(&right, 75));
        // pressed: darker and smaller
        assert!(down(75, 77).1 < rest(75, 77).1 && top(&down, 100) > top(&rest, 100));
    }

    #[test]
    fn shadows_are_let_go_and_never_run_out() {
        let gpu = gpu();
        release();
        let dot = |v: u8| gpu.image_from_pixels(4, 4, &[v; 64]).unwrap();
        let many: Vec<Image> = (0..SLOTS + 20).map(|_| dot(255)).collect();
        let held = || DEPTH.with(|d| d.borrow().1.as_ref().map_or(0, |d| d.slots.iter().flatten().count()));
        let mut n = 0;
        let at = drawn(&gpu, &mut |p| {
            for (i, img) in many.iter().enumerate() {
                draw_icon(p, img, R::new((i % 14) as f32 * 14.0, (i / 14) as f32 * 14.0, 8.0, 8.0), &Look::default());
                n += 1;
            }
        });
        // all are drawn; more than fit in one frame go without a shadow
        assert!((0..n).all(|i| at(i % 14 * 14 + 4, i / 14 * 14 + 4) == (255, 255)));
        assert_eq!(held(), SLOTS);
        assert_eq!(holders(&many[0].bmp), 2);
        drop(many);
        let last = dot(200);
        drawn(&gpu, &mut |p| draw_icon(p, &last, AT, &Look::default()));
        assert_eq!(held(), 1, "nobody else holds the others any more");
        // another device: everything new, nothing mixed up
        let other = Gpu::new().unwrap();
        let img = other.image_from_pixels(4, 4, &[255; 64]).unwrap();
        let at = drawn(&other, &mut |p| draw_icon(p, &img, AT, &Look::default()));
        assert_eq!((at(100, 90).0, held()), (255, 1));
        release();
        assert_eq!(held(), 0);
    }

    #[test]
    fn leaning_is_eased() {
        let mut l = Lean::default();
        l.begin(0.016);
        assert!(l.at("a", None).is_none() && !l.moving() && l.list.is_empty());
        let mut last = 0.0;
        for _ in 0..60 {
            l.begin(0.016);
            let x = l.at("a", Some((1.0, -0.5))).unwrap().0;
            assert!(x >= last && x <= 1.0);
            last = x;
        }
        assert!(last == 1.0 && !l.moving());
        // to the next icon: both move, then the first is forgotten
        l.begin(0.016);
        let (a, b) = (l.at("a", None).unwrap().0, l.at("b", Some((-1.0, 0.0))).unwrap().0);
        assert!(l.moving() && a > 0.5 && a < 1.0 && b < 0.0 && b > -0.5);
        for _ in 0..60 {
            l.begin(0.016);
            (l.at("a", None), l.at("b", Some((-1.0, 0.0))));
        }
        assert!(!l.moving() && l.list.len() == 1);
        assert_eq!(pointer_in(AT, 150.0, 40.0), (1.0, -1.0));
        assert_eq!(pointer_in(AT, 100.0, 300.0), (0.0, 1.0));
    }
}
