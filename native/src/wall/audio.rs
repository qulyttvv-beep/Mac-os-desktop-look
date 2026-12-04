// Music reactivity: listens to what the PC plays (WASAPI loopback of the default output
// device; nothing is recorded or kept) and turns it into what the wallpapers react to,
// about 100 times a second:
//  - five bands (sub, bass, mid, high, air) that swing the whole way from 0 to 1 at any
//    volume (each against its own recent floor and peak, so a kick reaches the top and the
//    gap after it the bottom);
//  - hits: kick, snare and hi-hat onsets (spectral flux over an adaptive threshold);
//  - the tempo (autocorrelation of the onset curve) and a beat clock locked to it, which
//    keeps time between the hits, so dancers and cuts land on the beat;
//  - drops (the music coming in hard after a quieter stretch), and the overall energy;
//  - the old bass / mid / treble levels (Web Audio analyser numbers) for the 3D worlds,
//    and 24 bars of spectrum for the settings panel.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

pub const BARS: usize = 24;
/// The five bands, in Hz: sub, bass, mid, high, air.
pub const BANDS: [(f64, f64); 5] = [(20.0, 60.0), (60.0, 250.0), (250.0, 2000.0), (2000.0, 6000.0), (6000.0, 16000.0)];

#[derive(Clone, Copy, Debug)]
pub struct Snap {
    /// bass, mid, treble 0..1 as a Web Audio analyser gives them (the 3D worlds)
    pub raw: [f32; 3],
    /// sub, bass, mid, high, air, 0..1 between each band's recent floor and peak
    pub band: [f32; 5],
    /// counters: kicks, snares, hi-hats heard so far
    pub hits: [u32; 3],
    /// how hard the last of each was, 0..1
    pub hit_str: [f32; 3],
    /// beats so far, and 0..1 through the current one (the beat clock)
    pub beats: u32,
    pub phase: f32,
    pub bpm: f32,
    /// how sure the tempo is, 0..1
    pub conf: f32,
    /// loudness against the loudest of the last minute or so, 0..1
    pub energy: f32,
    /// counter: drops so far
    pub drops: u32,
    pub playing: bool,
    pub bars: [f32; BARS],
}

impl Default for Snap {
    fn default() -> Self {
        Snap { raw: [0.0; 3], band: [0.0; 5], hits: [0; 3], hit_str: [0.0; 3], beats: 0, phase: 0.0, bpm: 120.0, conf: 0.0, energy: 0.0, drops: 0, playing: false, bars: [0.0; BARS] }
    }
}

pub struct Levels {
    pub on: AtomicBool,
    pub snap: Mutex<Snap>,
}

impl Levels {
    /// Levels that nothing fills (tests, previews).
    pub fn idle() -> Arc<Levels> {
        Arc::new(Levels { on: AtomicBool::new(false), snap: Mutex::new(Snap::default()) })
    }
    pub fn get(&self) -> Snap {
        *self.snap.lock().unwrap()
    }
}

const N: usize = 2048;
/// The onset curve: 100 samples a second, the last 8 s.
const ENV_HZ: f64 = 100.0;
const ENV_N: usize = 800;

fn ease(dt: f64, rate: f64) -> f64 {
    1.0 - (-dt * rate).exp()
}

struct Analyzer {
    rate: f64,
    win: Vec<f64>,
    re: Vec<f64>,
    im: Vec<f64>,
    smooth: Vec<f64>,
    mag: Vec<f64>,
    cmag: Vec<f32>,
    prev: Vec<f32>,
    // bands: floor and peak in the analyser's 0..1 scale
    lo: [f64; 5],
    hi: [f64; 5],
    bar: [f32; BARS],
    bar_peak: f32,
    // hits: kick, snare, hat
    favg: [f64; 3],
    fprev: [f64; 3],
    last_hit: [f64; 3],
    // the onset curve and the beat clock
    env: Vec<f32>,
    env_w: usize,
    env_next: f64,
    odf_max: f32,
    period: f64,
    cand: f64,
    cand_n: u32,
    next_tempo: f64,
    next_comb: f64,
    target_phase: f64,
    phase: f64,
    last_beat: f64,
    // loudness (dB) fast / slow, and the loudest lately
    l_fast: f64,
    l_slow: f64,
    l_peak: f64,
    b_fast: f64,
    b_slow: f64,
    last_drop: f64,
    snap: Snap,
}

