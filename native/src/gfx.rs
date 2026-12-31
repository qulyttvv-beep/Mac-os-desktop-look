// GPU drawing for every shell surface: one D3D11 device, Direct2D on top of it for shapes,
// text (DirectWrite) and SVG, and a small HLSL pass for "Liquid Glass" (the wallpaper behind
// a surface, refracted at its rounded edges, blurred and tinted). Windows show their content
// through DirectComposition swap chains with per-pixel alpha.
#![allow(clippy::too_many_arguments)]
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::mem::ManuallyDrop;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::Fxc::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows_numerics::{Matrix3x2, Vector2};

use crate::util::*;

// ------------------------------------------------------------------ basic types
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl R {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> R {
        R { x, y, w, h }
    }
    pub fn r(&self) -> f32 {
        self.x + self.w
    }
    pub fn b(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.r() && y >= self.y && y < self.b()
    }
    pub fn inset(&self, d: f32) -> R {
        R::new(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
    pub fn inset2(&self, dx: f32, dy: f32) -> R {
        R::new(self.x + dx, self.y + dy, self.w - 2.0 * dx, self.h - 2.0 * dy)
    }
    pub fn off(&self, dx: f32, dy: f32) -> R {
        R::new(self.x + dx, self.y + dy, self.w, self.h)
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }
}

/// Straight (not premultiplied) RGBA, 0..1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct C {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}
impl C {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> C {
        C { r, g, b, a }
    }
    pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> C {
        C { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
    }
    pub fn hex(s: &str) -> C {
        let [r, g, b] = hex_color(s);
        C { r, g, b, a: 1.0 }
    }
    pub const fn white(a: f32) -> C {
        C { r: 1.0, g: 1.0, b: 1.0, a }
    }
    pub const fn black(a: f32) -> C {
        C { r: 0.0, g: 0.0, b: 0.0, a }
    }
    pub fn alpha(self, a: f32) -> C {
        C { a: self.a * a, ..self }
    }
    pub fn mix(self, o: C, t: f32) -> C {
        C::new(lerp(self.r, o.r, t), lerp(self.g, o.g, t), lerp(self.b, o.b, t), lerp(self.a, o.a, t))
    }
    fn d2d(&self, k: f32) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: self.r, g: self.g, b: self.b, a: self.a * k }
    }
    pub fn css(&self) -> String {
        format!("#{:02x}{:02x}{:02x}", (self.r * 255.0) as u8, (self.g * 255.0) as u8, (self.b * 255.0) as u8)
    }
}

pub const ACCENT: C = C::rgba(10, 132, 255, 1.0);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// How a glass surface looks (see liquid.js / liquid.css of the Electron build).
#[derive(Clone, Copy, Debug)]
pub struct Glass {
    pub radius: f32,
    pub band: f32,
    pub disp: f32,
    pub frost: f32,
    pub tint: C,
    pub rim: f32,
    pub shadow: f32,
    pub shadow_blur: f32,
    pub shadow_y: f32,
    pub opacity: f32,
    pub pointer: Option<(f32, f32)>,
}
impl Glass {
    pub fn new(radius: f32) -> Glass {
        Glass { radius, band: 16.0, disp: 36.0, frost: 0.3, tint: C::white(0.1), rim: 1.0, shadow: 0.0, shadow_blur: 24.0, shadow_y: 8.0, opacity: 1.0, pointer: None }
    }
}

// ------------------------------------------------------------------ shaders
const GLASS_HLSL: &str = r#"
cbuffer Cb : register(b0) {
  float4 uRect;   // shape: x y w h (target px)
  float4 uQuad;   // drawn quad (shape + shadow margin)
  float4 uTarget; // w h 1/w 1/h
  float4 uMap;    // target px -> backdrop uv: (p + xy) * zw
  float4 uA;      // radius, band, disp, blur (all px)
  float4 uB;      // frost, rim, opacity, mode (0 glass, 1 shadow only)
  float4 uTint;   // straight rgba
  float4 uShadow; // alpha, blur px, offset y px, -
  float4 uPtr;    // pointer x y (target px), on, px per dip
  float4 uC;      // dark, has source, -, -
};
Texture2D src : register(t0);
SamplerState smp : register(s0);
struct VO { float4 pos : SV_Position; float2 px : TEXCOORD0; };
VO vs(uint id : SV_VertexID) {
  float2 c = float2(id & 1, id >> 1);
  VO o;
  o.px = uQuad.xy + c * uQuad.zw;
  o.pos = float4(o.px.x * uTarget.z * 2.0 - 1.0, 1.0 - o.px.y * uTarget.w * 2.0, 0.0, 1.0);
  return o;
}
float sdrr(float2 c, float2 hs, float r, out float2 n) {
  float2 q = abs(c) - (hs - r);
  float2 s = float2(c.x < 0.0 ? -1.0 : 1.0, c.y < 0.0 ? -1.0 : 1.0);
  if (q.x > 0.0 && q.y > 0.0) { float l = max(length(q), 1e-4); n = q / l * s; return l - r; }
  if (q.x > q.y) { n = float2(s.x, 0.0); return q.x - r; }
  n = float2(0.0, s.y); return q.y - r;
}
float3 tap(float2 w) { return src.SampleLevel(smp, (w + uMap.xy) * uMap.zw, 0).rgb; }
float4 ps(VO i) : SV_Target {
  float k = uPtr.w;
  float2 p = i.px - uRect.xy;
  float2 hs = uRect.zw * 0.5;
  float2 c = p - hs;
  float r = min(uA.x, min(hs.x, hs.y));
  float2 n;
  float dist = sdrr(c, hs, r, n);
  float cov = saturate(0.5 - dist);
  float4 sh = 0;
  if (uShadow.x > 0.0) {
    float2 n2;
    float bl = max(uShadow.y, 1.0);
    float d2 = sdrr(c - float2(0.0, uShadow.z), hs, r, n2);
    float a = 1.0 - smoothstep(-bl * 0.6, bl, d2);
    sh = float4(0, 0, 0, uShadow.x * a * a);
  }
  if (uB.w > 0.5) return sh * (1.0 - cov) * uB.z;
  float3 col;
  float m = 0.0;
  if (uC.y > 0.5) {
    float t = 1.0 + min(dist, 0.0) / max(uA.y, 1.0);
    m = t <= 0.0 ? 0.0 : 1.0 - sqrt(max(1.0 - t * t, 0.0));
    float2 d = -n * m * uA.z * 0.5;
    float2 w = i.px + d;
    float b = uA.w + uB.x * 12.0 * k;
    float b2 = b * 0.5;
    col = tap(w) * 2.0
      + (tap(w + float2(b2, b2)) + tap(w + float2(-b2, b2)) + tap(w + float2(b2, -b2)) + tap(w + float2(-b2, -b2))) * 1.5
      + tap(w + float2(b, 0.0)) + tap(w + float2(-b, 0.0)) + tap(w + float2(0.0, b)) + tap(w + float2(0.0, -b));
    col /= 12.0;
    float2 dc = d * 0.14;
    col.r = lerp(col.r, tap(w + dc).r, m);
    col.b = lerp(col.b, tap(w - dc).b, m);
    float lum = dot(col, float3(0.2126, 0.7152, 0.0722));
    col = lerp(lum.xxx, col, lerp(1.45, 1.1, uB.x)) * lerp(1.04, 0.72, uB.x);
    col = max(col, 0.0);
  } else {
    col = uC.x > 0.5 ? float3(0.13, 0.13, 0.15) : float3(0.86, 0.86, 0.88);
  }
  col = lerp(col, uTint.rgb, uTint.a);
  if (uB.y > 0.0) {
    // specular rim: a 1.2px gradient border, bright top-left, softer bottom-right
    float gt = saturate((p.x / max(uRect.z, 1.0) + p.y / max(uRect.w, 1.0)) * 0.5);
    float ga = gt < 0.22 ? lerp(0.9, 0.2, gt / 0.22)
             : gt < 0.45 ? lerp(0.2, 0.0, (gt - 0.22) / 0.23)
             : gt < 0.60 ? 0.0
             : gt < 0.82 ? lerp(0.0, 0.24, (gt - 0.6) / 0.22)
             : lerp(0.24, 0.65, (gt - 0.82) / 0.18);
    float band = saturate(1.0 - abs(dist + 0.6 * k) / (0.6 * k));
    float hair = saturate(1.0 - abs(dist + 0.25 * k) / (0.5 * k)) * (uC.x > 0.5 ? 0.24 : 0.42);
    float glow = saturate(1.0 + dist / (16.0 * k)) * 0.1;
    float hl = 0.0;
    if (uPtr.z > 0.5) {
      float2 dp = i.px - uPtr.xy;
      hl = 0.16 * saturate(1.0 - length(dp) / (150.0 * k));
    } else {
      float2 dp = p - float2(uRect.z * 0.18, -uRect.w * 0.4);
      hl = 0.16 * saturate(1.0 - length(dp) / (150.0 * k));
    }
    float add = (ga * band * (uC.x > 0.5 ? 0.6 : 1.0) + hair + glow + hl) * uB.y;
    col = col + (1.0 - col) * saturate(add);
  }
  float a = cov * uB.z;
  return float4(col * a, a) + sh * (1.0 - a);
}
"#;

fn compile(src: &str, entry: &str, target: &str) -> Result<ID3DBlob> {
    unsafe {
        let mut code = None;
        let mut err = None;
        let e = WStrA::new(entry);
        let t = WStrA::new(target);
        let r = D3DCompile(src.as_ptr() as _, src.len(), PCSTR::null(), None, None, e.p(), t.p(), D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, Some(&mut err));
        if let Err(x) = r {
            if let Some(err) = err {
                let msg = std::slice::from_raw_parts(err.GetBufferPointer() as *const u8, err.GetBufferSize());
                log_line(&format!("[gfx] shader {entry}: {}", String::from_utf8_lossy(msg)));
            }
            return Err(x);
        }
        Ok(code.unwrap())
    }
}

pub struct WStrA(Vec<u8>);
impl WStrA {
    pub fn new(s: &str) -> Self {
        let mut v = s.as_bytes().to_vec();
        v.push(0);
        WStrA(v)
    }
    pub fn p(&self) -> PCSTR {
        PCSTR(self.0.as_ptr())
    }
}

pub fn blob_bytes(b: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()) }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct GlassCb {
    rect: [f32; 4],
    quad: [f32; 4],
    target: [f32; 4],
    map: [f32; 4],
    a: [f32; 4],
    b: [f32; 4],
    tint: [f32; 4],
    shadow: [f32; 4],
    ptr: [f32; 4],
    c: [f32; 4],
}

