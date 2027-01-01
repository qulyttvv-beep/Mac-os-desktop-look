// `--ui-selftest <dir> [backdrop.png]`: renders every piece of the shell offscreen to PNGs
// (menu bar, Dock, menus, Control Center, calendar, settings, wallpaper picker, Spotlight,
// Launchpad, widgets) without showing a window or changing anything on the desktop.
// The sticky note is never rendered here.
use std::path::Path;

use crate::app::{load_pixels, Info, State};
use crate::gfx::Gpu;
use crate::settings::Settings;
use crate::sys::apps::{self, Apps};
use crate::sys::icons::Icons;
use crate::sys::{airpods, audio, info, win};
use crate::ui::dock::Dock;
use crate::ui::launchpad::Launchpad;
use crate::ui::menubar::MenuBar;
use crate::ui::popup::{Kind, Popup};
use crate::ui::spotlight::Spotlight;
use crate::ui::widgets::Widgets;
use crate::ui::{self, Ev, IconImages, Svgs};

fn pump(ms: u64) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    while std::time::Instant::now() < end {
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = ui::take_events();
}

pub fn run(out: &Path, backdrop: Option<&str>) {
    ui::set_capture(true);
    let gpu = Gpu::new().expect("gpu");
    ui::register_class();
    let msg = ui::message_window();
    let mons = ui::monitors();
    let (vx, vy, vw, vh) = crate::wall::virtual_rect();
    if let Some(b) = backdrop {
        if let Some((w, h, px)) = load_pixels(&gpu, b, 640) {
            gpu.set_backdrop(w, h, &px, (vx as f32, vy as f32), (vw as f32, vh as f32));
        }
    }
    let settings = Settings::load();
    let mut data = settings.data.clone();
    // the note is private: switched off for the test, its text dropped
    data["widgets"]["notes"]["on"] = serde_json::json!(false);
    data["widgets"]["notes"]["text"] = serde_json::json!("");
    let pinned = data["dock"]["pinned"].as_array().cloned().filter(|a| !a.is_empty()).unwrap_or_else(|| apps::default_pinned().as_array().cloned().unwrap_or_default());
    let mut apps = Apps::new();
    let t0 = std::time::Instant::now();
    apps.set_index(apps::read_index());
    let t_index = t0.elapsed().as_millis();
    apps.poll_running();
    apps.refresh_trash();
    let mut st = State {
        dark: info::dark_mode(),
        liquid_glass: data["appearance"]["liquidGlass"].as_bool().unwrap_or(true),
        svgs: Svgs::load(),
        fg_name: "Finder".into(),
        fg_finder: true,
        clock: ui::clock_text(data["menubar"]["clock24"].as_bool().unwrap_or(false), false, true),
        wifi: info::wifi(),
        online: true,
        power: win::power_status(),
        show_battery: true,
        dock: apps.dock_model(&pinned),
        trash_full: apps.trash_full,
        dock_size: data["dock"]["size"].as_f64().unwrap_or(52.0) as f32,
        dock_mag: data["dock"]["magnifyScale"].as_f64().unwrap_or(1.75) as f32,
        dock_magnify: true,
        dock_autohide: false,
        user: win::user_name(),
        widget_glass: data["appearance"]["widgetStyle"].as_str() != Some("classic"),
        clock24: data["menubar"]["clock24"].as_bool().unwrap_or(false),
        info: Info::default(),
        settings: data.clone(),
        wall_kind: None,
        music: Default::default(),
        fg_fills: false,
        extras: vec![],
        input: "HR".into(),
        layouts: vec![],
    };
    st.info.vol = audio::volume(false);
    st.info.mic = audio::volume(true);
    st.info.outs = audio::devices(false);
    st.info.bt = info::bluetooth();
    {
        // what is really there, and something of every kind for the pictures
        use crate::sys::gear::{self, Gear, Kind};
        st.info.pods = vec![airpods::Pods { connected: true, ..crate::ui::airpods::sample(airpods::Shape::Tips) }];
        st.info.gear = gear::read();
        crate::log!("ui selftest: {} devices say their battery", st.info.gear.len());
        for (name, kind, pct, step, charging) in [("DualSense", Kind::Controller, Some(85), None, true), ("Xbox controller", Kind::Controller, None, Some("Medium"), false), ("MX Master 3S", Kind::Mouse, Some(45), None, false), ("Keyboard K380", Kind::Keyboard, Some(14), None, false)] {
            if !st.info.gear.iter().any(|g| g.name == name) {
                st.info.gear.push(Gear { name: name.into(), kind, pct, step, charging, more: String::new() });
            }
        }
        st.info.batteries = gear::list(&st.info.pods, &st.info.gear);
    }
    st.info.media = Some(info::Media { title: "Midnight City".into(), artist: "M83".into(), playing: true, app: String::new() });
    st.info.about = Some(info::about());
    // a made-up spectrum for the Music panel
    st.music.playing = true;
    st.music.bpm = 124.0;
    st.music.conf = 0.8;
    st.music.phase = 0.1;
    for (i, b) in st.music.bars.iter_mut().enumerate() {
        let t = i as f32 / 23.0;
        *b = (0.85 - t * 0.55 + 0.15 * (t * 19.0).sin()).clamp(0.05, 1.0);
    }
    st.music.band = [0.8, 0.65, 0.5, 0.4, 0.3];
    st.info.weather = Some(info::Weather { place: "Osijek".into(), temp: 4.0, feels: 1.0, code: 2, is_day: true, hi: 7.0, lo: -1.0, hourly: vec![], error: None });
    let mut cpu = info::Cpu::new();
    cpu.sample();
    std::thread::sleep(std::time::Duration::from_millis(200));
    cpu.sample();
    st.info.cpu = cpu.pct;
    st.info.mem = info::memory();
    st.info.disk = info::disk();
    st.info.uptime = info::uptime();

    // icons: ask for all of them, give the worker a moment
    let mut icons = Icons::new(msg);
    let mut imgs = IconImages::new();
    let mut srcs: Vec<String> = st.dock.iter().filter_map(|d| d.icon_src.clone()).collect();
    srcs.extend(apps.index.iter().take(60).map(|a| a.icon_src.clone()));
    for s in &srcs {
        let _ = icons.get(s);
    }
    pump(2500);
    let _ = icons.take_done();

    let m0 = mons[0];
    let save = |name: &str| out.join(format!("ui-{name}.png"));

    // menu bar
    let mut mb = MenuBar::new(&gpu);
    mb.place(&gpu, &m0);
    mb.win.capture = Some(save("menubar"));
    mb.paint(&gpu, &st);
    // the same with other programs' icons (made-up ones), put away and all out
    st.extras = sample_extras();
    st.layouts = crate::sys::input::layouts();
    for (name, more) in [("menubar-extras", false), ("menubar-more", true)] {
        mb.show_more(more);
        mb.win.capture = Some(save(name));
        mb.paint(&gpu, &st);
    }
    let mut tip = crate::ui::tip::Tip::new(&gpu);
    tip.want("Discord  \r\n3 new messages", m0.rc.left + 300, m0.rc.top + 30);
    std::thread::sleep(std::time::Duration::from_millis(600));
    tip.tick(&gpu, Some(m0));
    tip.win.capture = Some(save("tip"));
    tip.paint(&gpu, st.dark);
    tip.hide();

    // Dock: at rest, then magnified under the pointer
    let mut dock = Dock::new(&gpu);
    dock.configure(&st);
    dock.place(&gpu, &m0);
    dock.win.capture = Some(save("dock-rest"));
    dock.paint(&gpu, &st, &mut imgs, &mut icons);
    dock.set_mode(crate::ui::dock::Mode::Invoked);
    dock.win.capture = Some(save("dock-game"));
    dock.paint(&gpu, &st, &mut imgs, &mut icons);
    dock.set_mode(crate::ui::dock::Mode::Desktop);
    let r = dock.shelf();
    dock.force_hover(r.x + r.w * 0.3, r.y + r.h * 0.5);
    dock.win.capture = Some(save("dock-magnified"));
    dock.paint(&gpu, &st, &mut imgs, &mut icons);
    // repaint so the tooltip uses the hits of the magnified layout
    dock.force_hover(r.x + r.w * 0.3, r.y + r.h * 0.5);
    dock.win.capture = Some(save("dock-magnified"));
    dock.paint(&gpu, &st, &mut imgs, &mut icons);

    // what programs say about themselves on their icons
    let plain = st.dock.clone();
    for (i, d) in st.dock.iter_mut().enumerate() {
        match i {
            2 => d.badge = "3".into(),
            3 => d.badge = "128".into(),
            4 => d.progress = Some((0.62, 2)),
            5 => d.progress = Some((0.3, 4)),
            6 => d.missing = true,
            7 => d.calls = true,
            8 => d.progress = Some((-1.0, 1)),
            9 => d.mark = Some(st.extras[1].px.clone()),
            _ => {}
        }
    }
    dock.force_hover(-1000.0, -1000.0);
    dock.configure(&st);
    dock.win.capture = Some(save("dock-states"));
    dock.paint(&gpu, &st, &mut imgs, &mut icons);
    st.dock = plain;
    dock.configure(&st);

    // popups
    let mut pop = Popup::new(&gpu);
    let bx = m0.rc.left + 10;
    let by = m0.rc.top + 28;
    let right = m0.rc.right - 10;
    let cx = (m0.rc.left + m0.rc.right) / 2;
    let cases: Vec<(&str, Kind, i32, bool)> = vec![
        ("menu-logo", Kind::Menu("logo".into()), bx, false),
        ("menu-file", Kind::Menu("menu:File".into()), bx + 120, false),
        ("menu-window", Kind::Menu("menu:Window".into()), bx + 120, false),
        ("menu-input", Kind::Menu("input".into()), right - 200, true),
        ("control", Kind::Control, right, true),
        ("clock", Kind::Clock, right, true),
        ("wifi", Kind::Wifi, right - 60, true),
        ("about", Kind::About, cx, false),
        ("settings", Kind::Settings, cx, false),
        ("wallpaper", Kind::Wallpaper, cx, false),
        ("confirm", Kind::Confirm("restart".into()), cx, false),
        ("eqsetup", Kind::EqSetup, cx, false),
        ("music", Kind::Music, cx, false),
    ];
    for (name, kind, x, r) in cases {
        let y = if matches!(kind, Kind::About | Kind::Settings | Kind::Wallpaper | Kind::Confirm(_) | Kind::EqSetup | Kind::Music) { by + 60 } else { by };
        pop.open(&gpu, &st, kind, x, y, r, false);
        // hover the third row of menus
        if name.starts_with("menu") {
            let e = Ev::Move(pop.win.hwnd, 40.0, 26.0 + 5.0 + 22.0 * 2.0 + 11.0 + 6.0);
            let mut acts = vec![];
            pop.paint(&gpu, &st);
            pop.event(&gpu, &st, &e, &mut acts);
        }
        pop.win.capture = Some(save(name));
        pop.paint(&gpu, &st);
        pop.close();
    }

    // every section of Desktop Settings
    let mut name = String::new();
    for i in 0..30 {
        pop.open(&gpu, &st, Kind::Settings, cx, by + 60, false, false);
        pop.paint(&gpu, &st);
        if i > 0 {
            pop.event(&gpu, &st, &Ev::Key(pop.win.hwnd, 0x28, true), &mut vec![]);
        }
        let now = pop.page_name(&st);
        if now == name {
            pop.close();
            break;
        }
        pop.win.capture = Some(save(&format!("settings-{i:02}")));
        pop.paint(&gpu, &st);
        name = now;
        pop.close();
    }

    // an icon's menu with the lists a program has (made up)
    let row = |t: &str| (t.to_string(), String::new(), Some(crate::app::Act::ClosePopup));
    let line = || ("-".to_string(), String::new(), None);
    let head = |t: &str| (t.to_string(), crate::ui::popup::HEAD.to_string(), None);
    let defs = vec![
        row("notes.txt - Editor"), line(),
        head("Recent"), row("shopping list.txt"), row("a rather long file name that does not fit into the menu at all, not even nearly.txt"), line(),
        row("New Window"), row("New Private Window"), line(),
        row("Remove from Dock"), row("Open Another Window"), row("Open as Administrator"), row("Show in Explorer"), line(),
        ("Application Not Responding".into(), String::new(), None), row("Quit"), row("Force Quit"),
    ];
    pop.open_list(&gpu, &st, Kind::DockMenu("sample".into()), defs, cx, m0.rc.bottom - 90);
    pop.paint(&gpu, &st);
    pop.event(&gpu, &st, &Ev::Move(pop.win.hwnd, 60.0, 26.0 + 5.0 + 22.0 * 3.0 + 11.0), &mut vec![]);
    pop.win.capture = Some(save("menu-dock"));
    pop.paint(&gpu, &st);
    pop.close();

    // Spotlight with a query
    let mut sp = Spotlight::new(&gpu);
    sp.show(&gpu, &m0);
    for c in "co".chars() {
        let mut acts = vec![];
        sp.event(&Ev::Char(sp.win.hwnd, c), &apps, &mut acts);
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    sp.win.capture = Some(save("spotlight"));
    sp.paint(&gpu, &st, &apps, &mut imgs, &mut icons);
    sp.win.capture = Some(save("spotlight"));
    sp.paint(&gpu, &st, &apps, &mut imgs, &mut icons);

    // Launchpad
    let mut lp = Launchpad::new(&gpu);
    lp.set_apps(&apps);
    lp.show(&gpu, &m0);
    std::thread::sleep(std::time::Duration::from_millis(300));
    lp.win.capture = Some(save("launchpad"));
    lp.paint(&gpu, &st, &mut imgs, &mut icons);

    // notification banners (made-up sample texts, nothing read from the machine)
    let mut bn = crate::ui::banner::Banners::new(&gpu);
    let t0 = crate::util::now() - 5.0;
    let icon = apps.index.first().map(|a| a.icon_src.clone());
    bn.push("Discord", "", icon, "Ana", "Are you coming tonight?", t0);
    bn.push("Bluetooth", "", None, "Redmi Buds battery low", "12% left. Charge it soon.", t0 + 0.5);
    bn.place(&gpu, &m0, crate::ui::menubar::H);
    bn.tick(t0 + 1.5);
    bn.win.capture = Some(save("banners"));
    bn.paint(&gpu, &st, &mut imgs, &mut icons, t0 + 1.5);
    let texts = crate::notify::toast_texts("<toast><visual><binding template=\"ToastGeneric\"><text>Title &amp; more</text><text>Line &lt;2&gt;</text><text placement=\"attribution\">via x</text></binding></visual></toast>");
    crate::log!("ui selftest: toast texts {:?}, names {} / {} / {}", texts, crate::notify::app_name("com.squirrel.Discord.Discord", ""), crate::notify::app_name("Microsoft.WindowsStore_8wekyb3d8bbwe!App", ""), crate::notify::app_name(r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe", ""));

    // widgets (not the note)
    let mut wg = Widgets::new();
    wg.configure(&gpu, &st, &mons);
    wg.capture_all(out);
    wg.paint(&gpu, &st);

    crate::log!("ui selftest: index {} apps in {} ms, {} running, dock {} items -> {}", apps.index.len(), t_index, apps.running.len(), st.dock.len(), out.display());
    // memory after building everything
    let pm = crate::selftest::mem_mb();
    crate::log!("ui selftest memory: {:.1} MB private, {:.1} MB working set", pm.0, pm.1);
}

/// Icons of programs that are not there: a coloured disc, a glyph, and so on.
fn sample_extras() -> Vec<crate::sys::tray::Extra> {
    let pic = |rgb: [u8; 3], ring: bool| {
        let mut px = vec![0u8; 32 * 32 * 4];
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            let (x, y) = ((i % 32) as f32 - 15.5, (i / 32) as f32 - 15.5);
            let d = (x * x + y * y).sqrt();
            let a = (15.0 - d).clamp(0.0, 1.0) * if ring { (d - 9.0).clamp(0.0, 1.0) } else { 1.0 };
            p.copy_from_slice(&[rgb[2], rgb[1], rgb[0], (a * 255.0) as u8]);
        }
        std::sync::Arc::new((32, 32, px))
    };
    [([88, 101, 242], false), ([235, 69, 58], false), ([255, 255, 255], true), ([48, 209, 88], false), ([255, 159, 10], true), ([255, 255, 255], false)]
        .iter()
        .enumerate()
        .map(|(i, (c, ring))| crate::sys::tray::Extra { key: i as u64 + 1, tip: format!("Sample {i}"), base: "sample.exe".into(), px: pic(*c, *ring), seq: 1, mono: *c == [255, 255, 255], pinned: i < 2 })
        .collect()
}

/// `--leak-test`: runs each periodic job of the shell many times offscreen and logs how much
/// private memory it leaves behind (nothing is shown; the note is never touched).
pub fn leak_test() {
    use std::time::Instant;
    ui::set_capture(true);
    let gpu = Gpu::new().expect("gpu");
    ui::register_class();
    let msg = ui::message_window();
    let mons = ui::monitors();
    let (vx, vy, vw, vh) = crate::wall::virtual_rect();
    let measure = |name: &str, n: usize, f: &mut dyn FnMut(usize)| {
        for i in 0..(n / 5).max(3) {
            f(i);
        }
        gpu.finish();
        let a = mem_mb().0;
        let c0 = gpu.cache_sizes();
        let t = Instant::now();
        for i in 0..n {
            f(i);
            if i % 50 == 49 {
                gpu.finish();
            }
        }
        gpu.finish();
        let b = mem_mb().0;
        let c1 = gpu.cache_sizes();
        crate::log!("leak {name}: {n}x {:+.2} MB = {:.0} B/call ({} ms) layouts {}->{} svgs {}->{} rust {:.1} MB", b - a, (b - a) * 1048576.0 / n as f64, t.elapsed().as_millis(), c0.0, c1.0, c0.1, c1.1, crate::rust_live_mb());
    };
    crate::log!("leak start {:.1} MB", mem_mb().0);
    let census0 = heap_census();

    measure("recycle-bin", 400, &mut |_| {
        let _ = win::recycle_bin_items();
    });
    let mut apps = Apps::new();
    apps.set_index(apps::read_index());
    measure("poll-running", 400, &mut |_| {
        let _ = apps.poll_running();
    });
    measure("foreground-describe", 2000, &mut |_| {
        let _ = win::foreground();
    });
    measure("wifi+online", 300, &mut |_| {
        let _ = info::wifi();
        let mut flags = windows::Win32::Networking::WinInet::INTERNET_CONNECTION(0);
        let _ = unsafe { windows::Win32::Networking::WinInet::InternetGetConnectedState(&mut flags, None) };
    });
    measure("power", 3000, &mut |_| {
        let _ = win::power_status();
    });
    measure("monitors", 2000, &mut |_| {
        let _ = ui::monitors();
    });
    measure("taskbar-hide", 300, &mut |_| win::taskbar_show(false));
    measure("volume", 400, &mut |_| {
        let _ = audio::volume(false);
    });
    measure("audio-devices", 200, &mut |_| {
        let _ = audio::devices(false);
    });
    measure("stats", 3000, &mut |_| {
        let _ = info::memory();
        let _ = info::disk();
        let _ = info::uptime();
    });
    // the Worker pattern: a new thread with COM per job
    let worker = |f: fn()| {
        let h = std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(move || {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                }
                f();
            })
            .unwrap();
        let _ = h.join();
    };
    measure("read-index (thread)", 8, &mut |_| {
        worker(|| {
            let _ = apps::read_index();
        })
    });
    measure("read-index (main)", 8, &mut |_| {
        let _ = apps::read_index();
    });
    measure("thread", 300, &mut |_| worker(|| {}));
    measure("thread+wifi", 200, &mut |_| {
        worker(|| {
            let _ = info::wifi();
        })
    });
    measure("bluetooth", 60, &mut |_| {
        worker(|| {
            let _ = info::bluetooth();
        })
    });
    measure("media", 60, &mut |_| {
        worker(|| {
            let _ = info::media();
        })
    });

    // drawing: same State as the selftest, notes off
    let settings = Settings::load();
    let mut data = settings.data.clone();
    data["widgets"]["notes"]["on"] = serde_json::json!(false);
    data["widgets"]["notes"]["text"] = serde_json::json!("");
    let pinned = data["dock"]["pinned"].as_array().cloned().filter(|a| !a.is_empty()).unwrap_or_else(|| apps::default_pinned().as_array().cloned().unwrap_or_default());
    let mut st = State { wifi: info::wifi(), power: win::power_status(), dock: apps.dock_model(&pinned), user: win::user_name(), settings: data.clone(), ..state() };
    let mut icons = Icons::new(msg);
    let mut imgs = IconImages::new();
    let m0 = mons[0];
    let mut bars: Vec<MenuBar> = mons.iter().map(|m| {
        let mut b = MenuBar::new(&gpu);
        b.place(&gpu, m);
        b.win.show(true);
        b
    }).collect();
    let mut dock = Dock::new(&gpu);
    dock.configure(&st);
    dock.place(&gpu, &m0);
    dock.win.show(true);
    let mut wg = Widgets::new();
    wg.configure(&gpu, &st, &mons);
    let mut cpu = info::Cpu::new();
    let mut px = vec![0u8; 640 * 180 * 4];
    measure("backdrop", 4000, &mut |i| {
        for (k, b) in px.iter_mut().enumerate() {
            *b = ((k + i * 7) % 251) as u8;
        }
        gpu.set_backdrop(640, 180, &px, (vx as f32, vy as f32), (vw as f32, vh as f32));
    });
    st.clock = "Wed 3 Dec 6:50".into();
    measure("paint-bars-same", 4000, &mut |_| {
        for b in &mut bars {
            b.paint(&gpu, &st);
        }
        gpu.end_frame();
    });
    measure("paint-bars-newtext", 4000, &mut |i| {
        st.clock = format!("Wed 3 Dec {}:{:02}:{:02}", i / 3600, (i / 60) % 60, i % 60);
        for b in &mut bars {
            b.paint(&gpu, &st);
        }
        gpu.end_frame();
    });
    measure("paint-dock", 4000, &mut |_| {
        dock.paint(&gpu, &st, &mut imgs, &mut icons);
        gpu.end_frame();
    });
    measure("paint-widgets-same", 4000, &mut |_| {
        wg.dirty_all();
        wg.paint(&gpu, &st);
        gpu.end_frame();
    });
    measure("paint-widgets-newstats", 4000, &mut |i| {
        cpu.sample();
        st.info.cpu = (i % 100) as f32;
        st.info.mem = info::memory();
        st.info.uptime = 100000 + i as u64 * 60;
        wg.dirty_all();
        wg.paint(&gpu, &st);
        gpu.end_frame();
    });
    measure("backdrop+widgets", 6000, &mut |i| {
        px[i % 1000] = i as u8;
        gpu.set_backdrop(640, 180, &px, (vx as f32, vy as f32), (vw as f32, vh as f32));
        wg.dirty_all();
        wg.paint(&gpu, &st);
        gpu.end_frame();
    });
    measure("backdrop+dock", 6000, &mut |i| {
        px[i % 1000] = i as u8;
        gpu.set_backdrop(640, 180, &px, (vx as f32, vy as f32), (vw as f32, vh as f32));
        dock.paint(&gpu, &st, &mut imgs, &mut icons);
        gpu.end_frame();
    });
    measure("backdrop+bars", 6000, &mut |i| {
        px[i % 1000] = i as u8;
        gpu.set_backdrop(640, 180, &px, (vx as f32, vy as f32), (vw as f32, vh as f32));
        for b in &mut bars {
            b.paint(&gpu, &st);
        }
        gpu.end_frame();
    });
    // every widget the way the desktop shows them: weather filled in, a note with made-up text
    let mut full = st.settings.clone();
    full["widgets"]["notes"]["on"] = serde_json::json!(true);
    full["widgets"]["notes"]["text"] = serde_json::json!("Leak test note\nline two with some words that wrap around the card\n- item\n- item");
    let st_full_settings = full;
    let old_settings = std::mem::replace(&mut st.settings, st_full_settings);
    st.info.weather = Some(info::Weather { place: "Test City".into(), temp: 4.0, feels: 1.0, code: 2, is_day: true, hi: 7.0, lo: -1.0, hourly: vec![], error: None });
    let mut wg2 = Widgets::new();
    wg2.configure(&gpu, &st, &mons);
    st.settings = old_settings;
    measure("backdrop+all-widgets", 6000, &mut |i| {
        px[i % 1000] = i as u8;
        gpu.set_backdrop(640, 180, &px, (vx as f32, vy as f32), (vw as f32, vh as f32));
        wg2.dirty_all();
        wg2.paint(&gpu, &st);
        gpu.end_frame();
    });
    drop(wg2);
    measure("backdrop+widgets-again", 6000, &mut |i| {
        px[i % 1000] = i as u8;
        gpu.set_backdrop(640, 180, &px, (vx as f32, vy as f32), (vw as f32, vh as f32));
        wg.dirty_all();
        wg.paint(&gpu, &st);
        gpu.end_frame();
    });
    pump(50);

    for l in census_diff(&census0, &heap_census()) {
        crate::log!("leak census (ui) {l}");
    }
    // the wallpaper thread's frame (Flux + feed + occlusion), offscreen
    let census1 = heap_census();
    crate::wall::leak_probe(&mut |name, n, f| measure(name, n, f));
    for l in census_diff(&census1, &heap_census()) {
        crate::log!("leak census (wall) {l}");
    }

    // the audio loopback thread for a while
    let lv = crate::wall::audio::spawn();
    lv.on.store(true, std::sync::atomic::Ordering::Relaxed);
    std::thread::sleep(std::time::Duration::from_secs(3));
    let a = mem_mb().0;
    std::thread::sleep(std::time::Duration::from_secs(30));
    crate::log!("leak audio-loopback 30 s: {:+.2} MB", mem_mb().0 - a);
    lv.on.store(false, std::sync::atomic::Ordering::Relaxed);
    crate::log!("leak end {:.1} MB", mem_mb().0);
}

/// `--leak-census`: the jobs that run every second or more often, measured by the process
/// heap alone (GPU memory coming and going does not blur it).
pub fn leak_census() {
    let run = |name: &str, f: &mut dyn FnMut()| {
        let a = heap_census();
        f();
        let b = heap_census();
        for l in census_diff(&a, &b) {
            crate::log!("census {name}: {l}");
        }
    };
    // the clock widget's work: hands at a new angle every time (offscreen target)
    {
        let gpu = Gpu::new().expect("gpu");
        let off = gpu.offscreen(400, 220).unwrap();
        run("clock-hands offscreen x2000", &mut || {
            for i in 0..2000 {
                gpu.paint(&off.rt, 400, 220, (0.0, 0.0), 1.0, false, &mut |p| {
                    let a = i as f32 * 0.1047;
                    let (s, c) = a.sin_cos();
                    for k in 0..60 {
                        let b = k as f32 / 60.0 * std::f32::consts::TAU;
                        let (bs, bc) = b.sin_cos();
                        p.line(100.0 + bs * 41.0, 100.0 - bc * 41.0, 100.0 + bs * 46.0, 100.0 - bc * 46.0, 0.8, crate::gfx::C::white(0.5));
                    }
                    p.line(100.0 - s * 9.0, 100.0 + c * 9.0, 100.0 + s * 39.0, 100.0 - c * 39.0, 0.62, crate::gfx::C::hex("#ff9500"));
                    p.line(100.0, 100.0, 100.0 + c * 35.0, 100.0 + s * 35.0, 1.5, crate::gfx::C::white(1.0));
                    p.circle(100.0, 100.0, 1.5, crate::gfx::C::white(1.0));
                });
                gpu.end_frame();
                if i % 50 == 0 {
                    gpu.finish();
                }
            }
            gpu.finish();
        });
    }
    if std::env::args().any(|a| a == "quick") {
        return;
    }
    // like the desktop: five widget-sized windows, shown (off every display), glass + text
    // 10x a second with a new backdrop 20x a second, for a minute; Present(0) against Present(1)
    {
        let gpu = Gpu::new().expect("gpu");
        ui::register_class();
        let mut wins: Vec<ui::Win> = (0..5)
            .map(|k| {
                let mut w = ui::Win::new(&gpu, ui::Style::Desktop, "leak probe");
                w.place(&gpu, -30000 + k * 420, -30000, 404.0, 224.0, 1.0);
                w.show(true);
                w
            })
            .collect();
        let mut px = vec![0u8; 480 * 135 * 4];
        for _ in 0..30 {
            gpu.set_backdrop(480, 135, &px, (0.0, 0.0), (5120.0, 1440.0));
            for w in &mut wins {
                w.draw(&gpu, false, &mut |p| {
                    p.glass(crate::gfx::R::new(30.0, 30.0, 344.0, 164.0), &crate::gfx::Glass { shadow: 0.22, ..crate::gfx::Glass::new(24.0) });
                    p.text("System", 46.0, 44.0, 14.0, 700, crate::gfx::C::white(1.0), 0.0);
                });
            }
            pump(1);
        }
        for interval in [0u32, 1, 0] {
            crate::gfx::PRESENT_INTERVAL.store(interval, std::sync::atomic::Ordering::Relaxed);
            run(&format!("desktop-like Present({interval}) 60s"), &mut || {
                let t0 = std::time::Instant::now();
                let mut i = 0usize;
                while t0.elapsed().as_secs_f32() < 60.0 {
                    px[i % 5000] = i as u8;
                    gpu.set_backdrop(480, 135, &px, (0.0, 0.0), (5120.0, 1440.0));
                    if i % 2 == 0 {
                        for w in &mut wins {
                            w.draw(&gpu, false, &mut |p| {
                                p.glass(crate::gfx::R::new(30.0, 30.0, 344.0, 164.0), &crate::gfx::Glass { shadow: 0.22, ..crate::gfx::Glass::new(24.0) });
                                p.text("System", 46.0, 44.0, 14.0, 700, crate::gfx::C::white(1.0), 0.0);
                            });
                        }
                        gpu.end_frame();
                    }
                    pump(1);
                    std::thread::sleep(std::time::Duration::from_millis(49));
                    i += 1;
                }
            });
        }
        crate::gfx::PRESENT_INTERVAL.store(0, std::sync::atomic::Ordering::Relaxed);
        for w in &mut wins {
            w.show(false);
        }
    }
    // which way of presenting leaks: one fresh window per variant, shown but off every display
    {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let gpu = Gpu::new().expect("gpu");
        ui::register_class();
        let pumpf = || unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            let _ = ui::take_events();
        };
        let variants: [(&str, bool, u32, f32, u32); 6] = [
            ("d2d-once sequential present0", false, 0, 0.0, 1),
            ("d2d-once sequential present1", false, 1, 0.0, 1),
            ("d2d-once discard present1", true, 1, 0.0, 1),
            ("d2d-per-frame sequential present0", false, 0, 0.0, 2),
            ("d2d-offscreen+copy sequential present0", false, 0, 0.0, 3),
            ("d2d-offscreen+copy discard present1", true, 1, 0.0, 3),
        ];
        for (name, discard, interval, hz, mode) in variants {
            let cls = crate::util::WStr::new("MacDesktopUI");
            let t = crate::util::WStr::new("leak probe");
            let hwnd = unsafe { CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE, cls.pcwstr(), t.pcwstr(), WS_POPUP, -30000, -30000, 400, 220, None, None, Some(windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default().into()), None) };
            let Ok(hwnd) = hwnd else { continue };
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNA);
            }
            run(&format!("present {name} 15s"), &mut || gpu.present_probe(hwnd, discard, interval, hz, 15.0, mode, &pumpf));
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
    // a widget-like window that is really shown (placed off every display), glass + text at full rate
    {
        let gpu = Gpu::new().expect("gpu");
        ui::register_class();
        let mut px = vec![0u8; 480 * 135 * 4];
        let mut win = ui::Win::new(&gpu, ui::Style::Desktop, "leak probe");
        win.place(&gpu, -30000, -30000, 404.0, 224.0, 1.0);
        win.show(true);
        run("shown window glass+present x3000", &mut || {
            for i in 0..3000 {
                px[i % 5000] = i as u8;
                gpu.set_backdrop(480, 135, &px, (0.0, 0.0), (5120.0, 1440.0));
                win.draw(&gpu, false, &mut |p| {
                    p.glass(crate::gfx::R::new(30.0, 30.0, 344.0, 164.0), &crate::gfx::Glass { shadow: 0.22, ..crate::gfx::Glass::new(24.0) });
                    p.text("System", 46.0, 44.0, 14.0, 700, crate::gfx::C::white(1.0), 0.0);
                });
                gpu.end_frame();
                if i % 20 == 0 {
                    pump(1);
                }
            }
        });
        run("shown window present only x3000", &mut || {
            for i in 0..3000 {
                win.draw(&gpu, false, &mut |p| {
                    p.fill(crate::gfx::R::new(0.0, 0.0, 50.0, 50.0), crate::gfx::C::white(1.0));
                });
                if i % 20 == 0 {
                    pump(1);
                }
            }
        });
        win.show(false);
    }
    run("audio-default-id x300", &mut || unsafe {
        use windows::Win32::Media::Audio::*;
        use windows::Win32::System::Com::*;
        if let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) {
            for _ in 0..300 {
                if let Ok(d) = en.GetDefaultAudioEndpoint(eRender, eConsole) {
                    let _ = d.GetId().map(|p| crate::util::from_pwstr(p));
                }
            }
        }
    });
    run("occlusion-path x300", &mut || {
        for _ in 0..300 {
            crate::wall::occlusion_probe();
        }
    });
    run("cursor+fg+clock x1000", &mut || {
        for _ in 0..1000 {
            let _ = win::cursor();
            let _ = win::foreground();
            let _ = ui::clock_text(true, false, true);
        }
    });
    run("dwmflush x60", &mut || {
        for _ in 0..60 {
            unsafe {
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
            }
        }
    });
    run("audio-loopback 60s", &mut || {
        let lv = crate::wall::audio::spawn();
        lv.on.store(true, std::sync::atomic::Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_secs(60));
        lv.on.store(false, std::sync::atomic::Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_millis(500));
    });
}

