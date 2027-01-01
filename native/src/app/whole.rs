// The whole app, run on a desktop of its own that is never on a screen: everything opens, the
// lock comes and goes, Bagley does what he is told, and at the end it is quiet again. In a
// process of its own, because a new thread always starts on the desktop of its process.
//   cargo test the_whole_app -- --ignored
use super::*;
use windows::Win32::System::StationsAndDesktops::*;

const DESKTOP: &str = "MacDesktopWhole";

/// The name of the desktop this thread is on.
fn here() -> String {
    unsafe {
        let Ok(d) = GetThreadDesktop(GetCurrentThreadId()) else { return String::new() };
        let mut name = [0u16; 64];
        let _ = GetUserObjectInformationW(HANDLE(d.0), UOI_NAME, Some(name.as_mut_ptr() as _), 128, None);
        crate::util::from_wide(&name)
    }
}

#[test]
#[ignore = "runs the whole app, on a desktop of its own"]
fn the_whole_app() {
    if std::env::var_os("MACDESKTOP_WHOLE").is_some() {
        assert_eq!(here(), DESKTOP, "never on the user's desktop");
        assert!(session::sandbox());
        return inside();
    }
    let data = std::env::temp_dir().join("mac-desktop-whole");
    std::fs::create_dir_all(&data).unwrap();
    let set = json!({
        "wallpaper": { "quality": "low", "fps": 30 }, "notifications": { "mac": false },
        "bagley": { "on": true, "voice": false, "local": false, "lang": "hr", "timers": [] },
        "airpods": { "card": false, "earPause": false, "lowBattery": false }, "widgets": { "notes": { "text": "" } },
    });
    std::fs::write(data.join("settings.json"), set.to_string()).unwrap();
    unsafe {
        let _desk = CreateDesktopW(&HSTRING::from(DESKTOP), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None).unwrap();
        std::env::set_var("MACDESKTOP_DATA", &data);
        std::env::set_var("MACDESKTOP_WHOLE", "1");
        let exe = std::env::current_exe().unwrap();
        let mut line = crate::util::wide(&format!("\"{}\" --ignored --exact app::whole::the_whole_app --nocapture", exe.display()));
        let mut desk = crate::util::wide(DESKTOP);
        use std::os::windows::io::AsRawHandle;
        let (out, err) = (HANDLE(std::io::stdout().as_raw_handle()), HANDLE(std::io::stderr().as_raw_handle()));
        let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(desk.as_mut_ptr()), dwFlags: STARTF_USESTDHANDLES, hStdOutput: out, hStdError: err, ..Default::default() };
        let mut pi = PROCESS_INFORMATION::default();
        CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, true, PROCESS_CREATION_FLAGS(0), None, None, &si, &mut pi).unwrap();
        let mut code = 1;
        if WaitForSingleObject(pi.hProcess, 100_000) != WAIT_OBJECT_0 {
            let _ = TerminateProcess(pi.hProcess, 1);
        }
        let _ = GetExitCodeProcess(pi.hProcess, &mut code);
        assert_eq!(code, 0);
    }
}

fn run(a: &mut App, secs: f64) -> u32 {
    let end = now() + secs;
    let mut n = 0;
    while now() < end {
        a.turn();
        n += 1;
    }
    n
}
fn until(a: &mut App, secs: f64, what: &str, f: impl Fn(&App) -> bool) {
    let t = now();
    while !f(a) {
        assert!(now() < t + secs, "waited {secs} s in vain: {what}");
        a.turn();
    }
    println!("{what}: after {:.2} s", now() - t);
}