/// Parameters (float4) an effect can take.
pub const FX_PARAMS: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FxCb {
    view: [f32; 4],
    map: [f32; 4],
    c: [f32; 4],
    p: [[f32; 4]; FX_PARAMS],
}

const FX_HLSL: &str = r#"
cbuffer Fx : register(b0) {
  float4 uView; // the rectangle: w h in DIPs, px per DIP, opacity
  float4 uMap;  // uv of the rectangle -> uv of the wallpaper: xy + uv * zw
  float4 uC;    // dark, there is a wallpaper, -, -
  float4 P[16]; // the caller's
};
Texture2D uBack : register(t0); // the wallpaper behind the window, small
Texture2D uTex : register(t1);  // a picture of the caller's
float3 backdrop(float2 uv) {
  if (uC.y > .5) return uBack.SampleLevel(lin, uMap.xy + uv * uMap.zw, 0).rgb;
  return uC.x > .5 ? float3(.13, .13, .15) : float3(.86, .86, .88);
}
"#;
const FX_MAIN: &str = r#"
float4 ps(VO i) : SV_Target { return fx(i.uv, i.uv * uView.xy) * uView.w; }
"#;

/// A pixel shader drawn into a rectangle of a surface (see Paint::effect). Its source
/// defines `float4 fx(float2 uv, float2 p)`, with uv 0..1 and p in DIPs over the rectangle,
/// and returns premultiplied colour. It can use everything in wall::gpu::HEADER and
/// FX_HLSL above.
pub struct Effect {
    ps: ID3D11PixelShader,
}

fn fx_source(src: &str) -> String {
    format!("{FX_HLSL}\n{src}\n{FX_MAIN}")
}
/// Compile an effect into the disk cache ahead of time (from a quiet thread: a ray marcher
/// can take the compiler a second or more).
pub fn warm_effect(src: &str) {
    let _ = crate::wall::gpu::compile(&fx_source(src), "ps", "ps_5_0");
}

struct FxPipe {
    vs: ID3D11VertexShader,
    cb: ID3D11Buffer,
}

struct GlassPipe {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    smp: ID3D11SamplerState,
    blend: ID3D11BlendState,
    rast: ID3D11RasterizerState,
}

/// The picture glass surfaces refract: the wallpaper under the whole virtual screen, small
/// (it is blurred anyway). Updated from the static wallpaper or from the live one.
pub struct Backdrop {
    pub tex: Option<ID3D11Texture2D>,
    pub srv: Option<ID3D11ShaderResourceView>,
    pub w: u32,
    pub h: u32,
    /// screen rectangle it covers (physical px)
    pub origin: (f32, f32),
    pub size: (f32, f32),
    pub ver: u64,
    pub luma: Vec<u8>,
}

// ------------------------------------------------------------------ Gpu
pub struct Gpu {
    pub device: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub dxgi: IDXGIDevice,
    pub factory: IDXGIFactory2,
    pub d2df: ID2D1Factory1,
    pub dc: ID2D1DeviceContext5,
    pub dw: IDWriteFactory5,
    pub wic: IWICImagingFactory,
    pub dcomp: IDCompositionDevice,
    pub fonts: Option<IDWriteFontCollection1>,
    pub family: Vec<u16>,
    brush: ID2D1SolidColorBrush,
    glass: GlassPipe,
    fx: RefCell<Option<FxPipe>>,
    pub backdrop: RefCell<Backdrop>,
    formats: RefCell<HashMap<(u32, u32, bool), IDWriteTextFormat>>,
    layouts: RefCell<HashMap<(String, u32, u32, u32, u8, bool), (IDWriteTextLayout, u64)>>,
    svgs: RefCell<HashMap<(String, u32), Option<ID2D1SvgDocument>>>,
    geoms: RefCell<HashMap<u32, ID2D1PathGeometry1>>,
    round: ID2D1StrokeStyle,
    pub frame: Cell<u64>,
    pub lost: Cell<bool>,
}

/// Whether the graphics driver is there (just after a reset it is not, for a moment, and a
/// device made then would be the slow one in software).
pub fn hardware_ready() -> bool {
    unsafe { D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, None, None, None).is_ok() }
}

fn gone(r: HRESULT) -> bool {
    r == DXGI_ERROR_DEVICE_REMOVED || r == DXGI_ERROR_DEVICE_RESET || r == DXGI_ERROR_DEVICE_HUNG || r == DXGI_ERROR_DRIVER_INTERNAL_ERROR
}

impl Gpu {
    /// The graphics device is gone (the driver was reset or updated): nothing made with this
    /// Gpu can be drawn any more, it takes a new one with new windows.
    pub fn is_lost(&self) -> bool {
        if !self.lost.get() && unsafe { self.device.GetDeviceRemovedReason() }.is_err() {
            self.lost.set(true);
        }
        self.lost.get()
    }