/// What lives in the process heap: block counts by size and, for blocks that start with a
/// pointer into a loaded module (a C++/COM object's vtable), by that module. Two censuses
/// apart in time show who keeps allocating.
#[derive(Clone)]
pub struct Census {
    pub mods: Vec<String>,
    pub per_mod: Vec<(u64, u64)>, // (blocks, bytes) per module; last = no module
    pub refs: Vec<(u64, u64)>,    // blocks >= 1 KB by the first module any of their first 512 bytes points into
    pub hist: Vec<(u64, u64)>,    // (blocks, bytes) per 16-byte size class up to 64 KB; last = bigger
    pub blocks: u64,
    pub bytes: u64,
}

pub fn modules() -> Vec<(usize, usize, String)> {
    use windows::Win32::System::ProcessStatus::*;
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut out = vec![];
    unsafe {
        let p = GetCurrentProcess();
        let mut hm = vec![windows::Win32::Foundation::HMODULE::default(); 1024];
        let mut need = 0u32;
        if EnumProcessModules(p, hm.as_mut_ptr(), (hm.len() * 8) as u32, &mut need).is_ok() {
            for &m in hm.iter().take((need / 8) as usize) {
                let mut mi = MODULEINFO::default();
                if GetModuleInformation(p, m, &mut mi, std::mem::size_of::<MODULEINFO>() as u32).is_ok() {
                    let mut name = [0u16; 260];
                    let n = GetModuleBaseNameW(p, Some(m), &mut name);
                    out.push((mi.lpBaseOfDll as usize, mi.lpBaseOfDll as usize + mi.SizeOfImage as usize, String::from_utf16_lossy(&name[..n as usize])));
                }
            }
        }
    }
    out.sort_by_key(|m| m.0);
    out
}