impl Analyzer {
    fn new(rate: f64) -> Self {
        let win = (0..N).map(|i| 0.42 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos() + 0.08 * (4.0 * std::f64::consts::PI * i as f64 / N as f64).cos()).collect();
        Analyzer {
            rate,
            win,
            re: vec![0.0; N],
            im: vec![0.0; N],
            smooth: vec![0.0; N / 2],
            mag: vec![0.0; N / 2],
            cmag: vec![0.0; N / 2],
            prev: vec![0.0; N / 2],
            lo: [0.3; 5],
            hi: [0.5; 5],
            bar: [0.0; BARS],
            bar_peak: 0.3,
            favg: [0.0; 3],
            fprev: [0.0; 3],
            last_hit: [-9.0; 3],
            env: vec![0.0; ENV_N],
            env_w: 0,
            env_next: 0.0,
            odf_max: 0.0,
            period: 0.5,
            cand: 0.5,
            cand_n: 0,
            next_tempo: 0.0,
            next_comb: 0.0,
            target_phase: 0.0,
            phase: 0.0,
            last_beat: -9.0,
            l_fast: -90.0,
            l_slow: -90.0,
            l_peak: -40.0,
            b_fast: -90.0,
            b_slow: -90.0,
            last_drop: -99.0,
            snap: Snap::default(),
        }
    }

    fn bins(&self, lo: f64, hi: f64) -> (usize, usize) {
        let hz = self.rate / N as f64;
        let a = ((lo / hz).floor() as usize).max(1);
        let b = ((hi / hz).ceil() as usize).clamp(a, N / 2 - 1);
        (a, b)
    }

    /// Mean of the analyser's 0..1 scale (-100..-30 dB) over a band, of `mag`.
    fn level(&self, mag: &[f64], lo: f64, hi: f64) -> f64 {
        let (a, b) = self.bins(lo, hi);
        let mut s = 0.0;
        for m in &mag[a..=b] {
            let db = 20.0 * m.max(1e-12).log10();
            s += ((db + 100.0) / 70.0).clamp(0.0, 1.0);
        }
        s / (b + 1 - a) as f64
    }

    /// Spectral flux: how much the band got louder since the last frame.
    fn flux(&self, lo: f64, hi: f64) -> f64 {
        let (a, b) = self.bins(lo, hi);
        let mut s = 0.0;
        for k in a..=b {
            s += (self.cmag[k] - self.prev[k]).max(0.0) as f64;
        }
        s / (b + 1 - a) as f64
    }

