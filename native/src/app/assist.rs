// Bagley in the app: what he is told about the PC (Ctx), what comes of his answers (Do), his
// timers, the weather he asks for and the big model he passes a question to.
use super::*;
use crate::bagley::brain::{About, Answer, Brain, Ctx, Do, Hp, Media, Power, Side, Sky, Song};
use crate::bagley::parse::App as Named;
use crate::bagley::say::Lang;
use crate::bagley::timers::{Kind as Due, Timers};
use crate::bagley::{llm, voice};
use crate::ui::bagley::PanelAct;

/// What came back from a worker, with what was asked.
pub enum Heard {
    Sky { asked: String, place: String, day: usize, about: About, lang: Lang, got: std::result::Result<Sky, bool> },
    Model { asked: String, lost: Answer, got: Option<llm::Reply> },
}

/// Seconds since 1970, and what to add to get the time here.
fn clock() -> (i64, i64) {
    use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    let n = |f: FILETIME| ((f.dwHighDateTime as i64) << 32 | f.dwLowDateTime as i64) / 10_000_000;
    unsafe {
        let u = windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime();
        let mut l = u;
        let _ = FileTimeToLocalFileTime(&u, &mut l);
        // (in whole minutes: the two are not read at the same moment)
        (n(u) - 11_644_473_600, ((n(l) - n(u)) as f64 / 60.0).round() as i64 * 60)
    }
}

/// The weather of the next days. Err(true): no connection, Err(false): no such place.
fn forecast(place: &str, l: Lang) -> std::result::Result<Sky, bool> {
    let g = info::http_get("geocoding-api.open-meteo.com", &format!("/v1/search?count=1&language={}&format=json&name={}", l.of("hr", "en"), info::url_enc(place))).ok_or(true)?;
    let g: Value = serde_json::from_str(&g).map_err(|_| true)?;
    let p = &g["results"][0];
    let (Some(lat), Some(lon)) = (p["latitude"].as_f64(), p["longitude"].as_f64()) else { return Err(false) };
    let w = info::http_get(
        "api.open-meteo.com",
        &format!("/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,weather_code,is_day,apparent_temperature&hourly=temperature_2m,weather_code&daily=temperature_2m_max,temperature_2m_min,weather_code,precipitation_probability_max&forecast_days=7&timezone=auto"),
    )
    .ok_or(true)?;
    let w: Value = serde_json::from_str(&w).map_err(|_| true)?;
    sky_of(p["name"].as_str().unwrap_or(place), &w).ok_or(true)
}
fn sky_of(place: &str, w: &Value) -> Option<Sky> {
    let (c, h, d) = (&w["current"], &w["hourly"], &w["daily"]);
    let f = |v: &Value| v.as_f64().unwrap_or(0.0) as f32;
    let hour = c["time"].as_str()?.get(..13)?.to_string();
    let first = h["time"].as_array()?.iter().position(|t| t.as_str().is_some_and(|t| t.get(..13) == Some(&hour))).unwrap_or(0);
    let hours = (first + 1..first + 25).filter_map(|i| Some((h["time"][i].as_str()?.get(11..13)?.parse().ok()?, f(&h["temperature_2m"][i]), h["weather_code"][i].as_i64()? as i32))).collect();
    let days: Vec<_> = (0..d["time"].as_array()?.len()).map(|i| (f(&d["temperature_2m_max"][i]), f(&d["temperature_2m_min"][i]), d["weather_code"][i].as_i64().unwrap_or(0) as i32, f(&d["precipitation_probability_max"][i]) as u8)).collect();
    if days.is_empty() {
        return None;
    }
    Some(Sky { place: place.into(), temp: f(&c["temperature_2m"]), feels: f(&c["apparent_temperature"]), code: c["weather_code"].as_i64()? as i32, day: c["is_day"] != 0, hours, days })
}

impl App {
    fn bagley_on(&self) -> bool {
        self.settings.get("bagley.on").as_bool().unwrap_or(true)
    }

    /// He is loaded when he is needed first.
    fn brain(&mut self) -> &mut Brain {
        let only = match self.settings.str("bagley.lang").as_str() {
            "hr" => Some(Lang::Hr),
            "en" => Some(Lang::En),
            _ => None,
        };
        if self.brain.is_none() {
            // he starts in Croatian where there is such a keyboard, and goes on in the language
            // he is spoken to
            let mut v = [windows::Win32::UI::Input::KeyboardAndMouse::HKL::default(); 16];
            let n = unsafe { GetKeyboardLayoutList(Some(&mut v)) } as usize;
            let hr = v.iter().take(n).any(|k| k.0 as usize & 0x3ff == 0x1a);
            let mut b = Brain::new(if hr { Lang::Hr } else { Lang::En });
            b.timers = Timers::from_json(&self.settings.get("bagley.timers"));
            self.brain = Some(b);
        }
        let b = self.brain.as_mut().unwrap();
        b.only = only;
        b
    }