    pub fn new() -> Result<Gpu> {
        unsafe {
            let mut device = None;
            let mut ctx = None;
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            if D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx)).is_err() {
                D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), flags, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx))?;
            }
            let device: ID3D11Device = device.unwrap();
            let ctx = ctx.unwrap();
            let dxgi: IDXGIDevice = device.cast()?;
            let adapter = dxgi.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;
            let opts = D2D1_FACTORY_OPTIONS { debugLevel: D2D1_DEBUG_LEVEL_NONE };
            let d2df: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, Some(&opts))?;
            let d2dd = d2df.CreateDevice(&dxgi)?;
            let dc: ID2D1DeviceContext5 = d2dd.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?.cast()?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.SetUnitMode(D2D1_UNIT_MODE_DIPS);
            let dw: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let brush = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }, None)?;
            let base: &ID2D1Factory = &d2df;
            let round = base.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                },
                None,
            )?;

            // glass pipeline
            let vsb = compile(GLASS_HLSL, "vs", "vs_4_0")?;
            let psb = compile(GLASS_HLSL, "ps", "ps_4_0")?;
            let mut vs = None;
            device.CreateVertexShader(blob_bytes(&vsb), None, Some(&mut vs))?;
            let mut ps = None;
            device.CreatePixelShader(blob_bytes(&psb), None, Some(&mut ps))?;
            let mut cb = None;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC { ByteWidth: std::mem::size_of::<GlassCb>() as u32, Usage: D3D11_USAGE_DYNAMIC, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() },
                None,
                Some(&mut cb),
            )?;
            let mut smp = None;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut smp),
            )?;
            let mut bd = D3D11_BLEND_DESC::default();
            bd.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut blend = None;
            device.CreateBlendState(&bd, Some(&mut blend))?;
            let mut rast = None;
            device.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: true.into(), ..Default::default() }, Some(&mut rast))?;
            let glass = GlassPipe { vs: vs.unwrap(), ps: ps.unwrap(), cb: cb.unwrap(), smp: smp.unwrap(), blend: blend.unwrap(), rast: rast.unwrap() };

            let mut gpu = Gpu {
                device,
                ctx,
                dxgi,
                factory,
                d2df,
                dc,
                dw,
                wic,
                dcomp,
                fonts: None,
                family: wide("Segoe UI Variable Text"),
                brush,
                glass,
                fx: RefCell::new(None),
                backdrop: RefCell::new(Backdrop { tex: None, srv: None, w: 0, h: 0, origin: (0.0, 0.0), size: (1.0, 1.0), ver: 0, luma: vec![] }),
                formats: RefCell::new(HashMap::new()),
                layouts: RefCell::new(HashMap::new()),
                svgs: RefCell::new(HashMap::new()),
                geoms: RefCell::new(HashMap::new()),
                round,
                frame: Cell::new(0),
                lost: Cell::new(false),
            };
            if let Err(e) = gpu.load_fonts() {
                log_line(&format!("[gfx] Inter not loaded ({e}), using Segoe UI"));
            }
            Ok(gpu)
        }
    }

    /// Inter (variable), the font the Electron build used, from the woff2 files next to us.
    fn load_fonts(&mut self) -> Result<()> {
        unsafe {
            let loader = self.dw.CreateInMemoryFontFileLoader()?;
            self.dw.RegisterFontFileLoader(&loader)?;
            let builder = self.dw.CreateFontSetBuilder()?;
            let mut n = 0;
            for name in ["inter-latin-wght-normal.woff2", "inter-latin-ext-wght-normal.woff2"] {
                let data = match std::fs::read(asset(name)) {
                    Ok(d) => d,
                    Err(_) => continue,
                };
                let stream = self.dw.UnpackFontFile(DWRITE_CONTAINER_TYPE_WOFF2, data.as_ptr() as _, data.len() as u32)?;
                let size = stream.GetFileSize()?;
                let mut frag = std::ptr::null_mut();
                let mut ctx = std::ptr::null_mut();
                stream.ReadFileFragment(&mut frag, 0, size, &mut ctx)?;
                let file = loader.CreateInMemoryFontFileReference(&self.dw, frag, size as u32, None)?;
                stream.ReleaseFileFragment(ctx);
                builder.AddFontFile(&file)?;
                n += 1;
            }
            if n == 0 {
                return Err(Error::from(E_FAIL));
            }
            let set = builder.CreateFontSet()?;
            let coll = self.dw.CreateFontCollectionFromFontSet(&set)?;
            self.fonts = Some(coll);
            self.family = wide("Inter");
            Ok(())
        }
    }

    fn format(&self, size: f32, weight: u32, mono: bool) -> IDWriteTextFormat {
        let key = ((size * 10.0) as u32, weight, mono);
        if let Some(f) = self.formats.borrow().get(&key) {
            return f.clone();
        }
        let f = unsafe {
            let (fam, coll) = if mono { (wide("Cascadia Mono"), None) } else { (self.family.clone(), self.fonts.as_ref().map(|c| c.cast::<IDWriteFontCollection>().unwrap())) };
            let f = self
                .dw
                .CreateTextFormat(PCWSTR(fam.as_ptr()), coll.as_ref(), DWRITE_FONT_WEIGHT(weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))
                .or_else(|_| self.dw.CreateTextFormat(w!("Segoe UI"), None, DWRITE_FONT_WEIGHT(weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us")))
                .unwrap();
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            f
        };
        self.formats.borrow_mut().insert(key, f.clone());
        f
    }

    /// A cached layout for `s`. `max_w` 0 means unbounded; `wrap` breaks lines at max_w.
    pub fn layout(&self, s: &str, size: f32, weight: u32, max_w: f32, align: Align, wrap: bool) -> IDWriteTextLayout {
        let key = (s.to_string(), (size * 10.0) as u32, weight, (max_w * 4.0) as u32, align as u8, wrap);
        let frame = self.frame.get();
        if let Some(e) = self.layouts.borrow_mut().get_mut(&key) {
            e.1 = frame;
            return e.0.clone();
        }
        let l = unsafe {
            let fmt = self.format(size, weight, false);
            let ws: Vec<u16> = s.encode_utf16().collect();
            let mw = if max_w > 0.0 { max_w } else { 100000.0 };
            let l = self.dw.CreateTextLayout(&ws, &fmt, mw, 10000.0).unwrap();
            let _ = l.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            if wrap {
                let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            } else if max_w > 0.0 {
                let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                if let Ok(sign) = self.dw.CreateEllipsisTrimmingSign(&fmt) {
                    let _ = l.SetTrimming(&trim, &sign);
                }
            }
            l
        };
        // a layout costs ~15 KB: keep what the last frames used, at most a few hundred
        let mut m = self.layouts.borrow_mut();
        if m.len() >= 400 {
            m.retain(|_, v| frame - v.1 < 30);
            if m.len() >= 400 {
                m.clear();
            }
        }
        m.insert(key, (l.clone(), frame));
        l
    }

    /// Width and height of a single line of text.
    pub fn measure(&self, s: &str, size: f32, weight: u32) -> (f32, f32) {
        let l = self.layout(s, size, weight, 0.0, Align::Left, false);
        unsafe {
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            (m.widthIncludingTrailingWhitespace, m.height)
        }
    }

    pub fn measure_box(&self, s: &str, size: f32, weight: u32, max_w: f32) -> (f32, f32) {
        let l = self.layout(s, size, weight, max_w, Align::Left, true);
        unsafe {
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            (m.width, m.height)
        }
    }

    fn svg_doc(&self, svg: &str, color: C) -> Option<ID2D1SvgDocument> {
        let ck = ((color.r * 255.0) as u32) << 24 | ((color.g * 255.0) as u32) << 16 | ((color.b * 255.0) as u32) << 8 | (color.a * 255.0) as u32;
        let key = (svg.to_string(), ck);
        if let Some(d) = self.svgs.borrow().get(&key) {
            return d.clone();
        }
        let text = svg.replace("currentColor", &color.css());
        // D2D wants a namespace and an explicit size
        let text = if text.contains("xmlns=") { text } else { text.replacen("<svg ", "<svg xmlns=\"http://www.w3.org/2000/svg\" ", 1) };
        let doc = unsafe {
            SHCreateMemStream(Some(text.as_bytes())).and_then(|st| self.dc.CreateSvgDocument(&st, D2D_SIZE_F { width: 100.0, height: 100.0 }).ok())
        };
        if doc.is_none() {
            log_once(&format!("[gfx] svg failed: {}", &svg[..svg.len().min(80)]));
        }
        let mut m = self.svgs.borrow_mut();
        if m.len() > 200 {
            m.clear();
        }
        m.insert(key, doc.clone());
        doc
    }

    /// Replace the backdrop with a BGRA picture covering `origin`/`size` (screen px).
    pub fn set_backdrop(&self, w: u32, h: u32, bgra: &[u8], origin: (f32, f32), size: (f32, f32)) {
        unsafe {
            let mut b = self.backdrop.borrow_mut();
            if b.w != w || b.h != h || b.tex.is_none() {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    ..Default::default()
                };
                let mut tex = None;
                if self.device.CreateTexture2D(&desc, None, Some(&mut tex)).is_err() {
                    return;
                }
                let tex = tex.unwrap();
                let mut srv = None;
                let _ = self.device.CreateShaderResourceView(&tex, None, Some(&mut srv));
                b.tex = Some(tex);
                b.srv = srv;
                b.w = w;
                b.h = h;
            }
            if let Some(t) = &b.tex {
                self.ctx.UpdateSubresource(t, 0, None, bgra.as_ptr() as _, w * 4, 0);
            }
            b.origin = origin;
            b.size = size;
            b.ver += 1;
            // a small luminance map for "is the bar on a dark or light picture"
            let mut luma = Vec::with_capacity((w * h) as usize);
            for px in bgra.chunks_exact(4) {
                luma.push(((px[2] as u32 * 54 + px[1] as u32 * 183 + px[0] as u32 * 19) >> 8) as u8);
            }
            b.luma = luma;
        }
    }

    pub fn has_backdrop(&self) -> bool {
        self.backdrop.borrow().srv.is_some()
    }

    /// Average brightness 0..1 of the backdrop under a screen rect (physical px).
    pub fn backdrop_luma(&self, x: f32, y: f32, w: f32, h: f32) -> Option<f32> {
        let b = self.backdrop.borrow();
        if b.luma.is_empty() {
            return None;
        }
        let kx = b.w as f32 / b.size.0;
        let ky = b.h as f32 / b.size.1;
        let x0 = (((x - b.origin.0) * kx) as i32).clamp(0, b.w as i32 - 1);
        let y0 = (((y - b.origin.1) * ky) as i32).clamp(0, b.h as i32 - 1);
        let x1 = (((x + w - b.origin.0) * kx).ceil() as i32).clamp(x0 + 1, b.w as i32);
        let y1 = (((y + h - b.origin.1) * ky).ceil() as i32).clamp(y0 + 1, b.h as i32);
        let mut sum = 0u64;
        let mut n = 0u64;
        for j in y0..y1 {
            for i in x0..x1 {
                sum += b.luma[(j as u32 * b.w + i as u32) as usize] as u64;
                n += 1;
            }
        }
        if n == 0 {
            None
        } else {
            Some(sum as f32 / n as f32 / 255.0)
        }
    }

    pub fn end_frame(&self) {
        self.frame.set(self.frame.get() + 1);
    }

    /// Submit the queued GPU work and wait until it is done (leak test).
    pub fn finish(&self) {
        unsafe {
            let mut q = None;
            if self.device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut q)).is_ok() {
                let q = q.unwrap();
                self.ctx.End(&q);
                self.ctx.Flush();
                let t = std::time::Instant::now();
                loop {
                    let mut done = 0i32;
                    let _ = self.ctx.GetData(&q, Some(&mut done as *mut i32 as _), 4, 0);
                    if done != 0 || t.elapsed().as_secs() > 2 {
                        break;
                    }
                    std::thread::yield_now();
                }
            }
        }
    }

    /// Leak census: present a composition swap chain on `hwnd` with the given settings for
    /// `secs` (at `hz`, 0 = as fast as it goes). The window must have no DirectComposition target yet.
    /// `mode`: 0 = D3D clear, 1 = Direct2D into the swap chain (target made once, like Surface),
    /// 2 = Direct2D target made every frame, 3 = Direct2D into an offscreen texture copied in.
    pub fn present_probe(&self, hwnd: HWND, discard: bool, interval: u32, hz: f32, secs: f32, mode: u32, pump: &dyn Fn()) {
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: 400,
                Height: 220,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: if discard { DXGI_SWAP_EFFECT_FLIP_DISCARD } else { DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL },
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };
            let Ok(swap) = self.factory.CreateSwapChainForComposition(&self.device, &desc, None) else { return };
            let Ok(target) = self.dcomp.CreateTargetForHwnd(hwnd, true) else { return };
            let Ok(visual) = self.dcomp.CreateVisual() else { return };
            let _ = visual.SetContent(&swap);
            let _ = target.SetRoot(&visual);
            let _ = self.dcomp.Commit();
            let t0 = std::time::Instant::now();
            let mut i = 0u32;
            let once = swap.GetBuffer::<ID3D11Texture2D>(0).ok().and_then(|t| self.target_for(&t.cast().ok()?, &t).ok());
            let off = self.offscreen(400, 220).ok();
            let draw = |rt: &Rt, i: u32| {
                self.paint(rt, 400, 220, (0.0, 0.0), 1.0, false, &mut |p| {
                    p.fill(R::new(0.0, 0.0, 50.0 + (i % 100) as f32, 50.0), C::white(1.0));
                });
            };
            while t0.elapsed().as_secs_f32() < secs {
                match mode {
                    1 => {
                        if let Some(rt) = &once {
                            draw(rt, i);
                        }
                    }
                    2 => {
                        if let Some(rt) = swap.GetBuffer::<ID3D11Texture2D>(0).ok().and_then(|t| self.target_for(&t.cast().ok()?, &t).ok()) {
                            draw(&rt, i);
                        }
                    }
                    3 => {
                        if let (Some(o), Ok(bb)) = (&off, swap.GetBuffer::<ID3D11Texture2D>(0)) {
                            draw(&o.rt, i);
                            self.ctx.CopyResource(&bb, &o.tex);
                        }
                    }
                    _ => {
                        if let Ok(bb) = swap.GetBuffer::<ID3D11Texture2D>(0) {
                            let mut rtv = None;
                            if self.device.CreateRenderTargetView(&bb, None, Some(&mut rtv)).is_ok() {
                                self.ctx.ClearRenderTargetView(rtv.as_ref().unwrap(), &[0.2, 0.3, (i % 255) as f32 / 255.0, 1.0]);
                            }
                        }
                    }
                }
                let _ = swap.Present(interval, DXGI_PRESENT(0));
                pump();
                if hz > 0.0 {
                    std::thread::sleep(std::time::Duration::from_secs_f32(1.0 / hz));
                }
                i += 1;
            }
            let _ = target.SetRoot(None);
            let _ = self.dcomp.Commit();
        }
    }

    /// (text layouts, svg documents) held in the caches (leak test).
    pub fn cache_sizes(&self) -> (usize, usize) {
        (self.layouts.borrow().len(), self.svgs.borrow().len())
    }

    // -------------------------------------------------------------- effects
    /// An effect, compiled now if it was never compiled before (see warm_effect).
    pub fn effect(&self, src: &str) -> Result<Effect> {
        let code = crate::wall::gpu::compile(&fx_source(src), "ps", "ps_5_0")?;
        self.effect_from(&code)
    }
    /// An effect only if its bytecode is on disk already: nothing here waits for a compiler.
    pub fn effect_cached(&self, src: &str) -> Option<Effect> {
        let code = crate::wall::gpu::cached(&fx_source(src), "ps", "ps_5_0")?;
        self.effect_from(&code).ok()
    }
    fn effect_from(&self, code: &[u8]) -> Result<Effect> {
        unsafe {
            if self.fx.borrow().is_none() {
                let vsb = crate::wall::gpu::compile("", "vsFull", "vs_5_0")?;
                let (mut vs, mut cb) = (None, None);
                self.device.CreateVertexShader(&vsb, None, Some(&mut vs))?;
                self.device.CreateBuffer(
                    &D3D11_BUFFER_DESC { ByteWidth: std::mem::size_of::<FxCb>() as u32, Usage: D3D11_USAGE_DYNAMIC, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() },
                    None,
                    Some(&mut cb),
                )?;
                *self.fx.borrow_mut() = Some(FxPipe { vs: vs.unwrap(), cb: cb.unwrap() });
            }
            let mut ps = None;
            self.device.CreatePixelShader(code, None, Some(&mut ps))?;
            Ok(Effect { ps: ps.unwrap() })
        }
    }

    /// Premultiplied BGRA pixels as a texture an effect can sample (uTex).
    pub fn texture(&self, w: u32, h: u32, bgra: &[u8]) -> Option<ID3D11ShaderResourceView> {
        if bgra.len() < (w * h * 4) as usize || w == 0 || h == 0 {
            return None;
        }
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
            let init = D3D11_SUBRESOURCE_DATA { pSysMem: bgra.as_ptr() as _, SysMemPitch: w * 4, SysMemSlicePitch: 0 };
            let mut tex = None;
            self.device.CreateTexture2D(&desc, Some(&init), Some(&mut tex)).ok()?;
            let mut srv = None;
            self.device.CreateShaderResourceView(&tex?, None, Some(&mut srv)).ok()?;
            srv
        }
    }

    // -------------------------------------------------------------- images
    /// Decode an image file into a D2D bitmap, scaled down to fit `max` px.
    pub fn load_image(&self, path: &std::path::Path, max: u32) -> Option<Image> {
        unsafe {
            let p = WStr::new(&path.to_string_lossy());
            let dec = self.wic.CreateDecoderFromFilename(p.pcwstr(), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
            let frame = dec.GetFrame(0).ok()?;
            self.bitmap_from_source(&frame.cast().ok()?, max)
        }
    }

    pub fn image_from_bytes(&self, bytes: &[u8], max: u32) -> Option<Image> {
        unsafe {
            let st = SHCreateMemStream(Some(bytes))?;
            let dec = self.wic.CreateDecoderFromStream(&st, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
            let frame = dec.GetFrame(0).ok()?;
            self.bitmap_from_source(&frame.cast().ok()?, max)
        }
    }

    unsafe fn bitmap_from_source(&self, src: &IWICBitmapSource, max: u32) -> Option<Image> {
        let (mut w, mut h) = (0u32, 0u32);
        src.GetSize(&mut w, &mut h).ok()?;
        let mut source: IWICBitmapSource = src.clone();
        if max > 0 && (w > max || h > max) {
            let k = max as f32 / w.max(h) as f32;
            let (nw, nh) = (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1));
            let sc = self.wic.CreateBitmapScaler().ok()?;
            sc.Initialize(&source, nw, nh, WICBitmapInterpolationModeHighQualityCubic).ok()?;
            source = sc.cast().ok()?;
            w = nw;
            h = nh;
        }
        let conv = self.wic.CreateFormatConverter().ok()?;
        conv.Initialize(&source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            colorContext: ManuallyDrop::new(None),
        };
        let bmp = self.dc.CreateBitmapFromWicBitmap(&conv, Some(&props)).ok()?;
        Some(Image { bmp, w, h })
    }

    /// Premultiplied BGRA pixels -> bitmap.
    pub fn image_from_pixels(&self, w: u32, h: u32, bgra: &[u8]) -> Option<Image> {
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                colorContext: ManuallyDrop::new(None),
            };
            let bmp = self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(bgra.as_ptr() as _), w * 4, &props).ok()?;
            Some(Image { bmp, w, h })
        }
    }

    // -------------------------------------------------------------- targets
    pub fn surface(&self, hwnd: HWND, w: u32, h: u32) -> Result<Surface> {
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w.max(1),
                Height: h.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };
            let swap = self.factory.CreateSwapChainForComposition(&self.device, &desc, None)?;
            let target = self.dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual = self.dcomp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            self.dcomp.Commit()?;
            let mut s = Surface { hwnd, swap, _target: target, _visual: visual, rt: None, w: w.max(1), h: h.max(1) };
            s.bind(self)?;
            Ok(s)
        }
    }

    pub fn offscreen(&self, w: u32, h: u32) -> Result<Offscreen> {
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                ..Default::default()
            };
            let mut tex = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut tex))?;
            let tex = tex.unwrap();
            let rt = self.target_for(&tex.cast()?, &tex)?;
            Ok(Offscreen { tex, rt, w, h })
        }
    }

    unsafe fn target_for(&self, surf: &IDXGISurface, tex: &ID3D11Texture2D) -> Result<Rt> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: ManuallyDrop::new(None),
        };
        let bmp = self.dc.CreateBitmapFromDxgiSurface(surf, Some(&props))?;
        let mut rtv = None;
        self.device.CreateRenderTargetView(tex, None, Some(&mut rtv))?;
        Ok(Rt { bmp, rtv: rtv.unwrap() })
    }

    /// Draw on a target. `origin` is where its top-left sits on the screen (physical px,
    /// used to line the glass up with the wallpaper); `scale` is px per DIP.
    pub fn paint(&self, rt: &Rt, w: u32, h: u32, origin: (f32, f32), scale: f32, dark: bool, f: &mut dyn FnMut(&mut Paint)) {
        unsafe {
            self.dc.SetTarget(&rt.bmp);
            self.dc.SetDpi(96.0 * scale, 96.0 * scale);
            self.dc.BeginDraw();
            self.dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            let mut p = Paint { gpu: self, rt, pw: w, ph: h, w: w as f32 / scale, h: h as f32 / scale, s: scale, origin, dark, alpha: 1.0, clips: 0 };
            f(&mut p);
            while p.clips > 0 {
                p.pop_clip();
            }
            if let Err(e) = self.dc.EndDraw(None, None) {
                if e.code() == D2DERR_RECREATE_TARGET {
                    self.lost.set(true);
                }
                log_once(&format!("[gfx] EndDraw {e}"));
            }
            self.dc.SetTarget(None);
        }
    }
}

