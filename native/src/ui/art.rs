// The shell's own icons (Finder, Launchpad, Trash, ...), rendered in 3D.
use std::path::{Path, PathBuf};

use windows::core::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::wall::gpu::{Tex, G};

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
unsafe fn timed(g: &G, f: &mut dyn FnMut()) -> f32 {
    let q = |k: D3D11_QUERY| -> Option<ID3D11Query> {
        let mut q = None;
        g.dev.CreateQuery(&D3D11_QUERY_DESC { Query: k, MiscFlags: 0 }, Some(&mut q)).ok()?;
        q
    };
    let (Some(dj), Some(a), Some(b)) = (q(D3D11_QUERY_TIMESTAMP_DISJOINT), q(D3D11_QUERY_TIMESTAMP), q(D3D11_QUERY_TIMESTAMP)) else {
        f();
        return 0.0;
    };
    g.ctx.Begin(&dj);
    g.ctx.End(&a);
    f();
    g.ctx.End(&b);
    g.ctx.End(&dj);
    g.ctx.Flush();
    let t0 = std::time::Instant::now();
    let mut d = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
    while g.ctx.GetData(&dj, Some(&mut d as *mut _ as _), std::mem::size_of_val(&d) as u32, 0) != Ok(()) || d.Frequency == 0 {
        if t0.elapsed().as_secs() > 5 {
            return 1000.0;
        }
        std::thread::sleep(std::time::Duration::from_micros(300));
    }
    let (mut ta, mut tb) = (0u64, 0u64);
    let _ = g.ctx.GetData(&a, Some(&mut ta as *mut _ as _), 8, 0);
    let _ = g.ctx.GetData(&b, Some(&mut tb as *mut _ as _), 8, 0);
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

/// The light maps of sys/relief.rs: averages, not colours for the screen.
fn finish_light(sum: &[[f32; 4]], samples: f32) -> Vec<u8> {
    let n = BIG / 256;
    let mut out = vec![255u8; 256 * 256 * 4];
    for y in 0..256 {
        for x in 0..256 {
            let mut a = [0f32; 4];
            for j in 0..n {
                for i in 0..n {
                    let s = sum[(y * n + j) * BIG + x * n + i];
                    for c in 0..4 {
                        a[c] += s[c] / samples / (n * n) as f32;
                    }
                }
            }
            let o = (y * 256 + x) * 4;
            let k = a[2].max(1e-4);
            out[o] = (a[2] * 255.0 + 0.5) as u8;
            out[o + 1] = ((a[1] / k).sqrt().min(1.0) * 255.0 + 0.5) as u8;
            out[o + 2] = ((a[0] / k * 0.5).min(1.0) * 255.0 + 0.5) as u8;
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
                        let ms = unsafe { timed(&g, &mut || g.pass(&ps, &pair[1].rtv, t, t, &[&pair[0].srv], &[&cb], &g.blend_none, 1.0)) };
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
        let px = if key.starts_with("light") { finish_light(&sum, samples as f32) } else { finish(&sum, samples as f32) };
        let ok = crate::gfx::save_png(&wic, &out.join(format!("{key}.png")), 256, 256, &px, true).is_ok();
        crate::log!("[art] {key}: {} compile {compiled:.1} s, {samples} samples in {:.1} s ({passes} passes, GPU {:.1} s, longest {worst:.1} ms)", if ok { "ok" } else { "not written" }, t0.elapsed().as_secs_f32(), busy / 1000.0);
    }
    Ok(())
}

/// All baked icons of a folder on one sheet, big and at the sizes they are used at.
fn bake_sheet(dir: &Path, keys: Option<&str>) {
    use crate::gfx::*;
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
    false
}
