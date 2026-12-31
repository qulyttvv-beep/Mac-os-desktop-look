// A thin layer over D3D11 for the wallpaper scenes: render targets, full-screen passes,
// constant buffers. The wallpaper has its own device on its own thread, so a busy UI never
// costs it a frame.
use windows::core::*;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::Fxc::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::util::log_line;

pub const HEADER: &str = r#"
struct VO { float4 pos : SV_Position; float2 uv : TEXCOORD0; };
SamplerState lin : register(s0);
SamplerState pnt : register(s1);
float hash11(float p) { p = frac(p * .1031); p *= p + 33.33; p *= p + p; return frac(p); }
float hash12(float2 p) { float3 p3 = frac(float3(p.xyx) * .1031); p3 += dot(p3, p3.yzx + 33.33); return frac((p3.x + p3.y) * p3.z); }
float2 hash22(float2 p) { float3 p3 = frac(float3(p.xyx) * float3(.1031, .1030, .0973)); p3 += dot(p3, p3.yzx + 33.33); return frac((p3.xx + p3.yz) * p3.zy); }
float3 hash33(float3 p3) { p3 = frac(p3 * float3(.1031, .1030, .0973)); p3 += dot(p3, p3.yxz + 33.33); return frac((p3.xxy + p3.yxx) * p3.zyx); }
float vnoise(float2 p) {
  float2 i = floor(p), f = frac(p); float2 u = f * f * (3. - 2. * f);
  return lerp(lerp(hash12(i), hash12(i + float2(1, 0)), u.x), lerp(hash12(i + float2(0, 1)), hash12(i + float2(1, 1)), u.x), u.y);
}
float fbm(float2 p) { float v = 0., a = .5; for (int i = 0; i < 5; i++) { v += a * vnoise(p); p = float2(1.6 * p.x - 1.2 * p.y, 1.2 * p.x + 1.6 * p.y); a *= .5; } return v; }
float3 aces(float3 x) { return saturate((x * (2.51 * x + .03)) / (x * (2.43 * x + .59) + .14)); }
VO vsFull(uint id : SV_VertexID) {
  float2 p = float2((id << 1) & 2, id & 2);
  VO o; o.pos = float4(p * float2(2, -2) + float2(-1, 1), 0, 1); o.uv = p; return o;
}
"#;

pub struct Tex {
    pub tex: ID3D11Texture2D,
    pub rtv: ID3D11RenderTargetView,
    pub srv: ID3D11ShaderResourceView,
    pub w: u32,
    pub h: u32,
}

pub struct G {
    pub dev: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub vs_full: ID3D11VertexShader,
    lin: ID3D11SamplerState,
    pnt: ID3D11SamplerState,
    pub blend_none: ID3D11BlendState,
    pub blend_add: ID3D11BlendState,
    pub blend_mul: ID3D11BlendState,
    rast: ID3D11RasterizerState,
}

fn cache_file(full: &str, entry: &str, target: &str) -> std::path::PathBuf {
    let mut hsh: u64 = 0xcbf29ce484222325;
    for b in full.bytes().chain(entry.bytes()).chain(target.bytes()).chain(b"v1".iter().copied()) {
        hsh ^= b as u64;
        hsh = hsh.wrapping_mul(0x100000001b3);
    }
    crate::util::data_dir().join("shaders").join(format!("{hsh:016x}.cso"))
}

/// The bytecode of a shader if it was compiled before.
pub fn cached(src: &str, entry: &str, target: &str) -> Option<Vec<u8>> {
    std::fs::read(cache_file(&format!("{HEADER}\n{src}"), entry, target)).ok().filter(|b| !b.is_empty())
}