    fn bagley_ctx(&self) -> Ctx {
        let (now, offset) = clock();
        let i = &self.st.info;
        let mut apps: Vec<Named> = self.apps.index.iter().map(|a| Named { id: a.id.clone(), name: a.name.clone() }).collect();
        // what is only in the Dock
        for d in self.st.dock.iter().filter(|d| !apps.iter().any(|a| a.name.eq_ignore_ascii_case(&d.name))).collect::<Vec<_>>() {
            apps.push(Named { id: format!("dock:{}", d.id), name: d.name.clone() });
        }
        let on = |k: &str| self.settings.get(k).as_bool();
        let about = i.about.clone().unwrap_or_default();
        let mut scenes = vec![("flux".to_string(), "Flux".to_string()), ("dancers".into(), "Neon Dancers".into())];
        scenes.extend(wall::scenes::SCENES.iter().map(|s| (s.0.to_string(), s.1.to_string())));
        Ctx {
            now,
            offset,
            clock24: self.st.clock24,
            apps,
            running: self.apps.running.iter().filter(|r| !r.windows.is_empty()).map(|r| Named { id: r.key.clone(), name: r.name.clone() }).collect(),
            front: if self.st.fg_finder { String::new() } else { self.st.fg_name.clone() },
            volume: i.vol.as_ref().map(|v| v.level),
            muted: i.vol.as_ref().is_some_and(|v| v.muted),
            mic_muted: i.mic.as_ref().map(|v| v.muted),
            brightness: self.bright.at(&self.cursor_mon().rc),
            dark: self.st.dark,
            bluetooth: i.bt,
            headphones: self.pods.pods().first().map(|p| (p.name.clone(), p.connected)),
            hp: i.pods.iter().filter(|p| p.shape != airpods::Shape::Speaker).max_by_key(|p| p.connected).map(airpods::about).filter(|a| !a.model.is_empty()).map(|a| Hp { model: a.model.into(), cancels: a.cancels, voices: a.voices, stem: a.switch.contains("stem") }),
            batteries: i.batteries.iter().filter_map(|g| g.pct.map(|p| (g.name.clone(), p))).collect(),
            song: i.media.as_ref().map(|m| Song { title: m.title.clone(), artist: m.artist.clone(), playing: m.playing }),
            sky: None,
            cpu: self.cpu.pct,
            mem: info::memory(),
            disk: info::disk(),
            uptime: info::uptime(),
            cpu_name: about.cpu,
            gpu_name: about.gpu,
            scenes,
            scene: self.settings.str("wallpaper.scene"),
            wall: on("wallpaper.on").unwrap_or(true),
            eq: on("eq.on").unwrap_or(false),
            preset: self.settings.str("eq.preset"),
            bass: self.settings.f("eq.bass", 0.0) as f32,
        }
    }

    pub(super) fn toggle_bagley(&mut self) {
        let t = now();
        if self.bagley.is_up() {
            self.bagley.hide(t);
            return;
        }
        if !self.bagley_on() || self.covered {
            return;
        }
        self.close_popup();
        self.spot.hide();
        self.pad.hide();
        self.alarm(false);
        // what he may be asked about
        self.st.info.vol = audio::volume(false);
        self.st.info.mic = audio::volume(true);
        self.worker.run(|| Bg::Media(info::media()));
        self.worker.run(|| Bg::Bt(info::bluetooth()));
        if self.st.info.about.is_none() {
            self.worker.run(|| Bg::About(info::about()));
        }
        let (c, m) = (self.bagley_ctx(), self.cursor_mon());
        let b = self.brain();
        let (ideas, lang) = (b.ideas(&c), b.only.unwrap_or(b.lang));
        self.bagley.show(&self.gpu, &m, ideas, lang, t);
        if let Some((a, _)) = self.rang.take().filter(|r| t - r.1 < 900.0) {
            self.bagley.push_answer("", a, t);
        }
    }

    pub(super) fn bagley_event(&mut self, e: &Ev) {
        for a in self.bagley.event(e) {
            match a {
                PanelAct::Close => {
                    self.bagley.hide(now());
                    voice::hush();
                }
                PanelAct::Dictate => self.pending_keys = Some((now() + 0.05, "win+h".into())),
                PanelAct::Ask(s) => self.bagley_ask(&s),
            }
        }
    }

