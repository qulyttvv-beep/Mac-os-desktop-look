// Music reactivity: listens to what the PC plays (WASAPI loopback of the default output
// device; nothing is recorded or kept) and reduces it to bass / mid / treble levels, the
// same numbers a Web Audio AnalyserNode gives (fft 2048, Blackman, smoothing 0.5,
// -100..-30 dB mapped to 0..1). Runs only while the wallpaper is visible and wants it.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

pub struct Levels {
    pub on: AtomicBool,
    pub raw: Mutex<[f32; 3]>,
}

const N: usize = 2048;

struct Analyzer {
    rate: f64,
    win: Vec<f64>,
    re: Vec<f64>,
    im: Vec<f64>,
    smooth: Vec<f64>,
}

impl Analyzer {
    fn new(rate: f64) -> Self {
        let win = (0..N).map(|i| 0.42 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos() + 0.08 * (4.0 * std::f64::consts::PI * i as f64 / N as f64).cos()).collect();
        Analyzer { rate, win, re: vec![0.0; N], im: vec![0.0; N], smooth: vec![0.0; N / 2] }
    }
    fn run(&mut self, ring: &[f32], start: usize) -> [f32; 3] {
        for i in 0..N {
            self.re[i] = ring[(start + i) & (N - 1)] as f64 * self.win[i];
            self.im[i] = 0.0;
        }
        self.fft();
        for k in 0..N / 2 {
            self.smooth[k] = 0.5 * self.smooth[k] + 0.5 * (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt() / N as f64;
        }
        [self.band(25.0, 150.0), self.band(150.0, 2000.0), self.band(2000.0, 9000.0)]
    }
    fn band(&self, lo: f64, hi: f64) -> f32 {
        let hz = self.rate / N as f64;
        let a = ((lo / hz).floor() as usize).max(1);
        let b = ((hi / hz).ceil() as usize).min(N / 2 - 1);
        let mut s = 0.0;
        for k in a..=b {
            let db = 20.0 * self.smooth[k].max(1e-12).log10();
            s += ((db + 100.0) / 70.0).clamp(0.0, 1.0);
        }
        (s / (b + 1 - a).max(1) as f64) as f32
    }
    fn fft(&mut self) {
        let (re, im) = (&mut self.re, &mut self.im);
        let mut j = 0usize;
        for i in 1..N {
            let mut bit = N >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j ^= bit;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= N {
            let ang = -2.0 * std::f64::consts::PI / len as f64;
            let (wr, wi) = (ang.cos(), ang.sin());
            let mut i = 0;
            while i < N {
                let (mut cr, mut ci) = (1.0, 0.0);
                for k in 0..len / 2 {
                    let p = i + k;
                    let q = p + len / 2;
                    let xr = re[q] * cr - im[q] * ci;
                    let xi = re[q] * ci + im[q] * cr;
                    re[q] = re[p] - xr;
                    im[q] = im[p] - xi;
                    re[p] += xr;
                    im[p] += xi;
                    let t = cr * wr - ci * wi;
                    ci = cr * wi + ci * wr;
                    cr = t;
                }
                i += len;
            }
            len <<= 1;
        }
    }
}

pub fn spawn() -> Arc<Levels> {
    let lv = Arc::new(Levels { on: AtomicBool::new(false), raw: Mutex::new([0.0; 3]) });
    let l2 = lv.clone();
    let _ = std::thread::Builder::new().name("audio".into()).stack_size(256 * 1024).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        loop {
            if !l2.on.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(250));
                continue;
            }
            if let Err(e) = capture(&l2) {
                crate::util::log_once(&format!("audio loopback: {e}"));
            }
            *l2.raw.lock().unwrap() = [0.0; 3];
            if l2.on.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        }
    });
    lv
}

unsafe fn default_id(en: &IMMDeviceEnumerator) -> String {
    match en.GetDefaultAudioEndpoint(eRender, eConsole) {
        Ok(d) => d.GetId().map(|p| crate::util::from_pwstr(p)).unwrap_or_default(),
        Err(_) => String::new(),
    }
}

unsafe fn capture(lv: &Levels) -> windows::core::Result<()> {
    let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
    let dev_id = crate::util::from_pwstr(dev.GetId()?);
    let ac: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
    let fmt = ac.GetMixFormat()?;
    let f = &*fmt;
    let tag = f.wFormatTag;
    let ch = (f.nChannels as usize).max(1);
    let rate = f.nSamplesPerSec as f64;
    let bits = f.wBitsPerSample;
    let flt = tag == 3 || (tag == 0xFFFE && *((fmt as *const u8).add(24) as *const u32) == 3);
    let r = ac.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 1_000_000, 0, fmt, None);
    CoTaskMemFree(Some(fmt as _));
    r?;
    let cc: IAudioCaptureClient = ac.GetService()?;
    ac.Start()?;
    let mut an = Analyzer::new(rate);
    let mut ring = vec![0f32; N];
    let mut w = 0usize;
    let t0 = std::time::Instant::now();
    let (mut last_data, mut last_emit, mut last_dev) = (0u128, 0u128, 0u128);
    let res = (|| -> windows::core::Result<()> {
        while lv.on.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(12));
            let mut packet = cc.GetNextPacketSize()?;
            while packet > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                cc.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let silent = flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null();
                for i in 0..frames as usize {
                    let mut s = 0f32;
                    if !silent {
                        for c in 0..ch {
                            s += if flt && bits == 32 {
                                *(data as *const f32).add(i * ch + c)
                            } else if bits == 16 {
                                *(data as *const i16).add(i * ch + c) as f32 / 32768.0
                            } else {
                                0.0
                            };
                        }
                        s /= ch as f32;
                    }
                    ring[w] = s;
                    w = (w + 1) & (N - 1);
                }
                cc.ReleaseBuffer(frames)?;
                last_data = t0.elapsed().as_millis();
                packet = cc.GetNextPacketSize()?;
            }
            let now = t0.elapsed().as_millis();
            if now - last_emit >= 33 {
                last_emit = now;
                if now - last_data > 200 {
                    ring.iter_mut().for_each(|x| *x = 0.0);
                }
                let v = an.run(&ring, w);
                *lv.raw.lock().unwrap() = v;
            }
            if now - last_dev > 2000 {
                last_dev = now;
                if default_id(&en) != dev_id {
                    break;
                }
            }
        }
        Ok(())
    })();
    let _ = ac.Stop();
    res
}