/// Compiled shader bytecode, cached on disk (compiling the big field shader takes a
/// while; the cache makes every later start instant).
pub fn compile(src: &str, entry: &str, target: &str) -> Result<Vec<u8>> {
    if let Some(b) = cached(src, entry, target) {
        return Ok(b);
    }
    let full = format!("{HEADER}
{src}");
    let dir = crate::util::data_dir().join("shaders");
    let path = cache_file(&full, entry, target);
    let t0 = std::time::Instant::now();
    unsafe {
        let mut code = None;
        let mut err = None;
        let e = crate::gfx::WStrA::new(entry);
        let t = crate::gfx::WStrA::new(target);
        let r = D3DCompile(full.as_ptr() as _, full.len(), PCSTR::null(), None, None, e.p(), t.p(), D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, Some(&mut err));
        if let Err(x) = r {
            if let Some(err) = err {
                let msg = std::slice::from_raw_parts(err.GetBufferPointer() as *const u8, err.GetBufferSize());
                log_line(&format!("[wall] shader {entry}: {}", String::from_utf8_lossy(msg)));
            }
            return Err(x);
        }
        let bytes = crate::gfx::blob_bytes(&code.unwrap()).to_vec();
        let ms = t0.elapsed().as_millis();
        if ms > 300 {
            log_line(&format!("[wall] shader {entry} compiled in {ms} ms"));
        }
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(&path, &bytes);
        Ok(bytes)
    }
}

impl G {
    pub fn new() -> Result<G> {
        unsafe {
            let mut dev = None;
            let mut ctx = None;
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
            // No driver worker thread for this device: NVIDIA's (32.0.16.1088) kept ~25 KB of
            // its heap for good about every 1.5 s of Flux, allocated on that thread (blocks of
            // 1552, 1680, 5936 B and more): up to ~1.3 MB a minute for as long as the app ran,
            // on and off as the driver turns the thread on and off. Without it the heap stays
            // flat at the same frame rate.
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS, Some(&levels), D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let dev: ID3D11Device = dev.unwrap();
            let ctx = ctx.unwrap();
            let vsb = compile("", "vsFull", "vs_5_0")?;
            let mut vs = None;
            dev.CreateVertexShader(&vsb, None, Some(&mut vs))?;
            let samp = |f: D3D11_FILTER, addr: D3D11_TEXTURE_ADDRESS_MODE| -> Result<ID3D11SamplerState> {
                let mut s = None;
                dev.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: f, AddressU: addr, AddressV: addr, AddressW: addr, MaxLOD: f32::MAX, ..Default::default() }, Some(&mut s))?;
                Ok(s.unwrap())
            };
            let lin = samp(D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_TEXTURE_ADDRESS_CLAMP)?;
            let pnt = samp(D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_TEXTURE_ADDRESS_CLAMP)?;
            let blend = |enable: bool, src: D3D11_BLEND, dst: D3D11_BLEND, op: D3D11_BLEND_OP| -> Result<ID3D11BlendState> {
                let mut d = D3D11_BLEND_DESC::default();
                d.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                    BlendEnable: enable.into(),
                    SrcBlend: src,
                    DestBlend: dst,
                    BlendOp: op,
                    SrcBlendAlpha: D3D11_BLEND_ONE,
                    DestBlendAlpha: D3D11_BLEND_ONE,
                    BlendOpAlpha: D3D11_BLEND_OP_MAX,
                    RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
                };
                let mut b = None;
                dev.CreateBlendState(&d, Some(&mut b))?;
                Ok(b.unwrap())
            };
            let blend_none = blend(false, D3D11_BLEND_ONE, D3D11_BLEND_ZERO, D3D11_BLEND_OP_ADD)?;
            let blend_add = blend(true, D3D11_BLEND_ONE, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD)?;
            // dst = dst * factor: trails fade in place, no second copy of the picture
            let blend_mul = blend(true, D3D11_BLEND_ZERO, D3D11_BLEND_BLEND_FACTOR, D3D11_BLEND_OP_ADD)?;
            let mut rast = None;
            dev.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: true.into(), ..Default::default() }, Some(&mut rast))?;
            Ok(G { dev, ctx, vs_full: vs.unwrap(), lin, pnt, blend_none, blend_add, blend_mul, rast: rast.unwrap() })
        }
    }

    pub fn tex(&self, w: u32, h: u32, fmt: DXGI_FORMAT) -> Result<Tex> {
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w.max(1),
                Height: h.max(1),
                MipLevels: 1,
                ArraySize: 1,
                Format: fmt,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                ..Default::default()
            };
            let mut tex = None;
            self.dev.CreateTexture2D(&desc, None, Some(&mut tex))?;
            let tex = tex.unwrap();
            let mut rtv = None;
            self.dev.CreateRenderTargetView(&tex, None, Some(&mut rtv))?;
            let mut srv = None;
            self.dev.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
            Ok(Tex { tex, rtv: rtv.unwrap(), srv: srv.unwrap(), w: w.max(1), h: h.max(1) })
        }
    }

    pub fn tex_init(&self, w: u32, h: u32, fmt: DXGI_FORMAT, data: &[u8], pitch: u32) -> Result<Tex> {
        let t = self.tex(w, h, fmt)?;
        unsafe { self.ctx.UpdateSubresource(&t.tex, 0, None, data.as_ptr() as _, pitch, 0) };
        Ok(t)
    }

    pub fn ps(&self, src: &str, entry: &str) -> Result<ID3D11PixelShader> {
        let b = compile(src, entry, "ps_5_0")?;
        let mut ps = None;
        unsafe { self.dev.CreatePixelShader(&b, None, Some(&mut ps))? };
        Ok(ps.unwrap())
    }
    pub fn vs(&self, src: &str, entry: &str) -> Result<ID3D11VertexShader> {
        let b = compile(src, entry, "vs_5_0")?;
        let mut vs = None;
        unsafe { self.dev.CreateVertexShader(&b, None, Some(&mut vs))? };
        Ok(vs.unwrap())
    }

    pub fn cb(&self, size: usize) -> Result<ID3D11Buffer> {
        let mut b = None;
        unsafe {
            self.dev.CreateBuffer(
                &D3D11_BUFFER_DESC { ByteWidth: ((size + 15) / 16 * 16) as u32, Usage: D3D11_USAGE_DYNAMIC, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() },
                None,
                Some(&mut b),
            )?
        };
        Ok(b.unwrap())
    }

    pub fn upload<T: Copy>(&self, cb: &ID3D11Buffer, v: &T) {
        unsafe {
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            if self.ctx.Map(cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m)).is_ok() {
                std::ptr::copy_nonoverlapping(v as *const T as *const u8, m.pData as *mut u8, std::mem::size_of::<T>());
                self.ctx.Unmap(cb, 0);
            }
        }
    }

    fn bind_common(&self, rtv: &ID3D11RenderTargetView, w: u32, h: u32, blend: &ID3D11BlendState, factor: f32) {
        unsafe {
            self.ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            self.ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: w as f32, Height: h as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            self.ctx.RSSetState(&self.rast);
            self.ctx.OMSetBlendState(blend, Some(&[factor, factor, factor, 1.0]), 0xffffffff);
            self.ctx.PSSetSamplers(0, Some(&[Some(self.lin.clone()), Some(self.pnt.clone())]));
            self.ctx.IASetInputLayout(None);
        }
    }

    /// A full-screen pass into `rtv` (w x h).
    pub fn pass(&self, ps: &ID3D11PixelShader, rtv: &ID3D11RenderTargetView, w: u32, h: u32, srvs: &[&ID3D11ShaderResourceView], cbs: &[&ID3D11Buffer], blend: &ID3D11BlendState, factor: f32) {
        unsafe {
            self.bind_common(rtv, w, h, blend, factor);
            self.ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.ctx.VSSetShader(&self.vs_full, None);
            self.ctx.PSSetShader(ps, None);
            let s: Vec<Option<ID3D11ShaderResourceView>> = srvs.iter().map(|x| Some((*x).clone())).collect();
            self.ctx.PSSetShaderResources(0, Some(&s));
            let c: Vec<Option<ID3D11Buffer>> = cbs.iter().map(|x| Some((*x).clone())).collect();
            self.ctx.PSSetConstantBuffers(0, Some(&c));
            self.ctx.Draw(3, 0);
            self.unbind(srvs.len());
        }
    }

    /// Instanced quads (4-vertex strips) with a custom vertex shader.
    pub fn quads(&self, vs: &ID3D11VertexShader, ps: &ID3D11PixelShader, rtv: &ID3D11RenderTargetView, w: u32, h: u32, count: u32, srvs: &[&ID3D11ShaderResourceView], cbs: &[&ID3D11Buffer], blend: &ID3D11BlendState) {
        unsafe {
            self.bind_common(rtv, w, h, blend, 1.0);
            self.ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            self.ctx.VSSetShader(vs, None);
            self.ctx.PSSetShader(ps, None);
            let s: Vec<Option<ID3D11ShaderResourceView>> = srvs.iter().map(|x| Some((*x).clone())).collect();
            self.ctx.VSSetShaderResources(0, Some(&s));
            self.ctx.PSSetShaderResources(0, Some(&s));
            let c: Vec<Option<ID3D11Buffer>> = cbs.iter().map(|x| Some((*x).clone())).collect();
            self.ctx.VSSetConstantBuffers(0, Some(&c));
            self.ctx.PSSetConstantBuffers(0, Some(&c));
            self.ctx.DrawInstanced(4, count, 0, 0);
            let none: Vec<Option<ID3D11ShaderResourceView>> = vec![None; srvs.len()];
            self.ctx.VSSetShaderResources(0, Some(&none));
            self.unbind(srvs.len());
        }
    }

    fn unbind(&self, n: usize) {
        unsafe {
            let none: Vec<Option<ID3D11ShaderResourceView>> = vec![None; n.max(1)];
            self.ctx.PSSetShaderResources(0, Some(&none));
            self.ctx.OMSetRenderTargets(None, None);
        }
    }

    pub fn clear(&self, t: &Tex, c: [f32; 4]) {
        unsafe { self.ctx.ClearRenderTargetView(&t.rtv, &c) };
    }
}