pub fn heap_census() -> Census {
    use windows::Win32::System::Memory::*;
    let mods = modules();
    let mut per_mod = vec![(0u64, 0u64); mods.len() + 1];
    let mut refs = vec![(0u64, 0u64); mods.len() + 1];
    let mut hist = vec![(0u64, 0u64); 4097];
    let find = |q: usize| -> Option<usize> {
        let i = mods.partition_point(|m| m.0 <= q);
        if i > 0 && q < mods[i - 1].1 {
            Some(i - 1)
        } else {
            None
        }
    };
    let (mut blocks, mut bytes) = (0u64, 0u64);
    unsafe {
        if let Ok(h) = GetProcessHeap() {
            if HeapLock(h).is_ok() {
                let mut e = PROCESS_HEAP_ENTRY::default();
                while HeapWalk(h, &mut e).is_ok() {
                    if e.wFlags & 0x0004 == 0 {
                        continue;
                    }
                    let sz = e.cbData as u64;
                    let b = ((sz / 16) as usize).min(4096);
                    hist[b].0 += 1;
                    hist[b].1 += sz;
                    blocks += 1;
                    bytes += sz;
                    let mut idx = mods.len();
                    if sz >= 8 && !e.lpData.is_null() {
                        if let Some(i) = find(*(e.lpData as *const usize)) {
                            idx = i;
                        }
                    }
                    per_mod[idx].0 += 1;
                    per_mod[idx].1 += sz;
                    if sz >= 1024 && !e.lpData.is_null() && (e.lpData as usize) % 8 == 0 {
                        let n = (sz as usize).min(512) / 8;
                        let q = e.lpData as *const usize;
                        let r = (0..n).find_map(|k| find(*q.add(k))).unwrap_or(mods.len());
                        refs[r].0 += 1;
                        refs[r].1 += sz;
                    }
                }
                let _ = HeapUnlock(h);
            }
        }
    }
    Census { mods: mods.into_iter().map(|m| m.2).collect(), per_mod, refs, hist, blocks, bytes }
}

