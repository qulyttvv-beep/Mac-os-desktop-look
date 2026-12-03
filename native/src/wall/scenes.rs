// The 3D wallpapers: each one full-screen shader that ray-marches its world (scenes/*.hlsl),
// as one panorama over every display. The camera keeps moving through a world made from
// hashed integer cells; its position is kept in f64 here and handed over split into whole
// and fractional parts (see common.hlsl), so the picture never repeats and never loses
// precision however long it runs. Phases of waves and of the cave's path are worked out
// here too, in f64, for the same reason.
use windows::core::Result;
use windows::Win32::Graphics::Direct3D11::*;

use super::gpu;

pub const COMMON: &str = include_str!("scenes/common.hlsl");

/// (id, title, source)
pub const SCENES: [(&str, &str, &str); 5] = [
    ("space", "Space", include_str!("scenes/space.hlsl")),
    ("islands", "Islands", include_str!("scenes/islands.hlsl")),
    ("city", "Neon City", include_str!("scenes/city.hlsl")),
    ("cave", "Crystal Cave", include_str!("scenes/cave.hlsl")),
    ("ocean", "Ocean", include_str!("scenes/ocean.hlsl")),
];

pub fn is_scene(id: &str) -> bool {
    SCENES.iter().any(|s| s.0 == id)
}

