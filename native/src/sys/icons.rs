// App icons: the shell's jumbo icon of an app (shortcut, exe or AppsFolder item), made into a
// solid Mac icon (sys::relief) and cached as PNG in %APPDATA%\Mac Desktop\icons3. All of it on
// a worker thread; the UI is told when an icon is ready. Pictures the caller already has (a
// window's own icon) come in through store().
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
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

/// (icons2 belongs to the builds with flat icons)
pub fn dir() -> std::path::PathBuf {
    let d = crate::util::data_dir().join("icons3");
    let _ = std::fs::create_dir_all(&d);
    d
}
pub fn file_for(src: &str) -> std::path::PathBuf {
    dir().join(format!("{}.png", sha1_hex(src.to_lowercase().as_bytes())))
}

/// Which icon the shell has for a name, as a number in its list.
unsafe fn number(name: &str) -> Option<i32> {
    let n = WStr::new(name);
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    SHParseDisplayName(n.pcwstr(), None, &mut pidl, 0, None).ok()?;
    if pidl.is_null() {
        return None;
    }
    let mut info = SHFILEINFOW::default();
    let r = SHGetFileInfoW(PCWSTR(pidl as *const u16), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut info), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_SYSICONINDEX | SHGFI_PIDL);
    CoTaskMemFree(Some(pidl as _));
    (r != 0).then_some(info.iIcon)
}
unsafe fn by_number(i: i32) -> Option<(u32, u32, Vec<u8>)> {
    let il: IImageList = SHGetImageList(SHIL_JUMBO as i32).ok()?;
    let hicon = il.GetIcon(i, ILD_TRANSPARENT.0).ok()?;
    let res = icon_pixels(hicon);
    let _ = DestroyIcon(hicon);
    res
}
/// The shell's 256 px icon as straight-alpha BGRA.
pub unsafe fn jumbo(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    by_number(number(name)?)
}