/// The growth from `a` to `b`, as one log line per kind.
pub fn census_diff(a: &Census, b: &Census) -> Vec<String> {
    let mut out = vec![format!("heap: {} blocks {:.1} MB -> {} blocks {:.1} MB", a.blocks, a.bytes as f64 / 1048576.0, b.blocks, b.bytes as f64 / 1048576.0)];
    let name = |c: &Census, i: usize| if i < c.mods.len() { c.mods[i].clone() } else { "(no vtable)".into() };
    let mut m: Vec<(String, i64, i64)> = (0..b.per_mod.len())
        .map(|i| {
            let n = name(b, i);
            let prev = (0..a.per_mod.len()).find(|&j| name(a, j) == n).map(|j| a.per_mod[j]).unwrap_or((0, 0));
            (n, b.per_mod[i].0 as i64 - prev.0 as i64, b.per_mod[i].1 as i64 - prev.1 as i64)
        })
        .collect();
    m.sort_by_key(|x| -x.2.abs());
    out.push(format!("heap by module: {}", m.iter().take(8).map(|x| format!("{} {:+} ({:+.2} MB)", x.0, x.1, x.2 as f64 / 1048576.0)).collect::<Vec<_>>().join(", ")));
    let mut r: Vec<(String, i64, i64)> = (0..b.refs.len())
        .map(|i| {
            let n = name(b, i);
            let prev = (0..a.refs.len()).find(|&j| name(a, j) == n).map(|j| a.refs[j]).unwrap_or((0, 0));
            (if i < b.mods.len() { n } else { "(no pointers)".into() }, b.refs[i].0 as i64 - prev.0 as i64, b.refs[i].1 as i64 - prev.1 as i64)
        })
        .collect();
    r.sort_by_key(|x| -x.2.abs());
    out.push(format!("heap >=1KB by referenced module: {}", r.iter().take(8).map(|x| format!("{} {:+} ({:+.2} MB)", x.0, x.1, x.2 as f64 / 1048576.0)).collect::<Vec<_>>().join(", ")));
    let mut h: Vec<(usize, i64, i64)> = (0..b.hist.len()).map(|i| (i, b.hist[i].0 as i64 - a.hist[i].0 as i64, b.hist[i].1 as i64 - a.hist[i].1 as i64)).collect();
    h.sort_by_key(|x| -x.2.abs());
    out.push(format!("heap by size: {}", h.iter().take(10).map(|x| format!("{}B {:+} ({:+.2} MB)", if x.0 == 4096 { ">64K".to_string() } else { (x.0 * 16).to_string() }, x.1, x.2 as f64 / 1048576.0)).collect::<Vec<_>>().join(", ")));
    out
}