/// Compile every world's shader into the disk cache (gpu::compile keeps them), on a quiet
/// thread: the first pick of a world then starts at once, instead of the wallpaper standing
/// still for the seconds the compiler takes (up to ~6 s for the cave).
pub fn warm_cache() {
    unsafe {
        use windows::Win32::System::Threading::*;
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
    for (_, _, src) in SCENES {
        let _ = gpu::compile(&format!("{COMMON}\n{src}"), "ps", "ps_5_0");
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Cb {
    r: [f32; 4],
    t: [f32; 4],
    cf: [f32; 4],
    ci: [i32; 4],
    o: [f32; 4],
    ph: [[f32; 4]; 4],
    sk: [f32; 4],
    wv: [[f32; 4]; 16],
}

/// An ocean wave: direction, wave number, amplitude, angular speed.
struct Wave {
    dir: (f64, f64),
    k: f64,
    amp: f64,
    w: f64,
}

pub struct Scene {
    pub id: &'static str,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    noise: ID3D11ShaderResourceView,
    wrap: ID3D11SamplerState,
    pos: [f64; 3],
    heading: f64,
    loud: f32,
    seed: i32,
    waves: Vec<Wave>,
}

const TAU: f64 = std::f64::consts::TAU;

/// The cave's centre line, x and y at depth z (the shader has the same sum, from phases).
const CAVE: [(f64, f64, f64); 4] = [(9.0, 0.031, 0.0), (4.0, 0.067, 1.3), (3.5, 0.023, 0.7), (1.5, 0.051, 0.0)];
fn cave_xy(z: f64) -> (f64, f64) {
    let s = |i: usize| CAVE[i].0 * (CAVE[i].1 * z + CAVE[i].2).sin();
    (s(0) + s(1), s(2) + s(3))
}

/// Sun elevation and azimuth from the local time (stylized: up about 7 to 18 h), and the
/// time of day 0..1.
fn sun_now() -> (f32, f32, f32) {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let h = st.wHour as f64 + st.wMinute as f64 / 60.0 + st.wSecond as f64 / 3600.0;
    let el = 0.75 * (TAU * (h - 12.5) / 24.0).cos() - 0.12;
    let az = std::f64::consts::PI * (h - 12.5) / 12.0 * 0.9;
    (el as f32, az as f32, (h / 24.0) as f32)
}

/// The shaders' noise: 32^3 random values, sampled with trilinear filtering and wrapping.
fn noise_tex(g: &gpu::G, rng: &mut crate::util::Rng) -> Result<(ID3D11ShaderResourceView, ID3D11SamplerState)> {
    const N: u32 = 32;
    let data: Vec<u8> = (0..N * N * N).map(|_| (rng.f() * 255.0) as u8).collect();
    unsafe {
        let desc = D3D11_TEXTURE3D_DESC {
            Width: N,
            Height: N,
            Depth: N,
            MipLevels: 1,
            Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8_UNORM,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let init = D3D11_SUBRESOURCE_DATA { pSysMem: data.as_ptr() as _, SysMemPitch: N, SysMemSlicePitch: N * N };
        let mut tex = None;
        g.dev.CreateTexture3D(&desc, Some(&init), Some(&mut tex))?;
        let mut srv = None;
        g.dev.CreateShaderResourceView(&tex.unwrap(), None, Some(&mut srv))?;
        let a = D3D11_TEXTURE_ADDRESS_WRAP;
        let mut s = None;
        g.dev.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: a, AddressV: a, AddressW: a, MaxLOD: f32::MAX, ..Default::default() }, Some(&mut s))?;
        Ok((srv.unwrap(), s.unwrap()))
    }
}

impl Scene {
    pub fn new(g: &gpu::G, id: &str) -> Result<Scene> {
        let (sid, _, src) = SCENES.iter().find(|s| s.0 == id).copied().unwrap_or(SCENES[0]);
        let ps = g.ps(&format!("{COMMON}\n{src}"), "ps")?;
        let cb = g.cb(std::mem::size_of::<Cb>())?;
        // a new world each time the scene is picked (and on each start)
        let seed = (crate::util::Rng::new().next_u64() & 0x7fff_ffff) as i32;
        let mut rng = crate::util::Rng::new();
        let mut waves = vec![];
        let wind = rng.f() as f64 * TAU;
        for i in 0..12 {
            let lambda = 70.0 * 0.72f64.powi(i) * (0.85 + 0.3 * rng.f() as f64);
            let a = wind + (rng.f() as f64 - 0.5) * 1.6 * (0.4 + i as f64 * 0.06);
            let k = TAU / lambda;
            waves.push(Wave { dir: (a.sin(), a.cos()), k, amp: lambda * 0.011 * (0.7 + 0.6 * rng.f() as f64), w: (9.81 * k).sqrt() });
        }
        let (noise, wrap) = noise_tex(g, &mut rng)?;
        Ok(Scene { id: sid, ps, cb, noise, wrap, pos: [0.0, 0.0, 0.0], heading: 0.0, loud: 0.0, seed, waves })
    }

    fn camera(&mut self, t: f64, dt: f64, cb: &mut Cb) -> (f64, f64, f64) {
        let (yaw, pitch, roll);
        match self.id {
            "space" => {
                self.pos[2] += 5.0 * dt;
                self.pos[0] = 35.0 * (0.009 * t).sin() + 18.0 * (0.0041 * t + 1.0).sin();
                self.pos[1] = 22.0 * (0.0063 * t + 2.0).sin();
                yaw = 0.28 * (0.0023 * t).sin();
                pitch = 0.08 * (0.0031 * t).sin();
                roll = 0.07 * (0.0017 * t).sin();
            }
            "islands" => {
                self.heading = 0.6 * (0.0013 * t).sin() + 0.35 * (0.00071 * t + 2.0).sin();
                self.pos[0] += self.heading.sin() * 3.2 * dt;
                self.pos[2] += self.heading.cos() * 3.2 * dt;
                self.pos[1] = 14.0 + 4.0 * (0.004 * t).sin();
                yaw = self.heading;
                pitch = -0.12 + 0.05 * (0.003 * t).sin();
                roll = 0.03 * (0.002 * t).sin();
            }
            "city" => {
                self.pos[2] += 14.0 * dt;
                self.pos[0] = 3.0 * (0.05 * t).sin();
                self.pos[1] = 44.0 + 8.0 * (0.013 * t).sin();
                yaw = 0.12 * (0.011 * t).sin();
                pitch = -0.2 + 0.04 * (0.007 * t).sin();
                roll = 0.04 * (0.02 * t).sin();
            }
            "cave" => {
                self.pos[2] += 2.6 * dt;
                let z = self.pos[2];
                let (x, y) = cave_xy(z);
                let (x2, y2) = cave_xy(z + 1.0);
                self.pos[0] = x;
                self.pos[1] = y + 0.6 * (0.21 * t).sin();
                yaw = (x2 - x).atan();
                pitch = (y2 - y).atan() * 0.8;
                roll = 0.1 * (0.01 * t).sin();
                let ph = |i: usize| ((CAVE[i].1 * z + CAVE[i].2) % TAU) as f32;
                cb.ph[0] = [ph(0), ph(1), ph(2), ph(3)];
            }
            _ => {
                // ocean
                self.heading = 0.2 * (0.0007 * t).sin();
                self.pos[0] += self.heading.sin() * 2.0 * dt;
                self.pos[2] += self.heading.cos() * 2.0 * dt;
                self.pos[1] = 4.2;
                yaw = self.heading + 0.15 * (0.002 * t).sin();
                pitch = -0.05 + 0.01 * (0.3 * t).sin();
                roll = 0.01 * (0.4 * t).sin();
                for (i, wv) in self.waves.iter().enumerate() {
                    let phase = (wv.k * (wv.dir.0 * self.pos[0] + wv.dir.1 * self.pos[2]) - wv.w * t) % TAU;
                    cb.ph[i / 4][i % 4] = phase as f32;
                    cb.wv[i] = [wv.dir.0 as f32, wv.dir.1 as f32, wv.k as f32, wv.amp as f32];
                }
            }
        }
        (yaw, pitch, roll)
    }

    /// How much smaller than the other worlds this one renders (the costly ones).
    pub fn res_factor(&self) -> f32 {
        match self.id {
            "cave" => 0.75,
            "islands" => 0.9,
            _ => 1.0,
        }
    }

    /// A fixed world (for timings that compare between builds).
    pub fn reseed(&mut self, seed: i32) {
        self.seed = seed;
    }

    /// Move the camera without drawing (to fly ahead in previews).
    pub fn frame_cam(&mut self, t: f64, dt: f32) {
        let mut cb = Cb::default();
        self.camera(t, dt as f64, &mut cb);
    }

    /// Render the scene at time t (seconds of wallpaper time) into rtv (w x h).
    pub fn frame(&mut self, g: &gpu::G, t: f64, dt: f32, audio: [f32; 3], rtv: &ID3D11RenderTargetView, w: u32, h: u32) {
        let dt = dt.clamp(0.0, 0.1) as f64;
        let level = (audio[0] * 0.6 + audio[1] * 0.3 + audio[2] * 0.1).clamp(0.0, 2.0);
        self.loud += (level - self.loud) * (1.0 - (-dt as f32 * 6.0).exp());
        let (el, az, day) = sun_now();
        let mut cb = Cb::default();
        let aspect = w as f32 / h.max(1) as f32;
        let fov = (aspect * 0.68).clamp(1.1, 2.45);
        cb.r = [w as f32, h as f32, aspect, fov];
        cb.t = [(t % 4096.0) as f32, el, az, audio[0].min(2.0)];
        cb.sk = [day, (t * 1.6 % 65536.0) as f32, (t * 0.7 % 65536.0) as f32, 0.0];
        let (yaw, pitch, roll) = self.camera(t, dt, &mut cb);
        // the cave and the ocean pass the camera's x/y as a small offset (their shaders are
        // built around it), the travelling scenes split every axis
        let split = |v: f64| -> (i32, f32) {
            let w = v.floor();
            (w as i32, (v - w) as f32)
        };
        if self.id == "cave" {
            let (zi, zf) = split(self.pos[2]);
            cb.ci = [0, 0, zi, self.seed];
            cb.cf = [self.pos[0] as f32, self.pos[1] as f32, zf, self.loud];
        } else {
            let (xi, xf) = split(self.pos[0]);
            let (yi, yf) = split(self.pos[1]);
            let (zi, zf) = split(self.pos[2]);
            cb.ci = [xi, yi, zi, self.seed];
            cb.cf = [xf, yf, zf, self.loud];
        }
        // the ocean's summed wave height bounds its ray search
        let hmax: f64 = if self.id == "ocean" { self.waves.iter().map(|w| w.amp).sum() } else { 0.0 };
        cb.o = [yaw as f32, pitch as f32, roll as f32, hmax as f32];
        g.upload(&self.cb, &cb);
        unsafe { g.ctx.PSSetSamplers(2, Some(&[Some(self.wrap.clone())])) };
        g.pass(&self.ps, rtv, w, h, &[&self.noise], &[&self.cb], &g.blend_none, 1.0);
    }
}