pub fn asset(name: &str) -> std::path::PathBuf {
    #[cfg(test)]
    {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(name);
        if p.exists() {
            return p;
        }
    }
    let d = exe_dir();
    for c in [d.join("assets").join(name), d.join("..").join("..").join("assets").join(name), d.join("..").join("assets").join(name)] {
        if c.exists() {
            return c;
        }
    }
    d.join("assets").join(name)
}

/// Sync interval for the UI windows' Present (leak test switches it).
pub static PRESENT_INTERVAL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub struct Image {
    pub bmp: ID2D1Bitmap1,
    pub w: u32,
    pub h: u32,
}

pub struct Rt {
    bmp: ID2D1Bitmap1,
    rtv: ID3D11RenderTargetView,
}

pub struct Surface {
    pub hwnd: HWND,
    swap: IDXGISwapChain1,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    rt: Option<Rt>,
    pub w: u32,
    pub h: u32,
}

impl Surface {
    fn bind(&mut self, gpu: &Gpu) -> Result<()> {
        unsafe {
            let tex: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            let surf: IDXGISurface = tex.cast()?;
            self.rt = Some(gpu.target_for(&surf, &tex)?);
        }
        Ok(())
    }
    pub fn resize(&mut self, gpu: &Gpu, w: u32, h: u32) {
        let (w, h) = (w.max(1), h.max(1));
        if w == self.w && h == self.h {
            return;
        }
        self.rt = None;
        unsafe {
            gpu.ctx.ClearState();
            gpu.ctx.Flush();
            if let Err(e) = self.swap.ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0)) {
                if gone(e.code()) {
                    gpu.lost.set(true);
                }
                log_once(&format!("[gfx] resize {w}x{h}: {e}"));
            }
        }
        self.w = w;
        self.h = h;
        let _ = self.bind(gpu);
    }
    pub fn draw(&mut self, gpu: &Gpu, origin: (f32, f32), scale: f32, dark: bool, f: &mut dyn FnMut(&mut Paint)) {
        if let Some(rt) = &self.rt {
            gpu.paint(rt, self.w, self.h, origin, scale, dark, f);
            unsafe {
                let r = self.swap.Present(PRESENT_INTERVAL.load(std::sync::atomic::Ordering::Relaxed), DXGI_PRESENT(0));
                if gone(r) {
                    gpu.lost.set(true);
                }
            }
        }
    }
}