/// (private MB, working set MB) of this process.
pub fn mem_mb() -> (f64, f64) {
    use windows::Win32::System::ProcessStatus::*;
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32);
    }
    (c.PrivateUsage as f64 / 1048576.0, c.WorkingSetSize as f64 / 1048576.0)
}

/// `--layer-test`: a click-through-capable bar window must still be drawn (DirectComposition
/// + WS_EX_LAYERED) and must let clicks through only when asked. Shows a small test window
/// for about a second; only the share of red / green pixels is measured, no picture is kept.
pub fn layer_test() {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::WindowFromPoint;
    let gpu = Gpu::new().expect("gpu");
    ui::register_class();
    let (x, y, w, h) = (40, 420, 240, 60);
    let mut win = ui::Win::new(&gpu, ui::Style::Bar, "Layer Test");
    win.place(&gpu, x, y, w as f32, h as f32, 1.0);
    win.show(true);
    let measure = |want: (u8, u8, u8)| -> f32 {
        unsafe {
            let sdc = GetDC(None);
            let mdc = CreateCompatibleDC(Some(sdc));
            let bmp = CreateCompatibleBitmap(sdc, w, h);
            let old = SelectObject(mdc, bmp.into());
            let _ = BitBlt(mdc, 0, 0, w, h, Some(sdc), x, y, SRCCOPY | CAPTUREBLT);
            let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
            let mut px = vec![0u8; (w * h * 4) as usize];
            GetDIBits(mdc, bmp, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
            SelectObject(mdc, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mdc);
            ReleaseDC(None, sdc);
            let n = px.chunks_exact(4).filter(|p| (p[2] as i32 - want.0 as i32).abs() < 40 && (p[1] as i32 - want.1 as i32).abs() < 40 && (p[0] as i32 - want.2 as i32).abs() < 40).count();
            px.iter_mut().for_each(|b| *b = 0);
            n as f32 / (w * h) as f32
        }
    };
    let hit = |hwnd| unsafe { WindowFromPoint(POINT { x: x + 20, y: y + 20 }) == hwnd };
    win.draw(&gpu, false, &mut |p| p.fill(crate::gfx::R::new(0.0, 0.0, p.w, p.h), crate::gfx::C::rgba(255, 0, 0, 1.0)));
    pump(400);
    let red = measure((255, 0, 0));
    let hit_solid = hit(win.hwnd);
    win.set_through(true);
    pump(150);
    let hit_through = hit(win.hwnd);
    win.draw(&gpu, false, &mut |p| p.fill(crate::gfx::R::new(0.0, 0.0, p.w, p.h), crate::gfx::C::rgba(0, 255, 0, 1.0)));
    pump(400);
    let green = measure((0, 255, 0));
    win.set_through(false);
    pump(150);
    let hit_back = hit(win.hwnd);
    win.show(false);
    crate::log!("layer test: red {:.2} green {:.2} | hit solid {} through {} back {}", red, green, hit_solid, hit_through, hit_back);
}

/// A State for the previews: nothing of this PC or its user in it.
pub fn state() -> State {
    State {
        dark: true,
        liquid_glass: true,
        svgs: Svgs::load(),
        fg_name: "Finder".into(),
        fg_finder: true,
        clock: String::new(),
        wifi: Default::default(),
        online: true,
        power: Default::default(),
        show_battery: true,
        dock: vec![],
        trash_full: false,
        dock_size: 52.0,
        dock_mag: 1.75,
        dock_magnify: true,
        dock_autohide: false,
        user: "User".into(),
        widget_glass: true,
        clock24: true,
        info: Info::default(),
        settings: serde_json::json!({}),
        wall_kind: None,
        music: Default::default(),
        fg_fills: false,
        extras: vec![],
        input: "HR".into(),
        layouts: vec![],
    }
}