    pub(super) fn bagley_ask(&mut self, text: &str) {
        let c = self.bagley_ctx();
        let a = self.brain().ask(text, &c);
        if a.lost && self.settings.get("bagley.local").as_bool().unwrap_or(true) {
            self.bagley.wait(text, now());
            let (asked, l) = (text.to_string(), a.lang);
            self.worker.run(move || Bg::Bagley(Box::new(Heard::Model { got: llm::ask(&asked, l), asked, lost: a })));
            return;
        }
        self.bagley_answer(text, a);
    }

    fn bagley_answer(&mut self, asked: &str, a: Answer) {
        let sky = a.acts.iter().any(|d| matches!(d, Do::Sky { .. }));
        if a.hide {
            self.bagley.vanish();
        } else if sky {
            self.bagley.wait(asked, now());
        } else {
            self.bagley.push_answer(asked, a.clone(), now());
        }
        if !sky && self.settings.get("bagley.voice").as_bool().unwrap_or(true) {
            voice::speak(&a.say, a.lang);
        }
        for d in a.acts {
            self.bagley_do(asked, a.lang, d);
        }
    }

    pub(super) fn bagley_heard(&mut self, h: Heard) {
        let c = self.bagley_ctx();
        let (asked, a) = match h {
            Heard::Sky { asked, place, day, about, lang, got } => {
                let b = self.brain();
                let a = match got {
                    Ok(s) => b.sky(&s, day, about, lang),
                    Err(offline) => b.no_sky(&place, offline, lang),
                };
                (asked, a)
            }
            Heard::Model { asked, lost, got } => {
                let b = self.brain();
                let a = match got {
                    Some(llm::Reply::Text(s)) => {
                        b.answered();
                        Answer { say: s, lang: lost.lang, ..Default::default() }
                    }
                    Some(llm::Reply::Tool(name, args)) => b.tool(&name, &args, &c, lost.lang).unwrap_or(lost),
                    None => lost,
                };
                (asked, a)
            }
        };
        // (closed meanwhile: then it is not wanted any more)
        if self.bagley.is_up() {
            self.bagley_answer(&asked, a);
        }
    }

    /// The windows of an app he named: an id of Ctx::running or of Ctx::apps.
    fn named_windows(&self, a: &Named) -> Vec<HWND> {
        let all = |r: &apps::Running| r.windows.iter().map(|w| w.hwnd).collect::<Vec<_>>();
        if let Some(r) = self.apps.running.iter().find(|r| r.key == a.id) {
            return all(r);
        }
        let id = a.id.strip_prefix("dock:").map_or_else(|| format!("app:{}", a.id), |s| s.to_string());
        if let Some((_, rs)) = self.apps.find_item(&self.pinned(), &id) {
            return rs.iter().flat_map(all).collect();
        }
        self.apps.running.iter().filter(|r| r.name.eq_ignore_ascii_case(&a.name)).flat_map(all).collect()
    }

