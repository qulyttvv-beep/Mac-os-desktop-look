// Mac Desktop — native build. One process, one GPU device, no web engine.
#![windows_subsystem = "windows"]
#![allow(clippy::new_without_default)]

#[macro_use]
pub mod util;
pub mod app;
pub mod bagley;
pub mod eqhost;
pub mod gfx;
pub mod notify;
pub mod selftest;
pub mod settings;
pub mod sys;
pub mod trace;
pub mod ui;
pub mod wall;

use windows::Win32::System::Com::*;
use windows::Win32::UI::HiDpi::*;

/// The system allocator, counting the bytes Rust code holds (shown in the periodic
/// memory line of debug.log, to tell our own growth from the system's).
struct Counting;
pub static RUST_LIVE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        RUST_LIVE.fetch_add(l.size() as isize, std::sync::atomic::Ordering::Relaxed);
        std::alloc::System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        RUST_LIVE.fetch_sub(l.size() as isize, std::sync::atomic::Ordering::Relaxed);
        std::alloc::System.dealloc(p, l)
    }
    unsafe fn alloc_zeroed(&self, l: std::alloc::Layout) -> *mut u8 {
        RUST_LIVE.fetch_add(l.size() as isize, std::sync::atomic::Ordering::Relaxed);
        std::alloc::System.alloc_zeroed(l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, n: usize) -> *mut u8 {
        RUST_LIVE.fetch_add(n as isize - l.size() as isize, std::sync::atomic::Ordering::Relaxed);
        std::alloc::System.realloc(p, l, n)
    }
}
#[global_allocator]
static ALLOC: Counting = Counting;

