// App icons: the shell's jumbo icon of an app (shortcut, exe or AppsFolder item),
// normalized to the Dock's squircle and cached as PNG in %APPDATA%\Mac Desktop\icons2 —
// the same files (same names) as the Electron build, so its cache is reused as is.
// Extraction runs on a worker thread; the UI is told when an icon is ready.
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::util::WStr;

pub fn sha1_hex(data: &[u8]) -> String {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

pub fn dir() -> std::path::PathBuf {
    let d = crate::util::data_dir().join("icons2");
    let _ = std::fs::create_dir_all(&d);
    d
}
pub fn file_for(src: &str) -> std::path::PathBuf {
    dir().join(format!("{}.png", sha1_hex(src.to_lowercase().as_bytes())))
}

/// The shell's 256 px icon as straight-alpha BGRA.
pub unsafe fn jumbo(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    let n = WStr::new(name);
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    SHParseDisplayName(n.pcwstr(), None, &mut pidl, 0, None).ok()?;
    if pidl.is_null() {
        return None;
    }
    let mut info = SHFILEINFOW::default();
    let r = SHGetFileInfoW(PCWSTR(pidl as *const u16), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut info), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_SYSICONINDEX | SHGFI_PIDL);
    CoTaskMemFree(Some(pidl as _));
    if r == 0 {
        return None;
    }
    let il: IImageList = SHGetImageList(SHIL_JUMBO as i32).ok()?;
    let hicon = il.GetIcon(info.iIcon, ILD_TRANSPARENT.0).ok()?;
    let res = icon_pixels(hicon);
    let _ = DestroyIcon(hicon);
    res
}

pub unsafe fn icon_pixels(hicon: HICON) -> Option<(u32, u32, Vec<u8>)> {
    let mut ii = ICONINFO::default();
    GetIconInfo(hicon, &mut ii).ok()?;
    let mut bm = BITMAP::default();
    let src = if !ii.hbmColor.is_invalid() { ii.hbmColor } else { ii.hbmMask };
    GetObjectW(src.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as _));
    let (w, h) = (bm.bmWidth.max(1) as u32, bm.bmHeight.max(1) as u32);
    let hdc = GetDC(None);
    let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
    let mut px = vec![0u8; (w * h * 4) as usize];
    let mut ok = false;
    if !ii.hbmColor.is_invalid() {
        ok = GetDIBits(hdc, ii.hbmColor, 0, h, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS) != 0;
        // icons without alpha: take it from the mask
        if ok && px.chunks_exact(4).all(|p| p[3] == 0) {
            let mut mask = vec![0u8; (w * h * 4) as usize];
            if GetDIBits(hdc, ii.hbmMask, 0, h, Some(mask.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS) != 0 {
                for (p, m) in px.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
                    p[3] = if m[0] == 0 { 255 } else { 0 };
                }
            }
        }
    }
    ReleaseDC(None, hdc);
    if !ii.hbmColor.is_invalid() {
        let _ = DeleteObject(ii.hbmColor.into());
    }
    if !ii.hbmMask.is_invalid() {
        let _ = DeleteObject(ii.hbmMask.into());
    }
    if ok {
        Some((w, h, px))
    } else {
        None
    }
}

const CANVAS: usize = 256;
const SHAPE: f32 = 0.92;
const GLYPH: f32 = 0.62;

fn sample(px: &[u8], w: usize, h: usize, x: f32, y: f32) -> [f32; 4] {
    // bilinear, premultiplied
    let x = x - 0.5;
    let y = y - 0.5;
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let mut acc = [0f32; 4];
    for (dx, dy, wt) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
        let xi = x0 as i32 + dx;
        let yi = y0 as i32 + dy;
        if xi < 0 || yi < 0 || xi >= w as i32 || yi >= h as i32 {
            continue;
        }
        let i = (yi as usize * w + xi as usize) * 4;
        let a = px[i + 3] as f32 / 255.0;
        acc[0] += px[i] as f32 / 255.0 * a * wt;
        acc[1] += px[i + 1] as f32 / 255.0 * a * wt;
        acc[2] += px[i + 2] as f32 / 255.0 * a * wt;
        acc[3] += a * wt;
    }
    acc
}

/// |x|^5 + |y|^5 = R^5, as a pseudo distance in px (negative inside).
fn squircle_d(x: f32, y: f32, r: f32) -> f32 {
    let ax = x.abs() / r;
    let ay = y.abs() / r;
    ((ax.powi(5) + ay.powi(5)).powf(0.2) - 1.0) * r
}