    fn bagley_do(&mut self, asked: &str, lang: Lang, d: Do) {
        match d {
            Do::Open(a) => self.act(match a.id.strip_prefix("dock:") {
                Some(id) => Act::DockClick(id.into()),
                None => Act::LaunchIndex(a.id),
            }),
            Do::Switch(a) => {
                if let Some(h) = self.named_windows(&a).first() {
                    win::focus(*h);
                }
            }
            Do::Close(a) => self.to_windows(&a, "close"),
            Do::Hide(a) => self.to_windows(&a, "minimize"),
            Do::CloseFront => self.act(Act::WinOp("close".into())),
            Do::HideFront => self.act(Act::WinOp("minimize".into())),
            Do::HideOthers => self.act(Act::AppOp("hideOthers".into())),
            Do::CloseAll(but) => {
                let keep = but.map(|a| self.named_windows(&a)).unwrap_or_default();
                for w in self.apps.running.iter().flat_map(|r| r.windows.iter()).filter(|w| !keep.contains(&w.hwnd)) {
                    win::window_op(w.hwnd, "close");
                }
                self.t_apps = now() + 0.8;
            }
            Do::Desktop => self.act(Act::Keys("win+d".into())),
            Do::Window(side, None) => self.place_window(side),
            Do::Window(side, Some(a)) => self.place_next = Some((a, side, now() + 15.0)), // once it is there
            Do::Volume(v) => self.act(Act::Volume(v)),
            Do::Mute(m) => self.act(Act::Mute(m)),
            Do::MicMute(m) => self.act(Act::MicMute(m)),
            Do::Brightness(v) => self.bright.set_all(v),
            Do::Dark(d) => self.act(Act::DarkMode(d)),
            Do::Bluetooth(on) => self.act(Act::Bluetooth(on)),
            Do::Headphones(on) => {
                if let Some(p) = self.pods.pods().first() {
                    self.pods.connect(p.id, on);
                }
            }
            Do::Media(m) => self.act(Act::Media(
                match m {
                    Media::Play => "play",
                    Media::Pause => "pause",
                    Media::Next => "next",
                    Media::Prev => "prev",
                }
                .into(),
            )),
            Do::Url(u) => self.act(Act::Uri(u)),
            Do::Folder("pc") => self.act(Act::Explorer("shell:MyComputerFolder".into())),
            Do::Folder("trash") => self.act(Act::Explorer("shell:RecycleBinFolder".into())),
            Do::Folder(f) => self.act(Act::Folder(f.into())),
            Do::Settings => self.act(Act::Open("settings".into())),
            Do::Scene(id) => self.act(Act::WallScene(id)),
            Do::Wall(on) => self.set("wallpaper.on", json!(on)),
            Do::Eq(on, preset) => {
                self.set("eq.on", json!(on));
                if let Some(p) = preset {
                    self.set("eq.preset", json!(p));
                }
            }
            Do::Bass(db) => self.set("eq.bass", json!(db.round())),
            Do::Power(p) => self.act(Act::Power(
                match p {
                    Power::Lock => "lock",
                    Power::Sleep => "sleep",
                    Power::Restart => "restart",
                    Power::Shutdown => "shutdown",
                    Power::SignOut => "logout",
                }
                .into(),
            )),
            Do::EmptyTrash => self.act(Act::EmptyTrash),
            Do::Screenshot => self.pending_keys = Some((now() + 0.3, "win+shift+s".into())),
            Do::Note(s) => {
                let old = self.settings.str("widgets.notes.text");
                let all = if old.trim().is_empty() { s } else { format!("{}\n{s}", old.trim_end()) };
                self.act(Act::NotesText(all));
                if self.settings.get("widgets.notes.on").as_bool() == Some(false) {
                    self.set("widgets.notes.on", json!(true)); // or nobody would find it
                }
            }
            Do::Sky { place, day, about } => {
                let place = if place.is_empty() { self.settings.str("widgets.weather.city") } else { place };
                let asked = asked.to_string();
                self.worker.run(move || {
                    let got = if place.trim().is_empty() { Err(false) } else { forecast(place.trim(), lang) };
                    Bg::Bagley(Box::new(Heard::Sky { asked, place, day, about, lang, got }))
                });
            }
            Do::Timers => self.save_timers(),
        }
    }

    fn to_windows(&mut self, a: &Named, op: &str) {
        for h in self.named_windows(a) {
            win::window_op(h, op);
        }
        self.t_apps = now() + 0.8;
    }

    /// The window in front, to a half of its display or over all of it.
    fn place_window(&mut self, side: Side) {
        match side {
            Side::Left => self.act(Act::Keys("win+left".into())),
            Side::Right => self.act(Act::Keys("win+right".into())),
            Side::Min => self.act(Act::WinOp("minimize".into())),
            Side::Full if !self.last_app.is_invalid() && !win::maximized(self.last_app) => self.act(Act::WinOp("zoom".into())),
            Side::Full => {}
        }
    }

    fn save_timers(&mut self) {
        if let Some(b) = &self.brain {
            let v = b.timers.to_json();
            self.settings.set("bagley.timers", v.clone());
            self.st.settings["bagley"]["timers"] = v;
        }
    }

    /// The next timers for the lock screen: what they are called, and when they go off.
    pub(super) fn lock_timers(&self) -> Vec<(String, f64)> {
        let Some(b) = &self.brain else { return vec![] };
        let ((n, off), t) = (clock(), now());
        b.timers.sorted(off).iter().filter(|i| i.kind == Due::Timer).take(3).map(|i| (i.label.clone(), t + i.left(n, off) as f64)).collect()
    }