fn inside() {
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    ui::register_class();
    let t0 = now();
    let mut a = App::new().unwrap();
    println!("started in {:.2} s, {} displays", now() - t0, a.mons.len());
    let mon = a.mons[0];
    until(&mut a, 15.0, "the apps are known", |a| !a.apps.index.is_empty());
    until(&mut a, 15.0, "the wallpaper runs", |a| a.wall.as_ref().is_some_and(|w| w.shared.frames.load(Relaxed) > 5));
    // (the Dock hides by itself)
    assert!(a.bars.iter().any(|b| b.win.shown) && !a.docks.is_empty() && !a.gaming, "full screen {:?}", a.fullscreen_mon);

    // every menu
    for k in ["apple", "app", "file", "edit", "view", "go", "window", "help", "control", "clock", "wifi", "battery", "input"] {
        a.act(Act::ToggleMenu { kind: k.into(), x: 300, y: 30, right: false, mon: 0 });
        run(&mut a, 0.12);
        a.close_popup();
    }
    for what in ["settings", "settings:displays", "settings:bagley", "about", "music", "spotlight", "launchpad", "launchpad"] {
        a.act(Act::Open(what.into()));
        run(&mut a, 0.25);
    }
    a.close_popup();
    a.spot.hide();
    println!("menus and panels opened");

    // the read-out and the headphones
    a.show_level(ui::hud::Kind::Volume, 0.4);
    assert!(a.hud.animating());
    let pods = ui::airpods::sample(airpods::Shape::Tips);
    a.card.show(&a.gpu, &mon, pods, now());
    run(&mut a, 1.0);
    assert!(a.card.shows().is_some());
    a.card.hide();

    // Bagley: Win+B, and what he does
    a.event(Ev::App(M_HOT, b'B' as usize, (WITH_WIN as isize) << 2));
    until(&mut a, 1.0, "Bagley is up", |a| a.bagley.is_up());
    run(&mut a, 0.5);
    a.bagley_ask("promijeni pozadinu na ocean");
    assert_eq!(a.settings.str("wallpaper.scene"), "ocean");
    a.bagley_ask("zapiši kupiti kruh");
    assert_eq!(a.settings.str("widgets.notes.text").to_lowercase(), "kupiti kruh");
    a.bagley_ask("i mlijeko na popis");
    a.bagley_ask("stavi tajmer jednu sekundu");
    assert_eq!(a.settings.get("bagley.timers").as_array().map(|v| v.len()), Some(1));
    assert_eq!(a.lock_timers().len(), 1);
    a.toggle_bagley();
    until(&mut a, 4.0, "the timer went off", |a| a.rang.is_some());
    assert!(a.banners.animating(), "it says so, also where other banners are off");
    assert_eq!(a.settings.get("bagley.timers").as_array().map(|v| v.len()), Some(0));

    // the lock: everything else is covered and waits, and comes back
    a.act(Act::Power("lock".into()));
    until(&mut a, 3.0, "locked", |a| a.covered);
    a.banner("Chat", "x", "Somebody", "something private");
    a.banner("Chat", "x", "Somebody", "something else");
    assert_eq!(a.waiting.iter().map(|n| n.n).collect::<Vec<_>>(), [2]);
    run(&mut a, 2.0);
    assert!(a.covered && a.lock.is_up());
    a.toggle_bagley();
    assert!(!a.bagley.is_up(), "nothing opens over the lock");
    a.lock.session(8);
    until(&mut a, 5.0, "open again", |a| !a.covered && !a.lock.is_up());
    assert!(a.waiting.is_empty() && a.bars.iter().any(|b| b.win.shown));

    // the pictures of the Launchpad's other pages do not stay, those of its first one do
    // (at the very first start only some of them are made by now)
    let first: Vec<String> = a.pad.first_page().filter(|s| a.imgs.map.contains_key(*s)).cloned().collect();
    a.imgs.map.extend((0..200).map(|i| (format!("page {i}"), None)));
    a.shed_icons(now() + 60.0);
    println!("{} pictures stay", a.imgs.map.len());
    assert!(!first.is_empty() && first.iter().all(|s| a.imgs.map.contains_key(s)));
    assert!(a.imgs.map.keys().all(|k| !k.starts_with("page ")));

    // and then it is quiet
    run(&mut a, 3.0);
    let n = run(&mut a, 3.0);
    println!("{n} turns in 3 quiet seconds");
    assert!(!a.animating() && n < 120, "{n} turns in 3 s");
    let m = crate::selftest::mem_mb();
    println!("memory: {:.0} MB private, {:.0} MB working set", m.0, m.1);
    a.shutdown();
}