pub struct Offscreen {
    tex: ID3D11Texture2D,
    pub rt: Rt,
    pub w: u32,
    pub h: u32,
}

impl Offscreen {
    pub fn read(&self, gpu: &Gpu) -> Vec<u8> {
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: self.w,
                Height: self.h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..Default::default()
            };
            let mut st = None;
            gpu.device.CreateTexture2D(&desc, None, Some(&mut st)).unwrap();
            let st = st.unwrap();
            gpu.ctx.CopyResource(&st, &self.tex);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            gpu.ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
            let mut out = vec![0u8; (self.w * self.h * 4) as usize];
            for y in 0..self.h as usize {
                let src = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), self.w as usize * 4);
                out[y * self.w as usize * 4..(y + 1) * self.w as usize * 4].copy_from_slice(src);
            }
            gpu.ctx.Unmap(&st, 0);
            out
        }
    }
}

/// Write premultiplied BGRA pixels as a PNG (previews, icon cache).
pub fn save_png(wic: &IWICImagingFactory, path: &std::path::Path, w: u32, h: u32, bgra: &[u8], premultiplied: bool) -> Result<()> {
    unsafe {
        let bmp = wic.CreateBitmapFromMemory(w, h, if premultiplied { &GUID_WICPixelFormat32bppPBGRA } else { &GUID_WICPixelFormat32bppBGRA }, w * 4, bgra)?;
        let stream = wic.CreateStream()?;
        let p = WStr::new(&path.to_string_lossy());
        stream.InitializeFromFilename(p.pcwstr(), GENERIC_WRITE.0)?;
        let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        if premultiplied {
            let conv = wic.CreateFormatConverter()?;
            conv.Initialize(&bmp, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
            frame.WriteSource(&conv, std::ptr::null())?;
        } else {
            frame.WriteSource(&bmp, std::ptr::null())?;
        }
        frame.Commit()?;
        enc.Commit()?;
        Ok(())
    }
}

// ------------------------------------------------------------------ Paint
pub struct Paint<'a> {
    pub gpu: &'a Gpu,
    rt: &'a Rt,
    pw: u32,
    ph: u32,
    /// size in DIPs
    pub w: f32,
    pub h: f32,
    /// px per DIP
    pub s: f32,
    origin: (f32, f32),
    pub dark: bool,
    /// multiplies every colour's alpha (fading whole surfaces)
    pub alpha: f32,
    clips: u32,
}

impl<'a> Paint<'a> {
    fn brush(&self, c: C) -> &ID2D1SolidColorBrush {
        unsafe { self.gpu.brush.SetColor(&c.d2d(self.alpha)) };
        &self.gpu.brush
    }
    fn dc(&self) -> &ID2D1DeviceContext5 {
        &self.gpu.dc
    }