    /// One analysis of the last N samples (ring, from `start`), `t` seconds in, `dt` since
    /// the last one.
    fn run(&mut self, ring: &[f32], start: usize, t: f64, dt: f64) -> Snap {
        let mut ms = 0.0;
        for i in 0..N {
            let s = ring[(start + i) & (N - 1)] as f64;
            ms += s * s;
            self.re[i] = s * self.win[i];
            self.im[i] = 0.0;
        }
        ms /= N as f64;
        self.fft();
        for k in 0..N / 2 {
            let m = (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt() / N as f64;
            self.mag[k] = m;
            // the analyser's smoothing assumed ~30 updates a second
            let a = 1.0 - 0.5f64.powf(dt * 30.0);
            self.smooth[k] += (m - self.smooth[k]) * a;
            self.prev[k] = self.cmag[k];
            self.cmag[k] = (1.0 + 2000.0 * m).ln() as f32;
        }
        let mut s = self.snap;
        s.raw = [self.level(&self.smooth, 25.0, 150.0) as f32, self.level(&self.smooth, 150.0, 2000.0) as f32, self.level(&self.smooth, 2000.0, 9000.0) as f32];

        // loudness
        let db = 10.0 * (ms + 1e-10).log10();
        self.l_fast += (db - self.l_fast) * ease(dt, 4.0);
        self.l_slow += (db - self.l_slow) * ease(dt, 0.15);
        self.l_peak = if self.l_fast > self.l_peak { self.l_fast } else { self.l_peak - dt * 0.15 };
        s.playing = self.l_fast > -62.0;
        s.energy = (((self.l_fast - (self.l_peak - 24.0)) / 24.0).clamp(0.0, 1.0)) as f32;

        // five bands, each stretched between its floor and its peak
        for (i, &(lo, hi)) in BANDS.iter().enumerate() {
            let v = self.level(&self.mag, lo, hi);
            let fl = if v < self.lo[i] { 6.0 } else { 0.35 };
            self.lo[i] += (v - self.lo[i]) * ease(dt, fl);
            let pk = if v > self.hi[i] { 30.0 } else { 0.12 };
            self.hi[i] += (v - self.hi[i]) * ease(dt, pk);
            let span = (self.hi[i] - self.lo[i]).max(0.07);
            s.band[i] = if s.playing { ((v - self.lo[i]) / span).clamp(0.0, 1.0) as f32 } else { 0.0 };
        }
        // bass loudness for drops
        let bl = self.level(&self.mag, 40.0, 160.0);
        let bdb = (bl * 70.0 - 100.0).max(-100.0);
        self.b_fast += (bdb - self.b_fast) * ease(dt, 4.0);
        self.b_slow += (bdb - self.b_slow) * ease(dt, 0.12);

        // spectrum bars, log spaced 30 Hz .. 16 kHz, falling slowly
        let mut top = 0.0f32;
        for i in 0..BARS {
            let f0 = 30.0 * (16000.0f64 / 30.0).powf(i as f64 / BARS as f64);
            let f1 = 30.0 * (16000.0f64 / 30.0).powf((i + 1) as f64 / BARS as f64);
            let v = self.level(&self.smooth, f0, f1) as f32;
            top = top.max(v);
            self.bar[i] = v.max(self.bar[i] - dt as f32 * 1.2);
        }
        self.bar_peak = if top > self.bar_peak { top } else { (self.bar_peak - dt as f32 * 0.03).max(0.25) };
        let floor = (self.bar_peak - 0.45).max(0.0);
        for i in 0..BARS {
            s.bars[i] = ((self.bar[i] - floor) / (self.bar_peak - floor).max(0.1)).clamp(0.0, 1.0);
        }

        // hits: flux in each region over its own running average
        const REG: [(f64, f64, f64, f64); 3] = [(40.0, 140.0, 0.22, 1.5), (1200.0, 5000.0, 0.14, 1.6), (7000.0, 15000.0, 0.08, 1.6)];
        let mut odf = 0.0;
        for (k, &(lo, hi, gap, ratio)) in REG.iter().enumerate() {
            let f = self.flux(lo, hi);
            odf += f * [1.0, 0.6, 0.3][k];
            let thr = self.favg[k] * ratio + 0.004;
            if s.playing && f > thr && f >= self.fprev[k] && t - self.last_hit[k] > gap {
                self.last_hit[k] = t;
                s.hits[k] = s.hits[k].wrapping_add(1);
                s.hit_str[k] = ((f / thr.max(1e-6) - 1.0) * 0.8 + 0.25).clamp(0.0, 1.0) as f32;
            }
            self.favg[k] += (f - self.favg[k]) * ease(dt, 2.5);
            self.fprev[k] = f;
        }

        // the onset curve at a steady 100 Hz
        self.odf_max = self.odf_max.max(odf as f32);
        if t - self.env_next > 0.5 || self.env_next - t > 0.5 {
            self.env_next = t;
        }
        while t >= self.env_next {
            self.env[self.env_w] = self.odf_max;
            self.env_w = (self.env_w + 1) % ENV_N;
            self.odf_max = 0.0;
            self.env_next += 1.0 / ENV_HZ;
        }
        if t >= self.next_tempo {
            self.next_tempo = t + 0.5;
            self.tempo(&mut s);
        }
        if t >= self.next_comb {
            self.next_comb = t + 0.1;
            self.comb();
        }

        // the beat clock: runs at the tempo, pulled gently onto the onsets
        self.phase += dt / self.period;
        self.target_phase = (self.target_phase + dt / self.period).rem_euclid(1.0);
        if s.playing && s.conf > 0.05 {
            let mut e = self.target_phase - self.phase.rem_euclid(1.0);
            e -= e.round();
            self.phase += e * ease(dt, 3.0 * s.conf as f64 + 0.5);
        }
        if self.phase >= 1.0 {
            self.phase -= self.phase.floor();
            if t - self.last_beat > self.period * 0.6 {
                self.last_beat = t;
                s.beats = s.beats.wrapping_add(1);
            }
        } else if self.phase < 0.0 {
            self.phase += 1.0;
        }
        s.phase = self.phase as f32;
        s.bpm = (60.0 / self.period) as f32;

        // a drop: the whole mix, and the bass most of all, well above the last few seconds
        if s.playing && t - self.last_drop > 12.0 && t - self.last_hit[0] < 0.12 && self.l_slow > -55.0 {
            let jump = self.l_fast - self.l_slow;
            let bjump = self.b_fast - self.b_slow;
            if (jump > 4.0 && bjump > 6.0) || jump > 7.0 {
                self.last_drop = t;
                s.drops = s.drops.wrapping_add(1);
            }
        }
        self.snap = s;
        s
    }

    fn env_at(&self, back: usize) -> f32 {
        self.env[(self.env_w + ENV_N - 1 - back % ENV_N) % ENV_N]
    }

    /// Tempo from the autocorrelation of the onset curve: 60..180 BPM, leaning towards
    /// ~120, with the double period counted in (so it locks to the beat, not the eighths).
    fn tempo(&mut self, s: &mut Snap) {
        let n = ENV_N;
        let mean: f32 = self.env.iter().sum::<f32>() / n as f32;
        let x: Vec<f32> = (0..n).map(|i| self.env_at(n - 1 - i) - mean).collect();
        let r = |lag: usize| -> f32 {
            let mut acc = 0.0;
            for i in lag..n {
                acc += x[i] * x[i - lag];
            }
            acc / (n - lag) as f32
        };
        let r0 = r(0).max(1e-9);
        let (lmin, lmax) = (33usize, 100usize);
        let rs: Vec<f32> = (0..=lmax * 2 + 1).map(|l| if l >= lmin / 2 { r(l) } else { 0.0 }).collect();
        let mut best = (lmin, f32::MIN);
        for l in lmin..=lmax {
            let bpm = 6000.0 / l as f32;
            let prior = (-0.5 * ((bpm / 120.0).log2() / 0.7).powi(2)).exp();
            let score = (rs[l] + 0.5 * rs[l * 2]) * (0.5 + prior);
            if score > best.1 {
                best = (l, score);
            }
        }
        let l = best.0;
        let (a, b, c) = (rs[l - 1], rs[l], rs[l + 1]);
        let den = a - 2.0 * b + c;
        let frac = if den.abs() > 1e-9 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        let p = (l as f32 + frac) as f64 / ENV_HZ;
        s.conf = (b / r0).clamp(0.0, 1.0);
        if s.conf < 0.08 {
            return;
        }
        // small changes ease in; a different tempo has to show up twice running first
        let ratio = p / self.period;
        if (ratio - 1.0).abs() < 0.04 {
            self.period += (p - self.period) * 0.3;
            self.cand_n = 0;
        } else if (p / self.cand - 1.0).abs() < 0.04 {
            self.cand_n += 1;
            let need = if (ratio - 2.0).abs() < 0.1 || (ratio - 0.5).abs() < 0.05 { 4 } else { 2 };
            if self.cand_n >= need {
                self.period = p;
                self.cand_n = 0;
            }
        } else {
            self.cand = p;
            self.cand_n = 1;
        }
    }

    /// Where the last beat fell: the offset that collects the most onsets on a comb of
    /// beats spaced one period apart.
    fn comb(&mut self) {
        let p = self.period * ENV_HZ;
        let pi = p.round().max(1.0) as usize;
        let mut best = (0usize, f32::MIN);
        for off in 0..pi {
            let mut acc = 0.0;
            for k in 0..6 {
                let back = (off as f64 + k as f64 * p).round() as usize;
                if back >= ENV_N - 1 {
                    break;
                }
                let w = 1.0 - k as f32 * 0.12;
                // the curve lags the actual hit by a sample or so: take the best of three
                acc += w * self.env_at(back).max(self.env_at(back + 1));
            }
            if acc > best.1 {
                best = (off, acc);
            }
        }
        // `off` samples ago was a beat: we are off/p of the way into this one
        self.target_phase = (best.0 as f64 / p).rem_euclid(1.0);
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
    let lv = Levels::idle();
    let l2 = lv.clone();
    let _ = std::thread::Builder::new().name("audio".into()).stack_size(256 * 1024).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        // the counters carry on from one capture to the next (the wallpaper watches them)
        let mut keep = Snap::default();
        loop {
            if !l2.on.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(250));
                continue;
            }
            if let Err(e) = capture(&l2, &mut keep) {
                crate::util::log_once(&format!("audio loopback: {e}"));
            }
            {
                let mut s = l2.snap.lock().unwrap();
                s.raw = [0.0; 3];
                s.band = [0.0; 5];
                s.bars = [0.0; BARS];
                s.playing = false;
                s.energy = 0.0;
            }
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

unsafe fn capture(lv: &Levels, keep: &mut Snap) -> windows::core::Result<()> {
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
    an.snap.hits = keep.hits;
    an.snap.beats = keep.beats;
    an.snap.drops = keep.drops;
    let mut ring = vec![0f32; N];
    let mut w = 0usize;
    let t0 = std::time::Instant::now();
    let (mut last_data, mut last_dev) = (0.0f64, 0.0f64);
    let mut last_an = 0.0f64;
    let res = (|| -> windows::core::Result<()> {
        while lv.on.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(4));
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
                last_data = t0.elapsed().as_secs_f64();
                packet = cc.GetNextPacketSize()?;
            }
            let now = t0.elapsed().as_secs_f64();
            if now - last_an >= 0.009 {
                let dt = (now - last_an).min(0.1);
                last_an = now;
                if now - last_data > 0.2 {
                    ring.iter_mut().for_each(|x| *x = 0.0);
                }
                let v = an.run(&ring, w, now, dt);
                *keep = v;
                *lv.snap.lock().unwrap() = v;
            }
            if now - last_dev > 2.0 {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic track: a kick on every beat at 126 BPM, a snare on 2 and 4, hats on the
    /// eighths, a bass note; the analyser should find the tempo and the hits.
    #[test]
    fn finds_the_beat() {
        let rate = 48000.0;
        let mut an = Analyzer::new(rate);
        let mut ring = vec![0f32; N];
        let mut w = 0usize;
        let bpm = 126.0;
        let beat = 60.0 / bpm;
        let mut rng = crate::util::Rng::seeded(3);
        let total = (rate * 20.0) as usize;
        let hop = 480; // 10 ms
        let mut last = Snap::default();
        let mut beat_times = vec![];
        for i in 0..total {
            let t = i as f64 / rate;
            let bt = t % beat;
            let b = (t / beat) as u32;
            let kick = (-bt * 30.0).exp() * (std::f64::consts::TAU * (50.0 + 80.0 * (-bt * 40.0).exp()) * bt).sin();
            let st = (t - beat) % (2.0 * beat);
            let snare = if st >= 0.0 && st < 0.2 { (-st * 25.0).exp() * (rng.f() as f64 * 2.0 - 1.0) * 0.5 } else { 0.0 };
            let ht = t % (beat / 2.0);
            let hat = (-ht * 80.0).exp() * (rng.f() as f64 * 2.0 - 1.0) * 0.15 * (std::f64::consts::TAU * 9000.0 * t).sin().signum();
            let _ = b;
            ring[w] = (kick * 0.8 + snare + hat) as f32 * 0.5;
            w = (w + 1) & (N - 1);
            if i % hop == 0 && i > 0 {
                let s = an.run(&ring, w, t, hop as f64 / rate);
                if s.beats != last.beats && t > 10.0 {
                    beat_times.push(t);
                }
                last = s;
            }
        }
        println!("bpm {:.1} conf {:.2} kicks {} snares {} hats {} beats {}", last.bpm, last.conf, last.hits[0], last.hits[1], last.hits[2], last.beats);
        assert!((last.bpm - bpm as f32).abs() < 3.0, "tempo {}", last.bpm);
        assert!(last.hits[0] > 30, "kicks {}", last.hits[0]);
        // the clock's beats land near the kicks
        let mut err = 0.0;
        for &bt in &beat_times {
            let mut e = (bt % beat) / beat;
            if e > 0.5 {
                e -= 1.0;
            }
            err += e.abs();
        }
        let mean = err / beat_times.len().max(1) as f64;
        println!("beat clock off by {:.3} of a beat on average ({} beats)", mean, beat_times.len());
        assert!(mean < 0.15);
    }
}

/// What a wallpaper hears in one frame, through the Music controls.
pub struct Heard {
    /// sub, bass, mid, high, air after attack / release, times their gains and strength
    pub e: [f32; 5],
    /// kick, snare, hi-hat this frame, with their strength (times gain)
    pub hit: [Option<f32>; 3],
    pub beat: bool,
    pub drop: bool,
}

/// Follows the music for one wallpaper: band envelopes (attack and release from Punch)
/// and the hits, beats and drops since the last frame.
#[derive(Default)]
pub struct Ears {
    pub env: [f32; 5],
    pub slow: [f32; 5],
    hits: [u32; 3],
    beats: u32,
    drops: u32,
    init: bool,
    /// 0..1: music is playing (eases in and out)
    pub on: f32,
}

impl Ears {
    pub fn listen(&mut self, s: &Snap, m: &super::Music, dt: f32) -> Heard {
        let on = s.playing && m.strength > 0.0;
        self.on += ((on as u8 as f32) - self.on) * (1.0 - (-dt * 1.5).exp());
        let (att, rel) = (10.0 + 35.0 * m.punch, 2.0 + 8.0 * m.punch);
        let mut e = [0.0f32; 5];
        for i in 0..5 {
            let x = if on { s.band[i] } else { 0.0 };
            let k = if x > self.env[i] { att } else { rel };
            self.env[i] += (x - self.env[i]) * (1.0 - (-dt * k).exp());
            self.slow[i] += (self.env[i] - self.slow[i]) * (1.0 - (-dt * 0.8).exp());
            e[i] = self.env[i] * m.gains[i] * m.strength;
        }
        if !self.init {
            self.hits = s.hits;
            self.beats = s.beats;
            self.drops = s.drops;
            self.init = true;
        }
        let mut hit = [None; 3];
        for k in 0..3 {
            if s.hits[k] != self.hits[k] {
                self.hits[k] = s.hits[k];
                let g = m.gains[[1, 3, 4][k]] * m.strength;
                if on && g > 0.01 {
                    hit[k] = Some(s.hit_str[k] * g);
                }
            }
        }
        let beat = s.beats != self.beats && on && s.conf > 0.1;
        self.beats = s.beats;
        let drop = s.drops != self.drops && on;
        self.drops = s.drops;
        Heard { e, hit, beat, drop }
    }
}

/// A made-up track for the previews: 124 BPM, a kick on every beat, a snare on 2 and 4,
/// hats on the eighths, a breakdown from 16 s and a drop at 24 s.
pub fn fake(t: f64) -> Snap {
    let bpm = 124.0;
    let bt = t * bpm / 60.0;
    let beats = bt.floor() as u32;
    let ph = bt.fract() as f32;
    let brk = (16.0..24.0).contains(&t);
    let kick = if brk { 0.0 } else { (-ph * 7.0).exp() };
    let half = (bt * 2.0).fract() as f32;
    let snare_ph = ((bt - 1.0) / 2.0).fract() as f32 * 2.0;
    let snare = if snare_ph < 1.0 { (-snare_ph * 6.0).exp() } else { 0.0 };
    let mut s = Snap::default();
    s.playing = true;
    s.bpm = bpm as f32;
    s.conf = 0.6;
    s.beats = beats;
    s.phase = ph;
    s.energy = if brk { 0.35 } else { 0.85 };
    s.band = [kick * 0.9, kick, 0.5 + 0.3 * (t * 0.7).sin() as f32, snare * 0.8, (-half * 9.0).exp() * 0.8];
    s.raw = [0.3 + kick * 0.4, 0.4, 0.2 + snare * 0.2];
    let n = |x: f64| x.floor().max(0.0) as u32;
    let kicks = if t < 16.0 { n(bt) } else if t < 24.0 { n(16.0 * bpm / 60.0) } else { n(bt) - n(8.0 * bpm / 60.0) };
    s.hits = [kicks, n((bt + 1.0) / 2.0), n(bt * 2.0)];
    s.hit_str = [0.8, 0.7, 0.5];
    s.drops = if t >= 24.0 { 1 } else { 0 };
    for i in 0..BARS {
        s.bars[i] = (0.8 - i as f32 * 0.025 + kick * 0.3 * (1.0 - i as f32 / BARS as f32)).clamp(0.0, 1.0);
    }
    s
}