    /// Once a second: what goes off now, and a window that was to be put somewhere.
    pub(super) fn bagley_second(&mut self) {
        if let Some((a, side, until)) = self.place_next.clone() {
            if let Some(h) = self.named_windows(&a).first().copied() {
                self.place_next = None;
                self.last_app = h;
                self.place_window(side);
            } else if now() > until {
                self.place_next = None;
            }
        }
        if self.alarm_until > 0.0 && now() > self.alarm_until {
            self.alarm(false);
        }
        if !self.bagley_on() || self.brain.is_none() && self.settings.get("bagley.timers").as_array().is_none_or(|v| v.is_empty()) {
            return;
        }
        let (n, off) = clock();
        let due = self.brain().timers.due(n, off);
        if due.is_empty() {
            return;
        }
        let c = self.bagley_ctx();
        let a = self.brain().rang(&due, &c);
        self.save_timers();
        self.alarm(true);
        if self.bagley.is_up() {
            self.bagley.push_answer("", a.clone(), now());
        } else {
            let hr = a.lang == Lang::Hr;
            let title = match due[0].item.kind {
                Due::Timer if hr => "Timer je gotov",
                Due::Timer => "The timer is done",
                Due::Alarm if hr => "Budilica",
                Due::Alarm => "Alarm",
                Due::Reminder if hr => "Podsjetnik",
                Due::Reminder => "Reminder",
            };
            self.banner("Bagley", "bagley", title, &a.say);
            self.rang = Some((a, now()));
        }
    }

    /// Windows' own alarm sound, for a quarter of a minute or until he is opened.
    pub(super) fn alarm(&mut self, on: bool) {
        use windows::Win32::Media::Audio::*;
        if !on && self.alarm_until == 0.0 || session::sandbox() {
            return; // (a test is not to be heard)
        }
        self.alarm_until = if on { now() + 15.0 } else { 0.0 };
        let wav = HSTRING::from(format!("{}\\Media\\Alarm01.wav", std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into())));
        unsafe {
            let _ = if on { PlaySoundW(&wav, None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT | SND_LOOP) } else { PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0)) };
        }
    }

    pub(super) fn tick_bagley(&mut self, t: f64) {
        let none = Timers::default();
        self.bagley.tick(&self.gpu, self.brain.as_ref().map_or(&none, |b| &b.timers), t);
    }
    pub(super) fn paint_bagley(&mut self) -> bool {
        let none = Timers::default();
        let timers = self.brain.as_ref().map_or(&none, |b| &b.timers);
        let (imgs, icons, apps, dock) = (&mut self.imgs, &mut self.icons, &self.apps, &self.st.dock);
        self.bagley.paint(&self.gpu, &self.st, timers, clock(), now(), &mut |p, r, id| {
            let src = if id.starts_with("art:") {
                id.to_string()
            } else if let Some(a) = apps.find_index(id) {
                a.icon_src.clone()
            } else if let Some(r) = apps.running.iter().find(|r| r.key == id) {
                r.icon_src.clone()
            } else if let Some(d) = id.strip_prefix("dock:").and_then(|i| dock.iter().find(|d| d.id == i)) {
                d.icon_src.clone().unwrap_or_default()
            } else {
                return false;
            };
            match imgs.get(p.gpu, icons, &src) {
                Some(i) => {
                    ui::art::draw_icon(p, i, r, &Default::default());
                    true
                }
                None => false,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_here() {
        let (n, off) = clock();
        let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        assert!((n - real).abs() <= 1 && off % 900 == 0 && off.abs() <= 15 * 3600);
        let l = crate::ui::local_time();
        assert_eq!((n + off).rem_euclid(86400) / 3600, l.wHour as i64);
    }

    #[test]
    fn what_the_weather_says() {
        let hours: Vec<String> = (0..48).map(|h| format!("2027-01-{:02}T{:02}:00", 1 + h / 24, h % 24)).collect();
        let w = json!({
            "current": { "time": "2027-01-01T21:15", "temperature_2m": 2.4, "apparent_temperature": -1.0, "weather_code": 3, "is_day": 0 },
            "hourly": { "time": hours, "temperature_2m": vec![1.5; 48], "weather_code": vec![71; 48] },
            "daily": { "time": ["2027-01-01", "2027-01-02"], "temperature_2m_max": [3.8, 1.2], "temperature_2m_min": [-0.6, -3.4], "weather_code": [73, 71], "precipitation_probability_max": [70, null] }
        });
        let s = sky_of("Osijek", &w).unwrap();
        assert_eq!((s.place.as_str(), s.temp, s.code, s.day), ("Osijek", 2.4, 3, false));
        assert_eq!((s.hours[0], s.hours.len()), ((22, 1.5, 71), 24));
        assert_eq!(s.days, [(3.8, -0.6, 73, 70), (1.2, -3.4, 71, 0)]);
        assert_eq!(sky_of("x", &json!({})), None);
    }
}
