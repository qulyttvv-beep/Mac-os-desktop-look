// App icons in relief: what icons.rs normalizes, lit and shaded as solid objects.
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use crate::util::WStr;

unsafe fn bitmap_pixels(hb: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    let mut bm = BITMAP::default();
    GetObjectW(hb.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as _));
    let (w, h) = (bm.bmWidth.max(1) as u32, bm.bmHeight.abs().max(1) as u32);
    let hdc = GetDC(None);
    let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
    let mut px = vec![0u8; (w * h * 4) as usize];
    let ok = GetDIBits(hdc, hb, 0, h, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS) != 0;
    ReleaseDC(None, hdc);
    ok.then_some((w, h, px))
}

unsafe fn factory(name: &str, size: i32, flags: SIIGBF) -> Option<(u32, u32, Vec<u8>)> {
    let n = WStr::new(name);
    let f: IShellItemImageFactory = SHCreateItemFromParsingName(n.pcwstr(), None).ok()?;
    let hb = f.GetImage(SIZE { cx: size, cy: size }, flags).ok()?;
    let r = bitmap_pixels(hb);
    let _ = DeleteObject(hb.into());
    r
}

pub fn cli(args: &[String]) -> bool {
    if let Some(i) = args.iter().position(|a| a == "--icons-dump") {
        let out = std::path::PathBuf::from(args.get(i + 1).cloned().unwrap_or_else(|| ".".into()));
        let _ = std::fs::create_dir_all(&out);
        let gpu = crate::gfx::Gpu::new().unwrap();
        let idx = super::apps::read_index();
        let mut list = String::new();
        let mut raws: Vec<(String, Option<crate::gfx::Image>)> = vec![];
        for (n, a) in idx.iter().enumerate() {
            let store = a.icon_src.starts_with("shell:");
            unsafe {
                let j = super::icons::jumbo(&a.icon_src);
                let f = factory(&a.icon_src, 256, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK);
                let g = factory(&a.icon_src, 256, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK | SIIGBF_ICONBACKGROUND);
                let d = |x: &Option<(u32, u32, Vec<u8>)>| {
                    x.as_ref().map(|(w, h, p)| {
                        let (mut x0, mut y0, mut x1, mut y1, mut semi, mut over) = (*w, *h, 0, 0, 0, 0);
                        for y in 0..*h { for x in 0..*w { let i = ((y * w + x) * 4) as usize; let a = p[i + 3]; if a > 8 { x0 = x0.min(x); x1 = x1.max(x); y0 = y0.min(y); y1 = y1.max(y); if a < 250 { semi += 1; if p[i].max(p[i + 1]).max(p[i + 2]) > a { over += 1; } } } } }
                        format!("{w}x{h} box {x0},{y0}..{x1},{y1} semi {semi} over {over}")
                    }).unwrap_or("-".into())
                };
                list += &format!("{n:03} {} store {store}\n     jumbo {}\n     fact {}\n     bg {}\n", a.name, d(&j), d(&f), d(&g));
                raws.push((format!("{n} {}", a.name), j.as_ref().and_then(|(w, h, p)| {
                    // cropped to what is there, premultiplied
                    let (mut x0, mut y0, mut x1, mut y1) = (*w, *h, 0, 0);
                    for y in 0..*h { for x in 0..*w { if p[((y * w + x) * 4 + 3) as usize] > 8 { x0 = x0.min(x); x1 = x1.max(x); y0 = y0.min(y); y1 = y1.max(y); } } }
                    if x1 < x0 { return None; }
                    let (cw, ch) = (x1 - x0 + 1, y1 - y0 + 1);
                    let mut q = vec![0u8; (cw * ch * 4) as usize];
                    for y in 0..ch { for x in 0..cw { let i = (((y + y0) * w + x + x0) * 4) as usize; let o = ((y * cw + x) * 4) as usize; let a = p[i + 3] as u32; for k in 0..3 { q[o + k] = ((p[i + k] as u32 * a + 127) / 255) as u8; } q[o + 3] = a as u8; } }
                    gpu.image_from_pixels(cw, ch, &q)
                })));
                for (k, v) in [("j", &j), ("f", &f), ("g", &g)] {
                    if let Some((w, h, p)) = v {
                        let _ = crate::gfx::save_png(&gpu.wic, &out.join(format!("{n:03}{k}.png")), *w, *h, p, k != "j");
                    }
                }
            }
        }
        let _ = std::fs::write(out.join("list.txt"), list);
        use crate::gfx::{Align, C, R};
        for (k, part) in raws.chunks(60).enumerate() {
            let (w, h) = (1560u32, 1020u32);
            let Ok(off) = gpu.offscreen(w, h) else { continue };
            gpu.paint(&off.rt, w, h, (0.0, 0.0), 1.0, false, &mut |p| {
                p.fill(R::new(0.0, 0.0, w as f32, h as f32), C::hex("#8f98a6"));
                for (i, (name, img)) in part.iter().enumerate() {
                    let (x, y) = ((i % 10) as f32 * 156.0 + 14.0, (i / 10) as f32 * 170.0 + 8.0);
                    if let Some(img) = img {
                        let k = (128.0 / img.w.max(img.h) as f32).min(1.0);
                        let (iw, ih) = (img.w as f32 * k, img.h as f32 * k);
                        p.image(img, R::new(x + 64.0 - iw / 2.0, y + 64.0 - ih / 2.0, iw, ih), 1.0);
                    }
                    p.text_al(name, x - 10.0, y + 134.0, 11.5, 500, C::black(0.95), 148.0, Align::Center);
                }
            });
            let px = off.read(&gpu);
            let _ = crate::gfx::save_png(&gpu.wic, &out.join(format!("raw{k}.png")), w, h, &px, true);
        }
        return true;
    }
    false
}