// ------------------------------------------------------------------ post-processing
// Bloom through a small blur pyramid, then the finish: a hint of lens chromatic aberration,
// exposure, ACES tone map, vignette across the whole picture (not per display: no seam),
// and fine grain that also hides banding.
pub const POST_HLSL: &str = r#"
cbuffer PostCb : register(b0) {
  float4 pKnee;   // threshold lo, hi, bloom amount, ca
  float4 pFin;    // exposure, vignette, time, input scale
  float4 pRes;    // out w, h, texel of src x y
  float4 pBg;     // background colour rgb, amount
  float4 pBg2;    // second background colour rgb, drift time
  float4 pFx;     // highlight spill into white
};
Texture2D tSrc : register(t0);
Texture2D tBloom : register(t1);
float4 psPrefilter(VO i) : SV_Target {
  float3 c = tSrc.SampleLevel(lin, i.uv, 0).rgb * pFin.w;
  float br = max(c.r, max(c.g, c.b));
  return float4(c * smoothstep(pKnee.x, pKnee.y, br), 1);
}
float4 psBlur(VO i) : SV_Target {
  float2 t = pRes.zw;
  float4 s = tSrc.SampleLevel(lin, i.uv + t * float2(-1, -1), 0) + tSrc.SampleLevel(lin, i.uv + t * float2(1, -1), 0)
           + tSrc.SampleLevel(lin, i.uv + t * float2(-1, 1), 0) + tSrc.SampleLevel(lin, i.uv + t * float2(1, 1), 0);
  return s * 0.25;
}
float4 psFinal(VO i) : SV_Target {
  float2 d = i.uv - 0.5;
  float2 off = d * pKnee.w;
  float3 c = float3(tSrc.SampleLevel(lin, i.uv + off, 0).r, tSrc.SampleLevel(lin, i.uv, 0).g, tSrc.SampleLevel(lin, i.uv - off, 0).b) * pFin.w;
  // a faint, slowly drifting glow of the palette behind everything (never pure black)
  float n1 = fbm(i.uv * float2(pRes.x / pRes.y, 1.0) * 1.3 + pBg2.w * 0.013);
  float n2 = fbm(i.uv * float2(pRes.x / pRes.y, 1.0) * 0.9 - pBg2.w * 0.009 + 7.3);
  c += (pBg.rgb * n1 * n1 + pBg2.rgb * n2 * n2) * pBg.w;
  float3 b = tBloom.SampleLevel(lin, i.uv, 0).rgb;
  c += b * pKnee.z + b * float3(0.05, 0.0, -0.02) * pKnee.z;
  c *= pFin.x;
  // light too strong for one colour spills into the others: where trails crowd
  // together they burn white-hot, the way bright light does
  float mx = max(c.r, max(c.g, c.b));
  c += max(mx - 0.9, 0.0) * pFx.x;
  c = aces(c);
  c = pow(max(c, 0.0), 1.0 / 2.2);
  float2 v = d * float2(1.0, 1.0);
  c *= 1.0 - pFin.y * dot(v, v) * 1.6;
  c += (hash12(i.pos.xy + frac(pFin.z * 7.0) * 311.0) - 0.5) * (1.4 / 255.0);
  return float4(max(c, 0.0), 1);
}
"#;