/// The same through the item itself: for a Store app whose jumbo icon is only a small sign on
/// a coloured tile, this one sometimes has the real picture.
unsafe fn factory(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    let n = WStr::new(name);
    let f: IShellItemImageFactory = SHCreateItemFromParsingName(n.pcwstr(), None).ok()?;
    let hb = f.GetImage(SIZE { cx: 256, cy: 256 }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
    let mut bm = BITMAP::default();
    GetObjectW(hb.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as _));
    let (w, h) = (bm.bmWidth.max(1) as u32, bm.bmHeight.unsigned_abs().max(1));
    let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
    let mut px = vec![0u8; (w * h * 4) as usize];
    let dc = GetDC(None);
    let n = GetDIBits(dc, hb, 0, h, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
    ReleaseDC(None, dc);
    let _ = DeleteObject(hb.into());
    (n != 0 && bm.bmBitsPixel == 32 && px.chunks_exact(4).any(|p| p[3] != 0)).then_some((w, h, px))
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

/// The white letter for an app without an icon of its own: (width, height, coverage).
unsafe fn glyph(c: char) -> Option<(usize, usize, Vec<u8>)> {
    let mut u = [0u16; 2];
    if c.encode_utf16(&mut u).len() > 1 {
        return None;
    }
    let dc = CreateCompatibleDC(None);
    let face = WStr::new("Segoe UI Semibold");
    let font = CreateFontW(-172, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_ONLY_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, face.pcwstr());
    let old = SelectObject(dc, font.into());
    let one = FIXED { fract: 0, value: 1 };
    let same = MAT2 { eM11: one, eM22: one, ..Default::default() };
    let mut gm = GLYPHMETRICS::default();
    let n = GetGlyphOutlineW(dc, u[0] as u32, GGO_GRAY8_BITMAP, &mut gm, 0, None, &same);
    let mut res = None;
    if n != u32::MAX && n > 0 {
        let mut px = vec![0u8; n as usize];
        if GetGlyphOutlineW(dc, u[0] as u32, GGO_GRAY8_BITMAP, &mut gm, n, Some(px.as_mut_ptr() as _), &same) != u32::MAX {
            let (w, h) = (gm.gmBlackBoxX as usize, gm.gmBlackBoxY as usize);
            let step = (w + 3) & !3;
            if w > 0 && h > 0 && px.len() >= step * h {
                // (65 shades)
                res = Some((w, h, (0..w * h).map(|i| (px[i / w * step + i % w] as u32 * 255 / 64).min(255) as u8).collect()));
            }
        }
    }
    SelectObject(dc, old);
    let _ = DeleteObject(font.into());
    let _ = DeleteDC(dc);
    res
}

/// The name in a path or an id: C:\Tools\swipl.exe -> swipl.
fn stem(src: &str) -> &str {
    let s = src.rsplit(['\\', '/']).next().unwrap_or(src);
    match s.rsplit_once('.') {
        Some((a, b)) if !a.is_empty() && b.len() <= 4 => a,
        _ => s,
    }
}

/// The number of the blank window that programs without an icon get.
unsafe fn blank() -> Option<i32> {
    let mut i = SHSTOCKICONINFO { cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
    SHGetStockIconInfo(SIID_APPLICATION, SHGSI_SYSICONINDEX, &mut i).ok()?;
    Some(i.iSysImageIndex)
}

/// What there is to make an app's icon from.
pub enum Raw {
    Picture(u32, u32, Vec<u8>),
    /// no picture of its own: a letter (name, width, height, coverage)
    Letter(String, usize, usize, Vec<u8>),
}
impl Raw {
    /// Ask the shell. On a thread with COM.
    pub unsafe fn of(src: &str) -> Option<Raw> {
        let n = number(src);
        if n.is_some() && n == blank() {
            let name = stem(src);
            let c = name.chars().find(|c| c.is_alphanumeric()).and_then(|c| c.to_uppercase().next());
            if let Some((w, h, px)) = c.and_then(|c| glyph(c)) {
                return Some(Raw::Letter(name.to_string(), w, h, px));
            }
        }
        let own = n.and_then(|n| by_number(n));
        // (the item of a packaged app: package!app)
        let better = match &own {
            Some((w, h, px)) if src.contains('!') => super::relief::meagre(*w as usize, *h as usize, px),
            Some(_) => false,
            None => true,
        };
        if better {
            if let Some((w, h, px)) = factory(src) {
                if own.is_none() || !super::relief::meagre(w as usize, h as usize, &px) {
                    return Some(Raw::Picture(w, h, px));
                }
            }
        }
        own.map(|(w, h, px)| Raw::Picture(w, h, px))
    }
    /// The finished icon: relief::N square, premultiplied BGRA.
    pub fn finish(&self) -> Option<Vec<u8>> {
        match self {
            Raw::Picture(w, h, px) => super::relief::normalize(*w as usize, *h as usize, px),
            Raw::Letter(name, w, h, px) => Some(super::relief::letter(name, *w, *h, px)),
        }
    }
}

/// Write a finished icon under a key. Nobody ever sees half a file.
fn put(wic: &IWICImagingFactory, key: &str, px: &[u8]) -> bool {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let path = file_for(key);
    let part = path.with_extension(format!("{}-{}.part", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let n = super::relief::N as u32;
    let ok = crate::gfx::save_png(wic, &part, n, n, px, true).is_ok() && std::fs::rename(&part, &path).is_ok();
    if !ok {
        let _ = std::fs::remove_file(&part);
    }
    ok
}

/// Who wants to know about finished icons (a window), and those finished since it asked last;
/// "!" in front of one that could not be made.
static NEWS: Mutex<(isize, Vec<String>)> = Mutex::new((0, vec![]));
fn tell(s: String) {
    let h = {
        let mut n = NEWS.lock().unwrap_or_else(|e| e.into_inner());
        n.1.push(s);
        n.0
    };
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_APP + 2, WPARAM(0), LPARAM(0));
        }
    }
}

/// Make an icon from pixels the caller has (straight-alpha BGRA, a window's own icon) and keep
/// it under `key`, where get(key) finds it. From any thread but the UI's (it takes as long as
/// any icon); the window given to Icons::new() hears about it like about the others.
pub fn store(key: &str, w: u32, h: u32, px: &[u8]) -> bool {
    if w == 0 || h == 0 || w > 1024 || h > 1024 || px.len() < (w * h * 4) as usize {
        return false;
    }
    let Some(out) = super::relief::normalize(w as usize, h as usize, px) else { return false };
    let ok = unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let ok = CoCreateInstance::<_, IWICImagingFactory>(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).is_ok_and(|wic| put(&wic, key, &out));
        if com {
            CoUninitialize();
        }
        ok
    };
    if ok {
        tell(key.to_string());
    }
    ok
}

pub struct Icons {
    tx: Sender<String>,
    queued: std::collections::HashSet<String>,
    failed: std::collections::HashMap<String, f64>,
}

impl Icons {
    /// `notify`: a window that gets WM_APP+2 when icons are ready.
    pub fn new(notify: HWND) -> Icons {
        let (tx, rx): (Sender<String>, Receiver<String>) = channel();
        NEWS.lock().unwrap_or_else(|e| e.into_inner()).0 = notify.0 as isize;
        let _ = std::thread::Builder::new().name("icons".into()).stack_size(1 << 20).spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            // (the first start makes all of them)
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            let wic: Option<IWICImagingFactory> = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok();
            while let Ok(src) = rx.recv() {
                let ok = file_for(&src).exists() || wic.as_ref().is_some_and(|wic| Raw::of(&src).and_then(|r| r.finish()).is_some_and(|px| put(wic, &src, &px)));
                tell(if ok { src } else { format!("!{src}") });
            }
        });
        Icons { tx, queued: Default::default(), failed: Default::default() }
    }

    /// The PNG for `src` if it is cached; otherwise queues it and returns None. A key that
    /// starts with "win:" is no name the shell knows: its picture comes through store().
    pub fn get(&mut self, src: &str) -> Option<std::path::PathBuf> {
        let p = file_for(src);
        if p.exists() {
            return Some(p);
        }
        if src.starts_with("win:") || self.queued.contains(src) {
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
        let list: Vec<String> = std::mem::take(&mut NEWS.lock().unwrap_or_else(|e| e.into_inner()).1);
        let mut ok = vec![];
        for s in list {
            if let Some(f) = s.strip_prefix('!') {
                self.queued.remove(f);
                self.failed.insert(f.to_string(), crate::util::now());
            } else {
                self.queued.remove(&s);
                self.failed.remove(&s);
                ok.push(s);
            }
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_out_of_paths() {
        for (src, name) in [("C:\\Tools\\swipl.exe", "swipl"), ("C:\\a.b\\Visual Studio 2022.lnk", "Visual Studio 2022"), ("shell:AppsFolder\\Some.App_x!App", "Some.App_x!App"), ("x", "x"), ("C:\\p\\.exe", ".exe")] {
            assert_eq!(stem(src), name);
        }
        unsafe {
            let (w, h, px) = glyph('A').unwrap();
            assert!(w > 60 && h > 80 && px.len() == w * h && px.contains(&255) && px.contains(&0));
            assert!(glyph(' ').is_none());
        }
    }

    #[test]
    fn stored_pictures_are_found_again() {
        let key = format!("win:aumid:chrome._crx_test{}", std::process::id());
        let mut icons = Icons::new(HWND::default());
        // not there yet: no name the shell could be asked for, so nothing is queued or given up
        assert!(icons.get(&key).is_none() && icons.queued.is_empty());
        let px: Vec<u8> = [40u8, 80, 220, 255].repeat(32 * 32);
        assert!(store(&key, 32, 32, &px));
        let p = icons.get(&key).unwrap();
        assert!(p.starts_with(dir()) && dir().ends_with("icons3"));
        assert_eq!(&std::fs::read(&p).unwrap()[1..4], b"PNG");
        assert!(icons.take_done().contains(&key));
        assert!(icons.failed.is_empty() && icons.queued.is_empty());
        // (again, over the file that is there)
        assert!(store(&key, 32, 32, &px));
        let _ = std::fs::remove_file(&p);
        assert!(!store("win:x", 0, 0, &[]) && !store("win:x", 32, 32, &px[4..]) && !store("win:x", 32, 32, &vec![0; 4096]));
        assert!(!std::fs::read_dir(dir()).unwrap().flatten().any(|f| f.path().extension().is_some_and(|e| e == "part")));
    }
}