/// MB the Rust code holds right now.
pub fn rust_live_mb() -> f64 {
    RUST_LIVE.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1048576.0
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // started by Chrome as the equalizer's native messaging host: no UI, no GPU
    if eqhost::is_host_launch(&args) {
        eqhost::run();
        return;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    if let Some(i) = args.iter().position(|a| a == "--selftest") {
        let out = args.get(i + 1).cloned().unwrap_or_else(|| ".".into());
        selftest(&out);
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--wallpaper-preview") {
        let out = args.get(i + 1).cloned().unwrap_or_else(|| ".".into());
        let kind = args.get(i + 2).and_then(|k| k.parse::<u32>().ok());
        let secs = args.get(i + 3).and_then(|k| k.parse::<f32>().ok()).unwrap_or(40.0);
        let music = args.get(i + 4).map(|s| s == "music").unwrap_or(false);
        wall::preview(std::path::Path::new(&out), kind, secs, music);
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--dance-preview") {
        let out = args.get(i + 1).cloned().unwrap_or_else(|| ".".into());
        let secs = args.get(i + 2).and_then(|k| k.parse::<f32>().ok()).unwrap_or(40.0);
        wall::dance_preview(std::path::Path::new(&out), secs);
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--dance-model") {
        let out = args.get(i + 1).cloned().unwrap_or_else(|| ".".into());
        let world = args.get(i + 2).cloned();
        wall::dance_model(std::path::Path::new(&out), world.as_deref());
        return;
    }
    // `--window-op <hwnd> focus|restore|minimize|close`: what the Dock does to a window, for
    // tests (from a process with fewer rights than the window's)
    if let Some(i) = args.iter().position(|a| a == "--window-op") {
        if let (Some(h), Some(op)) = (args.get(i + 1).and_then(|h| h.parse::<isize>().ok()), args.get(i + 2)) {
            let h = windows::Win32::Foundation::HWND(h as *mut _);
            if op == "focus" {
                sys::win::focus(h);
            } else {
                sys::win::window_op(h, op);
            }
        }
        return;
    }
    if args.iter().any(|a| a == "--wall-loop-test") {
        wall::loop_test();
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--scene-preview") {
        let out = args.get(i + 1).cloned().unwrap_or_else(|| ".".into());
        let id = args.get(i + 2).cloned().unwrap_or_else(|| "space".into());
        let mut times: Vec<f64> = args.iter().skip(i + 3).filter_map(|a| a.parse().ok()).collect();
        if times.is_empty() {
            times = vec![20.0, 600.0, 7200.0];
        }
        wall::scene_preview(std::path::Path::new(&out), &id, &times);
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--ui-selftest") {
        let out = args.get(i + 1).cloned().unwrap_or_else(|| ".".into());
        selftest::run(std::path::Path::new(&out), args.get(i + 2).map(|s| s.as_str()));
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--leak-flux") {
        let n = |k: usize, d: f32| args.get(i + k).and_then(|s| s.parse::<f32>().ok()).unwrap_or(d);
        wall::leak_flux(n(1, 3840.0) as u32, n(2, 1080.0) as u32, n(3, 60.0));
        return;
    }
    if args.iter().any(|a| a == "--trace-test") {
        // the driver is loaded by the first device; hook it, then render Flux offscreen
        let _gpu = gfx::Gpu::new().expect("gpu");
        for l in trace::start() {
            log!("[trace] {l}");
        }
        wall::leak_flux(1920, 540, 8.0);
        for l in trace::report(6) {
            log!("[trace] {l}");
        }
        return;
    }
    if args.iter().any(|a| a == "--leak-census") {
        selftest::leak_census();
        return;
    }
    if args.iter().any(|a| a == "--leak-test") {
        selftest::leak_test();
        return;
    }
    if args.iter().any(|a| a == "--layer-test") {
        selftest::layer_test();
        return;
    }
    // previews, tests and helper processes of the newer parts, each with switches of its own
    let parts: [fn(&[String]) -> bool; 11] = [sys::relief::cli, ui::art::cli, sys::session::cli, ui::boot::cli, ui::lock::cli, sys::airpods::cli, ui::airpods::cli, sys::brightness::cli, ui::hud::cli, bagley::cli, ui::bagley::cli];
    if parts.iter().any(|f| f(&args)) {
        return;
    }
    // start the running copy again in place (after an update, or for a test)
    if args.iter().any(|a| a == "--renew") {
        app::tell(app::M_RENEW);
        return;
    }
    // `--after <pid> <n>`: take over from a copy that lost the graphics device, the n-th time
    // in a row. Wait until it is gone and the driver is back.
    let mut restarts = 0;
    if let Some(i) = args.iter().position(|a| a == "--after") {
        let n = |k: usize| args.get(i + k).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        restarts = n(2);
        sys::win::wait_for_exit(n(1), 15_000);
        if restarts > 3 {
            log!("the graphics driver keeps failing: waiting a minute");
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
        for _ in 0..120 {
            if gfx::hardware_ready() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }
    let has = |s: &str| args.iter().any(|a| a == s);
    if !app::single_instance(has("--quit"), has("--login")) {
        return;
    }
    // panic = abort: put the taskbar and the work area back before the process goes
    std::panic::set_hook(Box::new(|info| {
        log!("panic: {info}");
        sys::win::appbar_remove_all();
        let orig = sys::win::TASKBAR_ORIGINAL.load(std::sync::atomic::Ordering::Relaxed);
        if orig != u32::MAX {
            sys::win::taskbar_set_state(orig);
            sys::win::taskbar_show(true);
        }
    }));
    log!("start (native) pid {}", std::process::id());
    let cover = {
        let s = settings::Settings::load();
        let on = |k: &str| s.get(k).as_bool().unwrap_or(true);
        if on("boot.on") { ui::boot::start(on("boot.sound")) } else { None }
    };
    match app::App::new() {
        Ok(mut a) => {
            a.restarts = restarts;
            a.cover = cover;
            a.run()
        }
        Err(e) => {
            log!("could not start: {e}");
            app::give_back_taskbar();
        }
    }
}

fn selftest(out: &str) {
    use gfx::*;
    let gpu = Gpu::new().expect("gpu");
    // a gradient backdrop so the glass has something to refract
    let (bw, bh) = (256u32, 160u32);
    let mut px = vec![0u8; (bw * bh * 4) as usize];
    for y in 0..bh {
        for x in 0..bw {
            let i = ((y * bw + x) * 4) as usize;
            px[i] = (x * 255 / bw) as u8;
            px[i + 1] = (y * 255 / bh) as u8;
            px[i + 2] = (((x / 16 + y / 16) % 2) * 200 + 40) as u8;
            px[i + 3] = 255;
        }
    }
    gpu.set_backdrop(bw, bh, &px, (0.0, 0.0), (800.0, 500.0));
    let off = gpu.offscreen(800, 500).unwrap();
    let svg = std::fs::read_to_string(asset("svg.json")).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&svg).unwrap_or_default();
    gpu.paint(&off.rt, 800, 500, (0.0, 0.0), 1.0, false, &mut |p| {
        p.glass(R::new(40.0, 40.0, 400.0, 120.0), &Glass { shadow: 0.3, ..Glass::new(28.0) });
        p.text("Liquid Glass — Inter 22", 70.0, 80.0, 22.0, 600, C::black(0.85), 0.0);
        p.rrect(R::new(40.0, 200.0, 200.0, 60.0), 14.0, C::hex("#0a84ff"));
        p.text_in("Button", R::new(40.0, 200.0, 200.0, 60.0), 15.0, 600, C::white(1.0), Align::Center);
        let mut x = 260.0;
        for k in ["finder", "launchpad", "notes", "trash", "settings"] {
            if let Some(s) = v["app"][k].as_str() {
                p.svg(s, R::new(x, 200.0, 80.0, 80.0), C::black(1.0));
            }
            x += 90.0;
        }
        let mut x = 40.0;
        for k in ["wifi", "bluetooth", "speaker", "logo", "search", "control"] {
            if let Some(s) = v["glyph"][k].as_str() {
                p.svg(s, R::new(x, 320.0, 24.0, 24.0), C::black(0.85));
            }
            x += 40.0;
        }
        p.squircle(R::new(500.0, 320.0, 100.0, 100.0), C::hex("#34c759"));
        p.arc(700.0, 370.0, 40.0, 0.0, 4.0, 8.0, C::hex("#ff3b30"));
        p.text("A very long text that should be trimmed with an ellipsis", 40.0, 440.0, 14.0, 400, C::black(0.8), 260.0);
    });
    let pixels = off.read(&gpu);
    let path = std::path::Path::new(out).join("selftest.png");
    match save_png(&gpu.wic, &path, 800, 500, &pixels, true) {
        Ok(_) => log!("selftest ok -> {}", path.display()),
        Err(e) => log!("selftest png failed: {e}"),
    }
}