    pub fn fill(&mut self, r: R, c: C) {
        unsafe { self.dc().FillRectangle(&r.d2d(), self.brush(c)) }
    }
    pub fn rrect(&mut self, r: R, radius: f32, c: C) {
        if c.a <= 0.0 {
            return;
        }
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        unsafe { self.dc().FillRoundedRectangle(&rr, self.brush(c)) }
    }
    pub fn rrect_stroke(&mut self, r: R, radius: f32, width: f32, c: C) {
        if c.a <= 0.0 {
            return;
        }
        let rr = D2D1_ROUNDED_RECT { rect: r.inset(width / 2.0).d2d(), radiusX: (radius - width / 2.0).max(0.0), radiusY: (radius - width / 2.0).max(0.0) };
        unsafe { self.dc().DrawRoundedRectangle(&rr, self.brush(c), width, None) }
    }
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, c: C) {
        if c.a <= 0.0 {
            return;
        }
        let e = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: r, radiusY: r };
        unsafe { self.dc().FillEllipse(&e, self.brush(c)) }
    }
    pub fn circle_stroke(&mut self, cx: f32, cy: f32, r: f32, width: f32, c: C) {
        let e = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: r, radiusY: r };
        unsafe { self.dc().DrawEllipse(&e, self.brush(c), width, None) }
    }
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: C) {
        unsafe { self.dc().DrawLine(Vector2 { X: x0, Y: y0 }, Vector2 { X: x1, Y: y1 }, self.brush(c), width, &self.gpu.round) }
    }
    /// Arc around (cx, cy) from angle a0 to a1 (radians, 0 = up, clockwise), round caps.
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, width: f32, c: C) {
        if (a1 - a0).abs() < 1e-3 {
            return;
        }
        unsafe {
            let Ok(g) = self.gpu.d2df.CreatePathGeometry() else { return };
            let Ok(sink) = g.Open() else { return };
            let pt = |a: f32| Vector2 { X: cx + r * a.sin(), Y: cy - r * a.cos() };
            sink.BeginFigure(pt(a0), D2D1_FIGURE_BEGIN_HOLLOW);
            let span = (a1 - a0).min(std::f32::consts::TAU - 0.001);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: pt(a0 + span),
                size: D2D_SIZE_F { width: r, height: r },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if span > std::f32::consts::PI { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            self.dc().DrawGeometry(&g, self.brush(c), width, &self.gpu.round);
        }
    }
    pub fn gradient_rrect(&mut self, r: R, radius: f32, top: C, bottom: C) {
        unsafe {
            let stops = [D2D1_GRADIENT_STOP { position: 0.0, color: top.d2d(self.alpha) }, D2D1_GRADIENT_STOP { position: 1.0, color: bottom.d2d(self.alpha) }];
            let rtb: &ID2D1RenderTarget = self.dc();
            let Ok(coll) = rtb.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else { return };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: r.x, Y: r.y }, endPoint: Vector2 { X: r.x, Y: r.b() } };
            let Ok(br) = self.dc().CreateLinearGradientBrush(&props, None, &coll) else { return };
            let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
            self.dc().FillRoundedRectangle(&rr, &br);
        }
    }

    /// A filled squircle (n=5 superellipse, like the app icons), scaled into `r`.
    pub fn squircle(&mut self, r: R, c: C) {
        let g = self.squircle_geom();
        unsafe {
            let m = Matrix3x2 { M11: r.w / 100.0, M12: 0.0, M21: 0.0, M22: r.h / 100.0, M31: r.x, M32: r.y };
            let mut old = Matrix3x2::default();
            self.dc().GetTransform(&mut old);
            self.dc().SetTransform(&mul(&m, &old));
            self.dc().FillGeometry(&g, self.brush(c), None);
            self.dc().SetTransform(&old);
        }
    }
    /// A squircle with a top-to-bottom gradient (letter tiles, Launchpad folders).
    pub fn squircle_gradient(&mut self, r: R, top: C, bottom: C) {
        let g = self.squircle_geom();
        unsafe {
            let stops = [D2D1_GRADIENT_STOP { position: 0.0, color: top.d2d(self.alpha) }, D2D1_GRADIENT_STOP { position: 1.0, color: bottom.d2d(self.alpha) }];
            let rtb: &ID2D1RenderTarget = self.dc();
            let Ok(coll) = rtb.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else { return };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: 50.0, Y: 0.0 }, endPoint: Vector2 { X: 50.0, Y: 100.0 } };
            let Ok(br) = self.dc().CreateLinearGradientBrush(&props, None, &coll) else { return };
            let m = Matrix3x2 { M11: r.w / 100.0, M12: 0.0, M21: 0.0, M22: r.h / 100.0, M31: r.x, M32: r.y };
            let mut old = Matrix3x2::default();
            self.dc().GetTransform(&mut old);
            self.dc().SetTransform(&mul(&m, &old));
            self.dc().FillGeometry(&g, &br, None);
            self.dc().SetTransform(&old);
        }
    }
    fn squircle_geom(&self) -> ID2D1PathGeometry1 {
        if let Some(g) = self.gpu.geoms.borrow().get(&1) {
            return g.clone();
        }
        let g = unsafe {
            let g = self.gpu.d2df.CreatePathGeometry().unwrap();
            let sink = g.Open().unwrap();
            let n = 5.0f32;
            for i in 0..120 {
                let t = i as f32 / 120.0 * std::f32::consts::TAU;
                let (ct, st) = (t.cos(), t.sin());
                let x = 50.0 + 50.0 * ct.signum() * ct.abs().powf(2.0 / n);
                let y = 50.0 + 50.0 * st.signum() * st.abs().powf(2.0 / n);
                if i == 0 {
                    sink.BeginFigure(Vector2 { X: x, Y: y }, D2D1_FIGURE_BEGIN_FILLED);
                } else {
                    sink.AddLine(Vector2 { X: x, Y: y });
                }
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close().unwrap();
            g
        };
        self.gpu.geoms.borrow_mut().insert(1, g.clone());
        g
    }

    /// One line of text with its top-left at (x, y); `max_w` > 0 trims with an ellipsis.
    /// Returns the drawn width.
    pub fn text(&mut self, s: &str, x: f32, y: f32, size: f32, weight: u32, c: C, max_w: f32) -> f32 {
        self.text_al(s, x, y, size, weight, c, max_w, Align::Left)
    }
    pub fn text_al(&mut self, s: &str, x: f32, y: f32, size: f32, weight: u32, c: C, max_w: f32, align: Align) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        let l = self.gpu.layout(s, size, weight, max_w, align, false);
        unsafe {
            self.dc().DrawTextLayout(Vector2 { X: x, Y: y }, &l, self.brush(c), None, 0, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            m.width
        }
    }
    /// Text centred vertically in `r` (one line), aligned horizontally.
    pub fn text_in(&mut self, s: &str, r: R, size: f32, weight: u32, c: C, align: Align) -> f32 {
        let (_, h) = self.gpu.measure("Ag", size, weight);
        self.text_al(s, r.x, r.y + (r.h - h) / 2.0, size, weight, c, r.w, align)
    }
    /// Wrapped text in a box.
    pub fn text_box(&mut self, s: &str, r: R, size: f32, weight: u32, c: C, align: Align) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        let l = self.gpu.layout(s, size, weight, r.w, align, true);
        unsafe {
            self.push_clip(r);
            self.dc().DrawTextLayout(Vector2 { X: r.x, Y: r.y }, &l, self.brush(c), None, 0, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
            self.pop_clip();
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            m.height
        }
    }

    /// An SVG (viewBox based) stretched into `r`; currentColor becomes `c`.
    pub fn svg(&mut self, svg: &str, r: R, c: C) {
        let Some(doc) = self.gpu.svg_doc(svg, C { a: 1.0, ..c }) else { return };
        unsafe {
            let _ = doc.SetViewportSize(D2D_SIZE_F { width: r.w.max(1.0), height: r.h.max(1.0) });
            let mut old = Matrix3x2::default();
            self.dc().GetTransform(&mut old);
            let m = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: r.x, M32: r.y };
            self.dc().SetTransform(&mul(&m, &old));
            let a = c.a * self.alpha;
            if a < 0.999 {
                self.push_opacity(R::new(0.0, 0.0, r.w, r.h), a);
                self.dc().DrawSvgDocument(&doc);
                self.pop_layer();
            } else {
                self.dc().DrawSvgDocument(&doc);
            }
            self.dc().SetTransform(&old);
        }
    }

    pub fn image(&mut self, img: &Image, r: R, opacity: f32) {
        unsafe {
            self.dc().DrawBitmap(&img.bmp, Some(&r.d2d()), opacity * self.alpha, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
        }
    }
    /// An image turned in space around its middle: `rx` radians tips its top away, `ry` turns
    /// its right side away. The eye is `r`'s size times 3.2 in front of it.
    pub fn image_tilt(&mut self, img: &Image, r: R, rx: f32, ry: f32, opacity: f32) {
        let m = tilt(r, rx, ry);
        unsafe {
            self.dc().DrawBitmap(&img.bmp, Some(&r.d2d()), opacity * self.alpha, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, Some(&m));
        }
    }
    /// Draw only the part `src` (bitmap px) of an image into `r`.
    pub fn image_part(&mut self, img: &Image, r: R, src: R, opacity: f32) {
        unsafe {
            self.dc().DrawBitmap(&img.bmp, Some(&r.d2d()), opacity * self.alpha, D2D1_INTERPOLATION_MODE_LINEAR, Some(&src.d2d()), None);
        }
    }

    pub fn push_clip(&mut self, r: R) {
        unsafe { self.dc().PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        self.clips += 1;
    }
    pub fn pop_clip(&mut self) {
        if self.clips > 0 {
            unsafe { self.dc().PopAxisAlignedClip() };
            self.clips -= 1;
        }
    }
    /// Everything until pop_layer is clipped to a rounded rect and faded by `opacity`.
    pub fn push_layer(&mut self, r: R, radius: f32, opacity: f32) {
        unsafe {
            let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
            let geom = self.gpu.d2df.CreateRoundedRectangleGeometry(&rr).ok();
            let params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: R::new(-1e5, -1e5, 2e5, 2e5).d2d(),
                geometricMask: ManuallyDrop::new(geom.map(|g| g.cast().unwrap())),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            self.dc().PushLayer(&params, None);
            ManuallyDrop::into_inner(params.geometricMask);
        }
    }
    pub fn push_opacity(&mut self, r: R, opacity: f32) {
        unsafe {
            let params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: r.d2d(),
                geometricMask: ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            self.dc().PushLayer(&params, None);
        }
    }
    pub fn pop_layer(&mut self) {
        unsafe { self.dc().PopLayer() };
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        unsafe {
            let mut old = Matrix3x2::default();
            self.dc().GetTransform(&mut old);
            old.M31 += dx;
            old.M32 += dy;
            self.dc().SetTransform(&old);
        }
    }
    /// Scale around (cx, cy) until reset_transform.
    pub fn scale_at(&mut self, k: f32, cx: f32, cy: f32) {
        unsafe {
            let mut old = Matrix3x2::default();
            self.dc().GetTransform(&mut old);
            let m = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: cx - cx * k, M32: cy - cy * k };
            self.dc().SetTransform(&mul(&m, &old));
        }
    }
    pub fn reset_transform(&mut self) {
        unsafe { self.dc().SetTransform(&Matrix3x2::identity()) };
    }

    /// Liquid Glass (or frosted glass with `disp` 0) filling the rounded rect `r` (DIPs),
    /// with an optional soft shadow around it.
    pub fn glass(&mut self, r: R, g: &Glass) {
        let gpu = self.gpu;
        let s = self.s;
        // transform offset (translations only) so glass lines up with other drawing
        let mut m = Matrix3x2::default();
        unsafe { self.dc().GetTransform(&mut m) };
        let r = R::new(r.x * m.M11 + m.M31, r.y * m.M22 + m.M32, r.w * m.M11, r.h * m.M22);
        unsafe {
            let _ = self.dc().EndDraw(None, None);
        }
        let bd = gpu.backdrop.borrow();
        let margin = if g.shadow > 0.0 { g.shadow_blur * 1.5 + g.shadow_y.abs() } else { 0.0 } * s + 2.0;
        let px = R::new(r.x * s, r.y * s, r.w * s, r.h * s);
        let quad = R::new(px.x - margin, px.y - margin, px.w + margin * 2.0, px.h + margin * 2.0);
        let ptr = g.pointer.map(|(x, y)| (x * s * m.M11 + m.M31 * s, y * s * m.M22 + m.M32 * s));
        let cb = GlassCb {
            rect: [px.x, px.y, px.w, px.h],
            quad: [quad.x, quad.y, quad.w, quad.h],
            target: [self.pw as f32, self.ph as f32, 1.0 / self.pw as f32, 1.0 / self.ph as f32],
            map: [self.origin.0 - bd.origin.0, self.origin.1 - bd.origin.1, 1.0 / bd.size.0.max(1.0), 1.0 / bd.size.1.max(1.0)],
            a: [g.radius * s, g.band * s, g.disp * s, (bd.size.0 / bd.w.max(1) as f32) * 0.6],
            b: [g.frost, g.rim, g.opacity * self.alpha, 0.0],
            tint: [g.tint.r, g.tint.g, g.tint.b, g.tint.a],
            shadow: [g.shadow * self.alpha, g.shadow_blur * s, g.shadow_y * s, 0.0],
            ptr: [ptr.map(|p| p.0).unwrap_or(0.0), ptr.map(|p| p.1).unwrap_or(0.0), if ptr.is_some() { 1.0 } else { 0.0 }, s],
            c: [if self.dark { 1.0 } else { 0.0 }, if bd.srv.is_some() { 1.0 } else { 0.0 }, 0.0, 0.0],
        };
        unsafe {
            let ctx = &gpu.ctx;
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            if ctx.Map(&gpu.glass.cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut map)).is_ok() {
                std::ptr::copy_nonoverlapping(&cb as *const GlassCb as *const u8, map.pData as *mut u8, std::mem::size_of::<GlassCb>());
                ctx.Unmap(&gpu.glass.cb, 0);
            }
            ctx.OMSetRenderTargets(Some(&[Some(self.rt.rtv.clone())]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: self.pw as f32, Height: self.ph as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            ctx.RSSetState(&gpu.glass.rast);
            ctx.OMSetBlendState(&gpu.glass.blend, None, 0xffffffff);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.IASetInputLayout(None);
            ctx.VSSetShader(&gpu.glass.vs, None);
            ctx.PSSetShader(&gpu.glass.ps, None);
            ctx.VSSetConstantBuffers(0, Some(&[Some(gpu.glass.cb.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(gpu.glass.cb.clone())]));
            ctx.PSSetShaderResources(0, Some(&[bd.srv.clone()]));
            ctx.PSSetSamplers(0, Some(&[Some(gpu.glass.smp.clone())]));
            ctx.Draw(4, 0);
            ctx.PSSetShaderResources(0, Some(&[None]));
            ctx.OMSetRenderTargets(None, None);
        }
        drop(bd);
        unsafe { self.dc().BeginDraw() };
    }

    /// Draw an effect over `r` (DIPs), blended over what is there. Like glass(), not inside a
    /// layer or a clip. `params` fill P[] in the shader, `tex` is its uTex.
    pub fn effect(&mut self, r: R, fx: &Effect, params: &[[f32; 4]], tex: Option<&ID3D11ShaderResourceView>) {
        let gpu = self.gpu;
        let pipe = gpu.fx.borrow();
        let Some(pipe) = pipe.as_ref() else { return };
        let s = self.s;
        let mut m = Matrix3x2::default();
        unsafe { self.dc().GetTransform(&mut m) };
        let q = R::new((r.x * m.M11 + m.M31) * s, (r.y * m.M22 + m.M32) * s, r.w * m.M11 * s, r.h * m.M22 * s);
        if q.w < 1.0 || q.h < 1.0 {
            return;
        }
        unsafe {
            let _ = self.dc().EndDraw(None, None);
        }
        let bd = gpu.backdrop.borrow();
        let (bw, bh) = (bd.size.0.max(1.0), bd.size.1.max(1.0));
        let mut cb = FxCb {
            view: [r.w, r.h, q.w / r.w.max(0.001), self.alpha],
            map: [(q.x + self.origin.0 - bd.origin.0) / bw, (q.y + self.origin.1 - bd.origin.1) / bh, q.w / bw, q.h / bh],
            c: [if self.dark { 1.0 } else { 0.0 }, if bd.srv.is_some() { 1.0 } else { 0.0 }, 0.0, 0.0],
            ..Default::default()
        };
        for (d, v) in cb.p.iter_mut().zip(params) {
            *d = *v;
        }
        unsafe {
            let ctx = &gpu.ctx;
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            if ctx.Map(&pipe.cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut map)).is_ok() {
                std::ptr::copy_nonoverlapping(&cb as *const FxCb as *const u8, map.pData as *mut u8, std::mem::size_of::<FxCb>());
                ctx.Unmap(&pipe.cb, 0);
            }
            ctx.OMSetRenderTargets(Some(&[Some(self.rt.rtv.clone())]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: q.x, TopLeftY: q.y, Width: q.w, Height: q.h, MinDepth: 0.0, MaxDepth: 1.0 }]));
            ctx.RSSetState(&gpu.glass.rast);
            ctx.OMSetBlendState(&gpu.glass.blend, None, 0xffffffff);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.IASetInputLayout(None);
            ctx.VSSetShader(&pipe.vs, None);
            ctx.PSSetShader(&fx.ps, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(pipe.cb.clone())]));
            ctx.PSSetShaderResources(0, Some(&[bd.srv.clone(), tex.cloned()]));
            ctx.PSSetSamplers(0, Some(&[Some(gpu.glass.smp.clone()), Some(gpu.glass.smp.clone())]));
            ctx.Draw(3, 0);
            ctx.PSSetShaderResources(0, Some(&[None, None]));
            ctx.OMSetRenderTargets(None, None);
        }
        drop(bd);
        unsafe { self.dc().BeginDraw() };
    }

    /// Only the soft shadow of a rounded rect (no glass).
    pub fn shadow(&mut self, r: R, radius: f32, alpha: f32, blur: f32, dy: f32) {
        let g = Glass { radius, shadow: alpha, shadow_blur: blur, shadow_y: dy, ..Glass::new(radius) };
        self.glass_mode(r, &g, 1.0);
    }
    fn glass_mode(&mut self, r: R, g: &Glass, mode: f32) {
        // same as glass() but with the mode flag (shadow only)
        let gpu = self.gpu;
        let s = self.s;
        let mut m = Matrix3x2::default();
        unsafe { self.dc().GetTransform(&mut m) };
        let r = R::new(r.x * m.M11 + m.M31, r.y * m.M22 + m.M32, r.w * m.M11, r.h * m.M22);
        unsafe {
            let _ = self.dc().EndDraw(None, None);
        }
        let margin = (g.shadow_blur * 1.5 + g.shadow_y.abs()) * s + 2.0;
        let px = R::new(r.x * s, r.y * s, r.w * s, r.h * s);
        let quad = R::new(px.x - margin, px.y - margin, px.w + margin * 2.0, px.h + margin * 2.0);
        let cb = GlassCb {
            rect: [px.x, px.y, px.w, px.h],
            quad: [quad.x, quad.y, quad.w, quad.h],
            target: [self.pw as f32, self.ph as f32, 1.0 / self.pw as f32, 1.0 / self.ph as f32],
            map: [0.0, 0.0, 1.0, 1.0],
            a: [g.radius * s, 1.0, 0.0, 0.0],
            b: [0.0, 0.0, self.alpha, mode],
            tint: [0.0; 4],
            shadow: [g.shadow, g.shadow_blur * s, g.shadow_y * s, 0.0],
            ptr: [0.0, 0.0, 0.0, s],
            c: [0.0; 4],
        };
        unsafe {
            let ctx = &gpu.ctx;
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            if ctx.Map(&gpu.glass.cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut map)).is_ok() {
                std::ptr::copy_nonoverlapping(&cb as *const GlassCb as *const u8, map.pData as *mut u8, std::mem::size_of::<GlassCb>());
                ctx.Unmap(&gpu.glass.cb, 0);
            }
            ctx.OMSetRenderTargets(Some(&[Some(self.rt.rtv.clone())]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: self.pw as f32, Height: self.ph as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            ctx.RSSetState(&gpu.glass.rast);
            ctx.OMSetBlendState(&gpu.glass.blend, None, 0xffffffff);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.IASetInputLayout(None);
            ctx.VSSetShader(&gpu.glass.vs, None);
            ctx.PSSetShader(&gpu.glass.ps, None);
            ctx.VSSetConstantBuffers(0, Some(&[Some(gpu.glass.cb.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(gpu.glass.cb.clone())]));
            ctx.Draw(4, 0);
            ctx.OMSetRenderTargets(None, None);
        }
        unsafe { self.dc().BeginDraw() };
    }
}

/// The perspective of image_tilt, for row vectors: to the middle, turn, project, back.
fn tilt(r: R, rx: f32, ry: f32) -> windows_numerics::Matrix4x4 {
    let (cx, cy) = (r.cx(), r.cy());
    let d = r.w.max(r.h).max(1.0) * 3.2;
    let (sx, kx) = rx.sin_cos();
    let (sy, ky) = ry.sin_cos();
    // a point (x, y, 0) from the middle -> x' = x ky, y' = y kx + x sx sy, z' = y sx - x sy kx
    // (away from the eye), then w = 1 + z' / d
    let (xx, xy, xz) = (ky, sx * sy, sy * kx);
    let (yy, yz) = (kx, sx);
    let (wx, wy) = (xz / d, -yz / d);
    windows_numerics::Matrix4x4 {
        M11: xx + cx * wx,
        M12: xy + cy * wx,
        M13: 0.0,
        M14: wx,
        M21: cx * wy,
        M22: yy + cy * wy,
        M23: 0.0,
        M24: wy,
        M31: 0.0,
        M32: 0.0,
        M33: 1.0,
        M34: 0.0,
        M41: cx - cx * (xx + cx * wx) - cy * cx * wy,
        M42: cy - cx * (xy + cy * wx) - cy * (yy + cy * wy),
        M43: 0.0,
        M44: 1.0 - cx * wx - cy * wy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(m: &windows_numerics::Matrix4x4, x: f32, y: f32) -> (f32, f32) {
        let w = x * m.M14 + y * m.M24 + m.M44;
        ((x * m.M11 + y * m.M21 + m.M41) / w, (x * m.M12 + y * m.M22 + m.M42) / w)
    }

    #[test]
    fn a_tilt_keeps_the_middle_and_shrinks_the_far_side() {
        let r = R::new(40.0, 20.0, 100.0, 100.0);
        let m = tilt(r, 0.0, 0.0);
        for (x, y) in [(40.0, 20.0), (140.0, 120.0), (90.0, 70.0)] {
            let (a, b) = project(&m, x, y);
            assert!((a - x).abs() < 0.01 && (b - y).abs() < 0.01, "{a} {b}");
        }
        let m = tilt(r, 0.2, 0.3);
        let (a, b) = project(&m, 90.0, 70.0);
        assert!((a - 90.0).abs() < 0.01 && (b - 70.0).abs() < 0.01, "{a} {b}");
        // turned by ry the right edge is further away: shorter than the left one
        let m = tilt(r, 0.0, 0.3);
        let len = |x: f32| project(&m, x, 120.0).1 - project(&m, x, 20.0).1;
        assert!(len(140.0) < 98.0 && len(40.0) > 102.0, "{} {}", len(140.0), len(40.0));
        // tipped by rx the top edge is further away
        let m = tilt(r, 0.3, 0.0);
        let len = |y: f32| project(&m, 140.0, y).0 - project(&m, 40.0, y).0;
        assert!(len(20.0) < 98.0 && len(120.0) > 102.0, "{} {}", len(20.0), len(120.0));
    }

    #[test]
    fn an_effect_draws_into_its_rectangle() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let gpu = Gpu::new().unwrap();
        // red to the right, half see-through; the parameter is its blue
        let fx = gpu.effect("float4 fx(float2 uv, float2 p) { return float4(uv.x, 0, P[0].x, 1) * .5; }").unwrap();
        let off = gpu.offscreen(64, 32).unwrap();
        gpu.paint(&off.rt, 64, 32, (0.0, 0.0), 1.0, true, &mut |p| {
            p.fill(R::new(0.0, 0.0, 64.0, 32.0), C::white(1.0));
            p.effect(R::new(16.0, 8.0, 32.0, 16.0), &fx, &[[1.0, 0.0, 0.0, 0.0]], None);
        });
        let px = off.read(&gpu);
        let at = |x: usize, y: usize| { let i = (y * 64 + x) * 4; [px[i], px[i + 1], px[i + 2], px[i + 3]] };
        assert_eq!(at(4, 16), [255, 255, 255, 255]);
        let (l, r) = (at(17, 16), at(46, 16));
        assert!(l[0] > 250 && (120..=136).contains(&l[1]) && l[2] < 150 && l[3] == 255, "{l:?}");
        assert!(r[0] > 250 && (120..=136).contains(&r[1]) && r[2] > 235, "{r:?}");
    }
}

fn mul(a: &Matrix3x2, b: &Matrix3x2) -> Matrix3x2 {
    Matrix3x2 {
        M11: a.M11 * b.M11 + a.M12 * b.M21,
        M12: a.M11 * b.M12 + a.M12 * b.M22,
        M21: a.M21 * b.M11 + a.M22 * b.M21,
        M22: a.M21 * b.M12 + a.M22 * b.M22,
        M31: a.M31 * b.M11 + a.M32 * b.M21 + b.M31,
        M32: a.M31 * b.M12 + a.M32 * b.M22 + b.M32,
    }
}