pub fn f16(h: u16) -> f32 {
    let s = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = ((h >> 10) & 0x1f) as i32;
    let m = (h & 0x3ff) as f32;
    if e == 0 {
        s * m * (2.0f32).powi(-24)
    } else if e == 31 {
        s * 65504.0
    } else {
        s * (1.0 + m / 1024.0) * (2.0f32).powi(e - 15)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PostCb {
    pub knee: [f32; 4],
    pub fin: [f32; 4],
    pub res: [f32; 4],
    pub bg: [f32; 4],
    pub bg2: [f32; 4],
    pub fx: [f32; 4],
}

pub struct Post {
    pre: ID3D11PixelShader,
    blur: ID3D11PixelShader,
    fin: ID3D11PixelShader,
    cb: ID3D11Buffer,
    levels: Vec<Tex>,
    staging: Option<ID3D11Texture2D>,
    staged: bool,
    pub bloom: f32,
    pub knee: [f32; 2],
    pub ca: f32,
    pub exposure: f32,
    pub vignette: f32,
    pub spill: f32,
}

impl Post {
    pub fn new(g: &G) -> Result<Post> {
        Ok(Post {
            pre: g.ps(POST_HLSL, "psPrefilter")?,
            blur: g.ps(POST_HLSL, "psBlur")?,
            fin: g.ps(POST_HLSL, "psFinal")?,
            cb: g.cb(std::mem::size_of::<PostCb>())?,
            levels: vec![],
            staging: None,
            staged: false,
            bloom: 0.5,
            knee: [0.5, 2.0],
            ca: 0.0012,
            exposure: 1.1,
            vignette: 0.35,
            spill: 0.0,
        })
    }
    pub fn resize(&mut self, g: &G, w: u32, h: u32) {
        self.levels.clear();
        self.staging = None;
        self.staged = false;
        let (mut bw, mut bh) = (w / 2, h / 2);
        for _ in 0..6 {
            if bw <= 4 || bh <= 4 {
                break;
            }
            if let Ok(t) = g.tex(bw, bh, DXGI_FORMAT_R16G16B16A16_FLOAT) {
                self.levels.push(t);
            }
            bw /= 2;
            bh /= 2;
        }
        if let Some(l) = self.levels.last() {
            let d = D3D11_TEXTURE2D_DESC {
                Width: l.w,
                Height: l.h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..Default::default()
            };
            let mut t = None;
            unsafe {
                let _ = g.dev.CreateTexture2D(&d, None, Some(&mut t));
            }
            self.staging = t;
        }
    }

    /// Average brightness of the picture (the smallest blur level) from a copy made
    /// earlier, without waiting for the GPU; then queues the next copy.
    pub fn measure(&mut self, g: &G) -> Option<f32> {
        let (Some(st), Some(l)) = (&self.staging, self.levels.last()) else { return None };
        let mut out = None;
        unsafe {
            if self.staged {
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                if g.ctx.Map(st, 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut m)).is_ok() {
                    let mut sum = 0.0f32;
                    for y in 0..l.h as usize {
                        let row = (m.pData as *const u16).add(y * m.RowPitch as usize / 2);
                        for x in 0..l.w as usize {
                            let r = f16(*row.add(x * 4));
                            let gg = f16(*row.add(x * 4 + 1));
                            let b = f16(*row.add(x * 4 + 2));
                            sum += 0.2126 * r + 0.7152 * gg + 0.0722 * b;
                        }
                    }
                    g.ctx.Unmap(st, 0);
                    self.staged = false;
                    out = Some(sum / (l.w * l.h) as f32);
                } else {
                    return None;
                }
            }
            g.ctx.CopyResource(st, &l.tex);
            self.staged = true;
        }
        out
    }
    /// Bloom from `src` (values scaled by `scale`), kept for finish().
    pub fn bloom(&mut self, g: &G, src: &Tex, scale: f32) {
        if self.levels.is_empty() {
            return;
        }
        let mut cb = PostCb { knee: [self.knee[0], self.knee[1], self.bloom, self.ca], fin: [self.exposure, self.vignette, 0.0, scale], ..Default::default() };
        g.upload(&self.cb, &cb);
        let l0 = &self.levels[0];
        g.pass(&self.pre, &l0.rtv, l0.w, l0.h, &[&src.srv], &[&self.cb], &g.blend_none, 1.0);
        for i in 1..self.levels.len() {
            let (a, b) = (&self.levels[i - 1], &self.levels[i]);
            cb.res = [b.w as f32, b.h as f32, 1.0 / a.w as f32, 1.0 / a.h as f32];
            g.upload(&self.cb, &cb);
            g.pass(&self.blur, &b.rtv, b.w, b.h, &[&a.srv], &[&self.cb], &g.blend_none, 1.0);
        }
        for i in (0..self.levels.len() - 1).rev() {
            let (a, b) = (&self.levels[i + 1], &self.levels[i]);
            cb.res = [b.w as f32, b.h as f32, 1.0 / a.w as f32, 1.0 / a.h as f32];
            g.upload(&self.cb, &cb);
            g.pass(&self.blur, &b.rtv, b.w, b.h, &[&a.srv], &[&self.cb], &g.blend_add, 1.0);
        }
    }
    /// Tone-mapped picture of `src` into `rtv`.
    pub fn finish(&self, g: &G, src: &Tex, scale: f32, rtv: &ID3D11RenderTargetView, w: u32, h: u32, time: f32, bg: [f32; 4], bg2: [f32; 4]) {
        let cb = PostCb {
            knee: [self.knee[0], self.knee[1], if self.levels.is_empty() { 0.0 } else { self.bloom }, self.ca],
            fin: [self.exposure, self.vignette, time, scale],
            res: [w as f32, h as f32, 0.0, 0.0],
            bg,
            bg2: [bg2[0], bg2[1], bg2[2], time],
            fx: [self.spill, 0.0, 0.0, 0.0],
        };
        g.upload(&self.cb, &cb);
        let bloom = self.levels.first().map(|t| &t.srv).unwrap_or(&src.srv);
        g.pass(&self.fin, rtv, w, h, &[&src.srv, bloom], &[&self.cb], &g.blend_none, 1.0);
    }
}