/// Bring any icon to the Dock's shape: square-ish opaque icons fill the squircle, others
/// sit on a light (or, for white logos, dark) squircle plate. Premultiplied BGRA out.
pub fn normalize(w: usize, h: usize, px: &[u8]) -> Option<Vec<u8>> {
    let (mut minx, mut miny, mut maxx, mut maxy) = (w, h, 0usize, 0usize);
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if px[(y * w + x) * 4 + 3] > 8 {
                any = true;
                minx = minx.min(x);
                maxx = maxx.max(x);
                miny = miny.min(y);
                maxy = maxy.max(y);
            }
        }
    }
    if !any {
        return None;
    }
    let (bw, bh) = (maxx - minx + 1, maxy - miny + 1);
    let (mut solid, mut lum, mut lum_n) = (0u64, 0f64, 0u64);
    for y in miny..=maxy {
        for x in minx..=maxx {
            let i = (y * w + x) * 4;
            if px[i + 3] > 200 {
                solid += 1;
                lum += (px[i + 2] as f64 * 0.2126 + px[i + 1] as f64 * 0.7152 + px[i] as f64 * 0.0722) / 255.0;
                lum_n += 1;
            }
        }
    }
    let fill = solid as f64 / (bw * bh) as f64;
    let aspect = bw as f64 / bh as f64;
    let avg_lum = if lum_n > 0 { lum / lum_n as f64 } else { 0.0 };
    let side = bw.max(bh) as f32;
    let low_res = side <= 64.0;
    let tile = !low_res && fill > 0.86 && aspect > 0.88 && aspect < 1.14;
    let c = CANVAS as f32 / 2.0;
    let r = CANVAS as f32 * SHAPE / 2.0;
    let mut out = vec![0u8; CANVAS * CANVAS * 4];
    let (s, dw, dh) = if tile {
        let s = (2.0 * r + 2.0) / side;
        (s, bw as f32 * s, bh as f32 * s)
    } else {
        let mut s = CANVAS as f32 * GLYPH / side;
        if low_res {
            s = s.min(2.5);
        }
        (s, bw as f32 * s, bh as f32 * s)
    };
    let dark_plate = avg_lum > 0.82;
    let (top, bottom) = if dark_plate { ([78.0, 72.0, 72.0], [40.0, 36.0, 36.0]) } else { ([255.0, 255.0, 255.0], [234.0, 228.0, 228.0]) }; // BGR
    for y in 0..CANVAS {
        for x in 0..CANVAS {
            // coverage of the squircle (4x4 samples)
            let mut cov = 0.0;
            for sy in 0..4 {
                for sx in 0..4 {
                    let px_ = x as f32 + (sx as f32 + 0.5) / 4.0 - c;
                    let py_ = y as f32 + (sy as f32 + 0.5) / 4.0 - c;
                    if squircle_d(px_, py_, r) <= 0.0 {
                        cov += 1.0 / 16.0;
                    }
                }
            }
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let sxp = minx as f32 + (fx - (c - dw / 2.0)) / s;
            let syp = miny as f32 + (fy - (c - dh / 2.0)) / s;
            let img = if sxp >= minx as f32 - 1.0 && sxp <= maxx as f32 + 2.0 && syp >= miny as f32 - 1.0 && syp <= maxy as f32 + 2.0 { sample(px, w, h, sxp, syp) } else { [0.0; 4] };
            let mut o = [0f32; 4];
            if tile {
                for k in 0..4 {
                    o[k] = img[k] * cov;
                }
            } else {
                let t = ((fy - (c - r)) / (2.0 * r)).clamp(0.0, 1.0);
                for k in 0..3 {
                    o[k] = (top[k] + (bottom[k] - top[k]) * t) / 255.0 * cov;
                }
                o[3] = cov;
                // the logo over the plate
                for k in 0..4 {
                    o[k] = img[k] + o[k] * (1.0 - img[3]);
                }
            }
            // hairline rim
            let d = squircle_d(fx - c, fy - c, r).abs();
            let rim = (1.0 - (d - 0.25).max(0.0) / 0.75).clamp(0.0, 1.0) * (46.0 / 255.0);
            for k in 0..3 {
                o[k] *= 1.0 - rim;
            }
            o[3] = o[3] * (1.0 - rim) + rim;
            let i = (y * CANVAS + x) * 4;
            for k in 0..4 {
                out[i + k] = (o[k].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
    }
    Some(out)
}

pub struct Icons {
    tx: Sender<String>,
    pub done: Arc<Mutex<Vec<String>>>,
    queued: std::collections::HashSet<String>,
    failed: std::collections::HashMap<String, f64>,
}

impl Icons {
    /// `notify`: a window that gets WM_APP+2 when icons are ready.
    pub fn new(notify: HWND) -> Icons {
        let (tx, rx): (Sender<String>, Receiver<String>) = channel();
        let done = Arc::new(Mutex::new(vec![]));
        let d2 = done.clone();
        let n = notify.0 as isize;
        let _ = std::thread::Builder::new().name("icons".into()).stack_size(1 << 20).spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let wic: Option<windows::Win32::Graphics::Imaging::IWICImagingFactory> = CoCreateInstance(&windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok();
            while let Ok(src) = rx.recv() {
                let path = file_for(&src);
                let mut ok = path.exists();
                if !ok {
                    if let (Some((w, h, px)), Some(wic)) = (jumbo(&src), &wic) {
                        if let Some(out) = normalize(w as usize, h as usize, &px) {
                            ok = crate::gfx::save_png(wic, &path, CANVAS as u32, CANVAS as u32, &out, true).is_ok();
                        }
                    }
                }
                d2.lock().unwrap().push(if ok { src } else { format!("!{src}") });
                let _ = PostMessageW(Some(HWND(n as *mut _)), WM_APP + 2, WPARAM(0), LPARAM(0));
            }
        });
        Icons { tx, done, queued: Default::default(), failed: Default::default() }
    }

    /// The PNG for `src` if it is cached; otherwise queues it and returns None.
    pub fn get(&mut self, src: &str) -> Option<std::path::PathBuf> {
        let p = file_for(src);
        if p.exists() {
            return Some(p);
        }
        if self.queued.contains(src) {
            return None;
        }
        if let Some(&t) = self.failed.get(src) {
            if crate::util::now() - t < 600.0 {
                return None;
            }
        }
        self.queued.insert(src.to_string());
        let _ = self.tx.send(src.to_string());
        None
    }

    /// Icons finished since the last call (failed ones are remembered for 10 minutes).
    pub fn take_done(&mut self) -> Vec<String> {
        let list: Vec<String> = std::mem::take(&mut *self.done.lock().unwrap());
        let mut ok = vec![];
        for s in list {
            if let Some(f) = s.strip_prefix('!') {
                self.queued.remove(f);
                self.failed.insert(f.to_string(), crate::util::now());
            } else {
                self.queued.remove(&s);
                ok.push(s);
            }
        }
        ok
    }
}
