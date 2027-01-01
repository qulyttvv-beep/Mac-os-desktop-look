// Bagley's head. A sentence and what the shell knows (Ctx) go in; what to say, what to do (Do) and
// a card to show come out (Answer). The small model says what is wanted, the rules find what it is
// about. Nothing here touches Windows, so all of it can be tested. What it is not sure of it asks
// about, and what cannot be taken back it does only after a clear yes.
use super::model::{plain, Guess, Model};
use super::names::*;
use super::parse::*;
use super::say::*;
use super::timers::{Due, Item, Kind, Timers};
use crate::ui::spotlight::calc;
use crate::util::Rng;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

/// The weather of a place. `days[0]` is today.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sky {
    pub place: String,
    pub temp: f32,
    pub feels: f32,
    /// the weather code of the WMO
    pub code: i32,
    pub day: bool,
    /// the next hours: hour of the day, temperature, code
    pub hours: Vec<(u8, f32, i32)>,
    /// highest, lowest, code, chance of rain or snow (0..100)
    pub days: Vec<(f32, f32, i32, u8)>,
}

/// A model of headphones: "AirPods Pro, 1st generation".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hp {
    pub model: String,
    pub cancels: Option<bool>,
    pub voices: Option<bool>,
    /// it is switched by holding a stem
    pub stem: bool,
}

/// What the shell knows at this moment.
#[derive(Clone, Debug, Default)]
pub struct Ctx {
    /// seconds since 1970 (UTC), and what to add to get the time here
    pub now: i64,
    pub offset: i64,
    pub clock24: bool,
    /// what can be started; what runs and has windows (ids of its own)
    pub apps: Vec<App>,
    pub running: Vec<App>,
    /// the name of the app in front, empty on the bare desktop
    pub front: String,
    /// 0..1; None: there is no such thing here
    pub volume: Option<f32>,
    pub muted: bool,
    pub mic_muted: Option<bool>,
    pub brightness: Option<f32>,
    pub dark: bool,
    pub bluetooth: Option<bool>,
    /// the paired headphones, and whether they are connected
    pub headphones: Option<(String, bool)>,
    /// which ones they are and what they can do, when that is known
    pub hp: Option<Hp>,
    pub batteries: Vec<(String, u8)>,
    pub song: Option<Song>,
    pub sky: Option<Sky>,
    /// percent; (all, used) in bytes; (all, used) in bytes; seconds
    pub cpu: f32,
    pub mem: (u64, u64),
    pub disk: Option<(u64, u64)>,
    pub uptime: u64,
    /// "AMD Ryzen 5 5600", "NVIDIA GeForce RTX 3060"
    pub cpu_name: String,
    pub gpu_name: String,
    /// the live wallpapers (id, name), the one there is, and whether it is on
    pub scenes: Vec<(String, String)>,
    pub scene: String,
    pub wall: bool,
    pub eq: bool,
    pub preset: String,
    /// 0..15 dB
    pub bass: f32,
}
impl Ctx {
    pub fn local(&self) -> i64 {
        self.now + self.offset
    }
    fn today(&self) -> i64 {
        self.local().div_euclid(86400)
    }
    fn hour(&self) -> i64 {
        self.local().rem_euclid(86400) / 3600
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Full,
    Min,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    Play,
    Pause,
    Next,
    Prev,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Lock,
    Sleep,
    Restart,
    Shutdown,
    SignOut,
}

/// What a question about the weather wants to know.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum About {
    #[default]
    All,
    Rain,
    Snow,
    Cold,
    Warm,
}

/// Something for the shell to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// start it (an id of `Ctx::apps`)
    Open(App),
    /// bring it to the front (an id of `Ctx::running`, like in the next ones)
    Switch(App),
    Close(App),
    Hide(App),
    CloseFront,
    HideFront,
    HideOthers,
    /// everything but this one
    CloseAll(Option<App>),
    Desktop,
    /// the window in front, or that of an app (which may have been started a moment ago)
    Window(Side, Option<App>),
    Volume(f32),
    Mute(bool),
    /// true: nobody hears you
    MicMute(bool),
    Brightness(f32),
    Dark(bool),
    Bluetooth(bool),
    Headphones(bool),
    Media(Media),
    /// a web address or a "ms-settings:" page
    Url(String),
    /// desktop, documents, downloads, pictures, music, videos, home, pc, trash
    Folder(&'static str),
    /// the shell's own Settings
    Settings,
    Scene(String),
    Wall(bool),
    /// on or off, and with which preset
    Eq(bool, Option<&'static str>),
    Bass(f32),
    Power(Power),
    EmptyTrash,
    Screenshot,
    /// a line for the note on the desktop; he never reads it
    Note(String),
    /// Get the weather of a place ("" = the one in the settings) and hand it to `Brain::sky`.
    Sky { place: String, day: usize, about: About },
    /// The timers have changed: save them, look at `Timers::next` again.
    Timers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gauge {
    Sound,
    Light,
    Bass,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Card {
    /// timers by their id; they run down while the card shows
    Timers(Vec<u32>),
    Sky(Sky, usize),
    Song(Song),
    /// what was asked, what came out
    Sum(String, String),
    /// an app, and what happened to it
    App(App, String),
    Gauge(Gauge, f32, bool),
    /// one big thing with a line under it: the time, a date
    Big(String, String),
    List(Vec<(String, String)>),
    /// A question: what it is about, yes, no; `bad`: it cannot be taken back.
    Sure { text: String, yes: String, no: String, bad: bool },
    Note(String),
    Coin(bool),
    Dice(Vec<u8>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub say: String,
    pub lang: Lang,
    pub acts: Vec<Do>,
    pub card: Option<Card>,
    /// he asked something back and waits
    pub asks: bool,
    /// Not understood: the big model may have a go (llm.rs). `say` is for when there is none.
    pub lost: bool,
    /// the panel has to go away before the acts (a picture of the screen, the lock)
    pub hide: bool,
    /// what might be said next, in the user's language
    pub chips: Vec<String>,
    /// what it was taken for, and how sure that was
    pub intent: &'static str,
    pub p: f64,
}

/// One thing asked: the sentence, its words, and what goes with it.
struct Ask<'a> {
    text: &'a str,
    t: Vec<Tok>,
    l: Lang,
    c: &'a Ctx,
    /// one of several in a sentence: keep it short
    many: bool,
}
impl Ask<'_> {
    fn has(&self, words: &str) -> bool {
        words.split(' ').any(|w| self.t.iter().any(|t| t.w == w))
    }
}

/// What headphones are called.
const EARS: &str = "airpods airpodsi airpodsima airpodse airpodsa slusalice slusalica slusalicama slusalicu earbuds earphones headphones headset buds";

enum Wait {
    /// do this on a yes, then say that
    Sure { acts: Vec<Do>, done: String, bad: bool },
    /// this is what it seemed to be: run it on a yes
    Meant { intent: &'static str, text: String },
    /// a part is missing; the answer is put after the text
    More { intent: &'static str, text: String },
    /// one of these timers
    Which(Vec<u32>),
}

struct Last {
    intent: &'static str,
    text: String,
    verb: String,
    at: i64,
}

#[derive(Default)]
struct Back {
    acts: Vec<Do>,
    /// timers it made, and those it took away
    made: Vec<u32>,
    gone: Vec<Item>,
}

pub struct Brain {
    model: Option<Model>,
    rng: Rng,
    pub timers: Timers,
    /// the language that is spoken; `only` when the settings say which
    pub lang: Lang,
    pub only: Option<Lang>,
    wait: Option<(Wait, i64)>,
    last: Option<Last>,
    back: Back,
    /// what came out of the last sum
    result: Option<f64>,
    /// the lines said last, so that the same one does not come twice
    said: Vec<(usize, usize)>,
}

/// How sure it has to be. What only talks may be wrong now and then, what closes things may not.
fn need(intent: &str) -> f64 {
    match intent {
        "restart" | "shutdown" | "signout" | "trash_empty" => 0.90,
        "close_all" | "sleep" | "lock" => 0.85,
        "app_close" | "app_hide" | "bt_off" | "hp_off" | "screenshot" | "note_add" | "timer_cancel" | "wall_off" => 0.72,
        "joke" | "greet" | "bye" | "thanks" | "who" | "help" | "how" | "praise" | "insult" | "yes" | "no" | "time" | "date" | "coin" | "dice" | "now_playing" | "timer_list" | "battery" | "repeat" | "calc" | "convert" => 0.50,
        _ => 0.62,
    }
}

/// What is asked back when it is not sure: "da stišam zvuk".
fn offer(intent: &str, l: Lang) -> Option<&'static str> {
    let (hr, en) = match intent {
        "vol_up" => ("pojačam zvuk", "turn the volume up"),
        "vol_down" => ("stišam zvuk", "turn the volume down"),
        "mute" => ("isključim zvuk", "mute the sound"),
        "unmute" => ("uključim zvuk", "turn the sound back on"),
        "mic_mute" => ("isključim mikrofon", "mute the microphone"),
        "bright_up" => ("pojačam svjetlinu", "make the screen brighter"),
        "bright_down" => ("smanjim svjetlinu", "dim the screen"),
        "dark_on" => ("uključim tamni način", "switch to dark mode"),
        "dark_off" => ("uključim svijetli način", "switch to light mode"),
        "play" => ("pustim glazbu", "play the music"),
        "pause" => ("pauziram glazbu", "pause the music"),
        "next" => ("pustim sljedeću pjesmu", "skip to the next song"),
        "show_desktop" => ("pokažem radnu površinu", "show the desktop"),
        "wall_next" => ("promijenim pozadinu", "change the wallpaper"),
        "lock" => ("zaključam računalo", "lock the PC"),
        "screenshot" => ("snimim zaslon", "take a screenshot"),
        "weather" => ("pogledam vrijeme", "check the weather"),
        "timer_list" => ("pokažem timere", "show the timers"),
        "bt_on" => ("uključim Bluetooth", "turn Bluetooth on"),
        "bt_off" => ("isključim Bluetooth", "turn Bluetooth off"),
        "hp_on" => ("spojim slušalice", "connect the headphones"),
        _ => return None,
    };
    Some(l.of(hr, en))
}

/// Their text is anything at all: only a plain command may follow them in a sentence.
const FREE: [&str; 10] = ["web_search", "youtube", "wikipedia", "maps", "note_add", "remind_set", "choose", "calc", "convert", "random_num"];
/// Words without work in them, on either side of a command.
const TALK: [&str; 9] = ["greet", "thanks", "yes", "praise", "insult", "how", "bye", "who", "no"];

const MINUTE: i64 = 60;

fn say(l: Lang, s: impl Into<String>) -> Answer {
    Answer { say: s.into(), lang: l, ..Default::default() }
}
impl Answer {
    fn act(mut self, d: Do) -> Answer {
        self.acts.push(d);
        self
    }
    fn card(mut self, c: Card) -> Answer {
        self.card = Some(c);
        self
    }
    fn chip(mut self, l: Lang, hr: &str, en: &str) -> Answer {
        self.chips.push(l.of(hr, en).into());
        self
    }
    fn hide(mut self) -> Answer {
        self.hide = true;
        self
    }
}

impl Brain {
    pub fn new(lang: Lang) -> Brain {
        Brain { model: Model::load(), rng: Rng::new(), timers: Timers::default(), lang, only: None, wait: None, last: None, back: Back::default(), result: None, said: vec![] }
    }
    /// The same lines every time (tests, previews).
    pub fn seeded(lang: Lang, seed: u64) -> Brain {
        Brain { rng: Rng::seeded(seed), ..Brain::new(lang) }
    }

    fn guess(&self, text: &str) -> Guess {
        match &self.model {
            Some(m) => m.ask(text),
            None => Guess { name: "unknown", label: 0, p: 1.0, next: "unknown", next_p: 0.0, hr: 0.0 },
        }
    }
    /// One of a few ways to say it; the first is the plainest.
    fn pick(&mut self, a: &Ask, hr: &[&str], en: &[&str]) -> String {
        let v = if a.l.hr() { hr } else { en };
        if a.many || v.len() < 2 {
            return v.first().map(|s| s.to_string()).unwrap_or_default();
        }
        let key = v.as_ptr() as usize;
        let before = self.said.iter().find(|s| s.0 == key).map(|s| s.1);
        let mut i = (self.rng.next_u64() >> 20) as usize % v.len();
        if before == Some(i) {
            i = (i + 1) % v.len();
        }
        self.said.retain(|s| s.0 != key);
        self.said.push((key, i));
        v[i].to_string()
    }
    fn dice(&mut self, n: usize) -> usize {
        (self.rng.next_u64() >> 20) as usize % n.max(1)
    }

    // -------------------------------------------------------------- the conversation
    pub fn ask(&mut self, text: &str, c: &Ctx) -> Answer {
        let text = call(text);
        let t = toks(text);
        let g = self.guess(text);
        self.lang = self.only.unwrap_or(match g.hr {
            _ if both(&t, c) => self.lang,
            h if h > 0.6 => Lang::Hr,
            h if h < -0.6 => Lang::En,
            _ => self.lang,
        });
        let l = self.lang;
        // only his name was called
        if t.is_empty() {
            let a = Ask { text, t, l, c, many: false };
            return Answer { intent: "greet", p: 1.0, ..say(l, self.pick(&a, &["Slušam.", "Da?", "Tu sam."], &["I'm listening.", "Yes?", "Right here."])) };
        }
        // a question of his is open
        if let Some((w, at)) = self.wait.take() {
            if (0..180).contains(&(c.now - at)) {
                if let Some(r) = self.reply(w, text, &t, &g, c) {
                    return r;
                }
            }
        }
        if let Some(r) = self.follow(text, &t, &g, c) {
            return r;
        }
        let parts = self.split(text);
        if parts.len() == 1 {
            return self.one(text, &g, c, l, false);
        }
        let mut all = say(l, "");
        let mut before: Option<App> = None;
        let mut later: Option<Answer> = None;
        for (s, g) in &parts {
            let mut r = self.one(s, g, c, l, true);
            // "otvori chrome i stavi ga lijevo": that window
            for d in &mut r.acts {
                match d {
                    Do::Window(_, app @ None) if before.is_some() => *app = before.clone(),
                    Do::Open(a) | Do::Switch(a) => before = Some(a.clone()),
                    _ => {}
                }
            }
            if r.asks {
                // what is asked comes last
                later = Some(r);
                continue;
            }
            all.p = if all.p == 0.0 { r.p } else { all.p.min(r.p) };
            all.intent = r.intent;
            all.hide |= r.hide;
            all.acts.extend(r.acts);
            if r.card.is_some() {
                all.card = r.card;
            }
            if !r.say.is_empty() {
                all.say = format!("{} {}", all.say, r.say).trim().to_string();
            }
        }
        if let Some(r) = later {
            all.say = format!("{} {}", all.say, r.say).trim().to_string();
            (all.asks, all.card, all.chips, all.intent, all.p) = (true, r.card, r.chips, r.intent, r.p);
        } else {
            self.wait = None;
        }
        // the lock and the like only after everything else
        all.acts.sort_by_key(|d| matches!(d, Do::Power(_)) as u8);
        all
    }

    /// One command, or something to say no to.
    fn one(&mut self, text: &str, g: &Guess, c: &Ctx, l: Lang, many: bool) -> Answer {
        let t = toks(text);
        let a = Ask { text, t, l, c, many };
        let (intent, p) = self.rules(&a, g);
        let mut r = if intent == "unknown" {
            self.lost(&a)
        } else if p < need(intent) {
            match offer(intent, l).filter(|_| p > 0.4 && !many && a.t.len() <= 9) {
                Some(o) => {
                    self.wait = Some((Wait::Meant { intent, text: text.into() }, c.now));
                    let s = self.pick(&a, &["Nisam siguran da te razumijem. Da {}?", "Možda griješim. Da {}?"], &["I'm not sure I follow. Shall I {}?", "I may be wrong. Shall I {}?"]).replace("{}", o);
                    let mut r = say(l, s).chip(l, "Da", "Yes").chip(l, "Ne", "No");
                    (r.asks, r.lost) = (true, true);
                    r
                }
                None => self.lost(&a),
            }
        } else {
            self.run(intent, &a)
        };
        (r.intent, r.p) = (intent, p);
        if !r.lost && !matches!(intent, "repeat" | "more" | "less" | "undo") {
            let verb = a.t.iter().map(|t| t.w.as_str()).find(|w| VERBS.contains(w)).or(a.t.first().map(|t| t.w.as_str())).unwrap_or("").to_string();
            self.last = Some(Last { intent, text: text.into(), verb, at: c.now });
        }
        r
    }

    /// Where the rules know better than the model.
    fn rules(&self, a: &Ask, g: &Guess) -> (&'static str, f64) {
        let t = &a.t;
        let n = t.len();
        let talks = matches!(g.name, "note_add" | "remind_set" | "web_search" | "youtube" | "wikipedia" | "maps" | "alarm_set" | "timer_set");
        // "17*24", "20 posto od 150": it is a sum if it can be done as one
        if !talks && n >= 3 {
            let signs = t.iter().all(|x| x.w.chars().all(|c| c.is_ascii_digit() || "+-*/^%=().,x".contains(c)));
            if (signs || matches!(g.name, "calc" | "convert" | "unknown") || g.p < 0.8) && sum(t).is_some_and(|s| calc(&s).is_some() || s.contains("/0")) && (signs || g.name != "unknown" || g.p < 0.9) {
                return ("calc", 1.0);
            }
            if matches!(g.name, "calc" | "convert" | "unknown" | "days_until" | "web_search") && convert(t).is_some() && (g.name != "unknown" || g.p < 0.9) {
                return ("convert", 1.0);
            }
        }
        if !talks && n <= 6 && domain(a.text).is_some() {
            return ("site_open", 1.0);
        }
        // which headphones these are and what they can do: the model was never taught that
        if !talks && a.has(EARS) && a.has("generation generacija generacije generaciju gen model modela noise cancellation cancelling canceling anc transparency transparent transparentnost transparentni buka buku buke bukom ponistavanje ponistavanja ponistava propustaju propusta voices glasove") || !talks && a.has("transparency transparentnost transparentni anc") {
            return ("hp_info", 1.0);
        }
        // the bare name of a program
        if n <= 3 && matches!(g.name, "unknown" | "app_open" | "site_open") && g.p < 0.95 {
            if find_app(t, &a.c.apps).is_some_and(|f| f.score >= 96 && f.to - f.from == n) {
                return ("app_open", 0.95);
            }
        }
        // "idi na chrome": a program that is there goes before a page of that name
        if g.name == "site_open" && domain(a.text).is_none() && find_app(t, &a.c.apps).is_some_and(|f| f.score >= 95) {
            return ("app_open", g.p.max(0.7));
        }
        // what is said about a window with its name on it, not about the screen
        if g.name == "win_full" && g.p < 0.9 && a.has("svjetlinu svjetlina brightness") {
            return ("bright_set", g.p);
        }
        // two that are close and mean the same thing to do
        let twins = [("site_open", "app_open"), ("app_open", "folder_open"), ("vol_set", "vol_up"), ("vol_set", "vol_down"), ("vol_down", "mute"), ("bright_set", "bright_up"), ("bright_set", "bright_down"), ("time", "date"), ("calc", "convert"), ("app_close", "app_hide"), ("web_search", "wikipedia"), ("timer_set", "alarm_set"), ("alarm_set", "remind_set"), ("how", "greet"), ("wall_next", "wall_set"), ("play", "youtube"), ("dark_off", "dark_on"), ("coin", "dice")];
        if twins.iter().any(|w| (w.0, w.1) == (g.name, g.next) || (w.1, w.0) == (g.name, g.next)) {
            return (g.name, (g.p + g.next_p * 0.7).min(0.99));
        }
        (g.name, g.p)
    }

    /// Not understood: say so, and what could be said instead.
    fn lost(&mut self, a: &Ask) -> Answer {
        let q = a.text.trim_end().ends_with('?') || a.t.first().is_some_and(|w| ASKS.contains(&w.w.as_str())) || a.t.len() > 1 && ["li", "je"].contains(&a.t[1].w.as_str()) && a.t.len() > 3;
        let mut r = if q && a.t.len() >= 2 {
            let s = self.pick(a, &["To ne znam napamet. Da potražim na internetu?", "Izvan mog područja. Da pitam internet?"], &["That one's beyond me. Shall I look it up online?", "Not my field. Shall I ask the internet?"]);
            let q = a.text.trim_end_matches(['?', ' ', '.', '!']);
            self.wait = Some((Wait::Sure { acts: vec![Do::Url(search(q))], done: a.l.of("Evo, internet zna sve. Navodno.", "Here you are. The internet knows everything, allegedly.").into(), bad: false }, a.c.now));
            let mut r = say(a.l, s).chip(a.l, "Da", "Yes").chip(a.l, "Ne", "No");
            r.asks = true;
            r
        } else {
            let s = self.pick(a, &["To nisam razumio.", "Tu me gubiš.", "Nisam siguran što bih s tim."], &["I didn't get that.", "You've lost me there.", "I'm not sure what to do with that."]);
            let i = self.dice(TRY.len());
            let j = (i + 1 + self.dice(TRY.len() - 1)) % TRY.len();
            let (x, y) = (a.l.of(TRY[i].0, TRY[i].1), a.l.of(TRY[j].0, TRY[j].1));
            let mut r = say(a.l, format!("{s} {}", a.l.of("Probaj „{x}” ili „{y}”.", "Try “{x}” or “{y}”.").replace("{x}", x.trim_end_matches('?')).replace("{y}", y.trim_end_matches('?'))));
            r.chips = vec![x.into(), y.into()];
            r
        };
        r.lost = true;
        r
    }

    /// Several commands in a sentence. Each side of a cut must be one by itself; what follows may
    /// borrow the verb ("zatvori chrome i discord").
    fn split(&self, text: &str) -> Vec<(String, Guess)> {
        let t = toks(text);
        let joint = |k: usize| JOINTS.contains(&t[k].w.as_str());
        let comma = |k: usize| k > 0 && text[t[k - 1].end..t[k].at].contains([',', ';', '.', '!', '?', '\n']);
        let mut out: Vec<(String, Guess)> = vec![];
        let mut from = 0;
        let mut borrowed: Option<String> = None;
        let mut k = 1;
        while k < t.len() && out.len() < 6 {
            if !(joint(k) || comma(k)) || k <= from {
                k += 1;
                continue;
            }
            let mut r = k;
            while r < t.len() && joint(r) {
                r += 1;
            }
            if r >= t.len() {
                break;
            }
            let mut e = r + 1;
            while e < t.len() && !joint(e) && !comma(e) {
                e += 1;
            }
            let left = borrowed.clone().unwrap_or_else(|| text[t[from].at..t[k - 1].end].to_string());
            let lt = toks(&left);
            let gl = self.guess(&left);
            // "hej, otvori chrome": the greeting is no command
            if out.is_empty() && borrowed.is_none() && (TALK.contains(&gl.name) || k - from <= 1 && !VERBS.contains(&t[from].w.as_str()) && gl.p < 0.8) {
                let g = self.guess(&text[t[r].at..]);
                if g.name != "unknown" && !TALK.contains(&g.name) && g.p >= 0.8 && VERBS.contains(&t[r].w.as_str()) {
                    from = r;
                }
                k = e;
                continue;
            }
            let left_ok = gl.name != "unknown" && !TALK.contains(&gl.name) && gl.p >= need(gl.name).max(0.6);
            let verb = VERBS.contains(&t[r].w.as_str());
            let free = FREE.contains(&gl.name);
            let but = lt.iter().any(|w| ["osim", "except", "but", "izuzev"].contains(&w.w.as_str()));
            if !left_ok || (free || but) && !verb || bridged(&t, from, k, r) {
                k = e;
                continue;
            }
            let (short, long) = (&text[t[r].at..t[e - 1].end], &text[t[r].at..]);
            let mut best: Option<(String, Guess, bool)> = None;
            for s in [short, long] {
                let g = self.guess(s);
                if g.name != "unknown" && !TALK.contains(&g.name) && g.p >= if free { 0.9 } else { need(g.name).max(0.62) } && best.as_ref().is_none_or(|b| g.p > b.1.p + 0.1) {
                    best = Some((s.into(), g, false));
                }
            }
            if !verb && e - r <= 4 {
                if let Some(v) = lt.iter().map(|w| w.w.as_str()).find(|w| VERBS.contains(w)) {
                    let s = format!("{v} {short}");
                    let g = self.guess(&s);
                    if g.name != "unknown" && g.p >= need(g.name).max(0.7) {
                        best = Some((s, g, true));
                    }
                }
            }
            match best {
                Some((s, _, lent)) => {
                    out.push((left, gl));
                    from = r;
                    borrowed = lent.then_some(s);
                    k = e;
                }
                None => k = e,
            }
        }
        if out.is_empty() && from == 0 {
            return vec![(text.into(), self.guess(text))];
        }
        let s = borrowed.unwrap_or_else(|| text[t[from].at..].to_string());
        let g = self.guess(&s);
        out.push((s, g));
        out
    }

    /// The answer to a question of his.
    fn reply(&mut self, w: Wait, text: &str, t: &[Tok], g: &Guess, c: &Ctx) -> Option<Answer> {
        let l = self.lang;
        let first = t[0].w.as_str();
        let yes = t.len() <= 4 && (YES.contains(&first) && !t.iter().any(|w| NO.contains(&w.w.as_str())) || g.name == "yes" && g.p > 0.8);
        let no = t.len() <= 4 && (NO.contains(&first) || g.name == "no" && g.p > 0.7) && !(t.len() > 1 && NO.contains(&first) && find_app(&t[1..], &c.apps).is_some_and(|f| f.score > 90));
        let a = Ask { text, t: t.to_vec(), l, c, many: false };
        let never = |me: &mut Brain| Some(Answer { intent: "no", p: 1.0, ..say(l, me.pick(&a, &["U redu, ništa.", "Dobro, zaboravljeno.", "Kako hoćeš."], &["All right, never mind.", "Fine, forgotten.", "As you wish."])) });
        // something else that is quite clear goes before the question
        let other = !yes && !no && g.name != "unknown" && !TALK.contains(&g.name) && g.p >= 0.9 && t.len() >= 2 && VERBS.contains(&first);
        match w {
            Wait::Sure { acts, done, bad } => {
                if yes && !(bad && t.len() > 3 && !YES.contains(&first)) {
                    let hide = acts.iter().any(|a| matches!(a, Do::Power(_)));
                    return Some(Answer { acts, hide, intent: "yes", p: 1.0, ..say(l, done) });
                }
                if no {
                    return never(self);
                }
                None
            }
            Wait::Meant { intent, text: said } => {
                if yes {
                    let mut r = self.run(intent, &Ask { text: &said, t: toks(&said), l, c, many: false });
                    (r.intent, r.p) = (intent, 1.0);
                    self.last = Some(Last { intent, text: said, verb: String::new(), at: c.now });
                    return Some(r);
                }
                if no {
                    return never(self);
                }
                None
            }
            Wait::More { intent, text: said } => {
                if no && !matches!(intent, "note_add" | "remind_what") {
                    return never(self);
                }
                if other {
                    return None;
                }
                let whole = match intent {
                    "note_add" => format!("{} {text}", l.of("zapiši", "note")),
                    _ => format!("{said} {text}"),
                };
                let q = Ask { text: &whole, t: toks(&whole), l, c, many: false };
                let mut r = self.run(intent, &q);
                (r.intent, r.p) = (intent, 1.0);
                self.last = Some(Last { intent, text: whole.clone(), verb: String::new(), at: c.now });
                Some(r)
            }
            Wait::Which(ids) => {
                if no {
                    return never(self);
                }
                if other {
                    return None;
                }
                let n = numbers(t).first().map(|n| n.v as usize).or_else(|| t.iter().find_map(|w| ["prv", "drug", "trec", "cetvrt"].iter().position(|p| w.w.starts_with(p)).or_else(|| ["first", "second", "third", "fourth"].iter().position(|p| *p == w.w))).map(|i| i + 1));
                let all = a.has("sve svi oba obje all both everything");
                let pick: Vec<u32> = if all {
                    ids
                } else if let Some(i) = ids.iter().copied().find(|i| self.timers.get(*i).is_some_and(|i| !i.label.is_empty() && t.iter().any(|w| w.w.len() > 2 && plain(&i.label).contains(w.w.trim_end_matches(['a', 'e', 'i', 'u']))))) {
                    vec![i]
                } else if let Some(i) = n.filter(|n| (1..=ids.len()).contains(n)) {
                    vec![ids[i - 1]]
                } else {
                    return None;
                };
                let mut r = self.cancel(&a, &pick);
                (r.intent, r.p) = ("timer_cancel", 1.0);
                Some(r)
            }
        }
    }

    /// What only makes sense after what was said before: "i discord", "ne, spotify", "a sutra?".
    fn follow(&mut self, text: &str, t: &[Tok], g: &Guess, c: &Ctx) -> Option<Answer> {
        let l = self.lang;
        let (intent, before, verb) = match &self.last {
            Some(x) if (0..600).contains(&(c.now - x.at)) => (x.intent, x.text.clone(), x.verb.clone()),
            _ => return None,
        };
        let first = t[0].w.as_str();
        let go = |me: &mut Brain, intent: &'static str, text: &str| {
            let mut r = me.run(intent, &Ask { text, t: toks(text), l, c, many: false });
            (r.intent, r.p) = (intent, 1.0);
            me.last = Some(Last { intent, text: text.into(), verb: verb.clone(), at: c.now });
            Some(r)
        };
        // a sum goes on: "puta 2", "+ 5"
        if let Some(v) = self.result.filter(|_| matches!(intent, "calc" | "convert") && t.len() >= 2 && ["puta", "plus", "minus", "times", "+", "-", "*", "/", "podijeljeno", "divided", "x", "kroz"].contains(&first)) {
            return go(self, "calc", &format!("{v} {text}"));
        }
        // "još 5 minuta" on a running timer
        if intent == "timer_set" && ["jos", "another", "add", "dodaj"].contains(&first) {
            if let Some(d) = duration(t) {
                if let Some(i) = self.timers.items.iter_mut().rev().find(|i| i.kind == Kind::Timer) {
                    i.at += d.secs as i64;
                    i.len += d.secs as i64;
                    let (id, left) = (i.id, i.left(c.now, c.offset));
                    let mut r = say(l, l.of("Produženo. Ukupno još {}.", "Extended. {} to go.").replace("{}", &span(left, l))).act(Do::Timers).card(Card::Timers(vec![id]));
                    (r.intent, r.p) = ("timer_set", 1.0);
                    return Some(r);
                }
            }
        }
        // "koliko još" and "otkaži sve" after a timer are about timers
        if matches!(intent, "timer_set" | "alarm_set" | "remind_set" | "timer_list" | "timer_cancel") && !self.timers.items.is_empty() && t.len() <= 4 {
            let now = |r: &str| has_row(t, r);
            if now("koliko jos") || now("kolko jos") || now("how much longer") || now("how long left") || now("how much time") || now("time left") || now("jos koliko") {
                return go(self, "timer_list", "");
            }
            if ["otkazi", "ponisti", "obrisi", "makni", "cancel", "delete", "clear", "stop", "prekini"].contains(&first) && (t.len() == 1 || has(t, &["sve", "svi", "all", "ga", "ih", "to", "it", "them", "that"])) {
                return go(self, "timer_cancel", text);
            }
        }
        let no = NO.contains(&first) || ["krivo", "wrong", "nisam", "not"].contains(&first);
        let and = ["i", "and", "a", "pa", "te", "also", "takoder", "takodjer", "what", "how", "sto", "jos"].contains(&first);
        if !(no || and) || t.len() < 2 || t.len() > 8 {
            // "sutra?", "u splitu" after the weather
            if intent == "weather" && t.len() <= 3 && (g.name == "unknown" || g.p < 0.7) && (town(t, l.hr()).is_some_and(|x| x.locative.is_some()) || when(t, c.today(), false).is_some_and(|w| w.day.is_some())) {
                return go(self, "weather", text);
            }
            return None;
        }
        let drop = ["ne", "nee", "no", "nope", "nije", "krivo", "wrong", "nisam", "not", "i", "and", "a", "pa", "te", "also", "takoder", "takodjer", "nego", "vec", "mislio", "mislila", "sam", "mean", "meant", "to", "that", "one", "what", "how", "about", "sto", "je", "s", "sa", "with", "it", "its", "the", "jos", "znaci"];
        let k = t.iter().position(|w| !drop.contains(&w.w.as_str()))?;
        let (rest, rt) = (&text[t[k].at..], &t[k..]);
        // a whole command of its own needs no help
        if VERBS.contains(&rt[0].w.as_str()) && rt.len() > 1 {
            return None;
        }
        match intent {
            "weather" if when(rt, c.today(), false).is_some() || town(rt, l.hr()).is_some_and(|x| x.locative.is_some()) || rest.len() < text.len() && ["u", "in", "za", "for"].contains(&t[k].w.as_str()) => return go(self, "weather", rest),
            "time" if town(rt, l.hr()).is_some() => return go(self, "time", rest),
            "vol_set" | "vol_up" | "vol_down" if no && !numbers(rt).is_empty() => return go(self, "vol_set", rest),
            "bright_set" | "bright_up" | "bright_down" if no && !numbers(rt).is_empty() => return go(self, "bright_set", rest),
            "timer_set" if duration(rt).is_some() && rt.len() <= 4 => {
                if no {
                    let made = std::mem::take(&mut self.back.made);
                    self.timers.cancel(&made);
                }
                return go(self, "timer_set", rest);
            }
            "alarm_set" if when(rt, c.today(), true).is_some() && rt.len() <= 4 => {
                if no {
                    let made = std::mem::take(&mut self.back.made);
                    self.timers.cancel(&made);
                }
                return go(self, "alarm_set", rest);
            }
            _ => {}
        }
        let name = rt.len() <= 4 && find_app(rt, &c.apps).or(find_app(rt, &c.running)).is_some_and(|f| f.score >= 84);
        if name && matches!(intent, "app_open" | "site_open" | "app_close" | "app_hide" | "win_left" | "win_right" | "win_full" | "win_min") {
            return go(self, if intent == "site_open" { "app_open" } else { intent }, rest);
        }
        // the verb of before: "ugasi zvuk", "i bluetooth"
        if and && !verb.is_empty() && rt.len() <= 4 && !matches!(intent, "note_add" | "remind_set") && VERBS.contains(&verb.as_str()) {
            let s = format!("{verb} {rest}");
            let g = self.guess(&s);
            if g.name != "unknown" && g.p >= need(g.name).max(0.7) {
                let mut r = self.one(&s, &g, c, l, false);
                r.p = g.p;
                return Some(r);
            }
        }
        // "ne, pojačaj": only the correction counts
        if no && rt.len() < t.len() && before != rest {
            let g = self.guess(rest);
            if g.name != "unknown" && !TALK.contains(&g.name) && g.p >= need(g.name).max(0.7) {
                return Some(self.one(rest, &g, c, l, false));
            }
        }
        None
    }

    // -------------------------------------------------------------- what it can do
    fn run(&mut self, intent: &'static str, a: &Ask) -> Answer {
        if matches!(intent, "undo" | "repeat" | "more" | "less") {
            return self.go(intent, a);
        }
        // what can be taken back is the last thing that was done, not the last thing said
        let before = std::mem::take(&mut self.back);
        let r = self.go(intent, a);
        if r.acts.iter().all(|d| matches!(d, Do::Sky { .. } | Do::Url(_))) {
            self.back = before;
        }
        r
    }

    fn go(&mut self, intent: &'static str, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        match intent {
            "app_open" => self.app_open(a),
            "app_close" => self.app_close(a),
            "app_hide" => self.app_hide(a),
            "close_all" => {
                let but = a.t.iter().position(|w| ["osim", "except", "but", "izuzev", "ostavi"].contains(&w.w.as_str())).and_then(|i| find_app(&a.t[i + 1..], &c.running)).map(|f| c.running[f.i].clone());
                if c.running.is_empty() {
                    return say(l, l.of("Ništa nije otvoreno. Uzorno.", "Nothing's open. Exemplary."));
                }
                let mut s = self.pick(a, &["Zatvaram sve.", "Zatvaram sve. Tko nije spremio, sad će ga pitati."], &["Closing everything.", "Closing everything. Anything unsaved will speak up."]);
                if let Some(b) = &but {
                    s = l.of("Zatvaram sve, {} ostaje.", "Closing everything but {}.").replace("{}", &brief(&b.name));
                }
                say(l, s).act(Do::CloseAll(but))
            }
            "show_desktop" => say(l, self.pick(a, &["Radna površina.", "Evo radne površine. Lijepa je, kad se vidi."], &["The desktop.", "Here's the desktop. Rather nice, when you can see it."])).act(Do::Desktop),
            "win_left" => self.window(a, Side::Left),
            "win_right" => self.window(a, Side::Right),
            "win_full" => self.window(a, Side::Full),
            "win_min" => self.window(a, Side::Min),
            "vol_set" => self.volume(a, 0),
            "vol_up" => self.volume(a, 1),
            "vol_down" => self.volume(a, -1),
            "mute" | "unmute" => {
                let on = intent == "mute";
                let Some(v) = c.volume else { return say(l, l.of("Ne vidim nijedan zvučni uređaj.", "I can't find a sound device.")) };
                if on == c.muted {
                    return say(l, if on { self.pick(a, &["Već je tiho.", "Već je isključen. Slušaj kako se ništa ne čuje."], &["It's already muted.", "Already muted. Listen to that."]) } else { l.of("Zvuk je već uključen, na {}.", "The sound is on already, at {}.").replace("{}", &percent((v * 100.0).round() as f64, l)) }).card(Card::Gauge(Gauge::Sound, v, c.muted));
                }
                self.back.acts = vec![Do::Mute(!on)];
                let s = if on { self.pick(a, &["Zvuk je isključen.", "Tišina.", "Ni muha se ne čuje."], &["Muted.", "Silence.", "You could hear a pin drop."]) } else { self.pick(a, &["Zvuk je opet uključen, na {}."], &["Sound's back on, at {}."]).replace("{}", &percent((v * 100.0).round() as f64, l)) };
                say(l, s).act(Do::Mute(on)).card(Card::Gauge(Gauge::Sound, v, on))
            }
            "mic_mute" | "mic_unmute" => {
                let on = intent == "mic_mute";
                let Some(m) = c.mic_muted else { return say(l, l.of("Ne vidim nijedan mikrofon.", "I can't find a microphone.")) };
                if m == on {
                    return say(l, if on { l.of("Mikrofon je već isključen.", "The microphone is already off.") } else { l.of("Mikrofon je već uključen.", "The microphone is already on.") });
                }
                self.back.acts = vec![Do::MicMute(!on)];
                let s = if on { self.pick(a, &["Mikrofon je isključen.", "Mikrofon je isključen. Sad možeš reći što misliš."], &["The microphone is off.", "The microphone is off. Now you can say what you think."]) } else { self.pick(a, &["Mikrofon je uključen.", "Mikrofon je uključen. Čuju te."], &["The microphone is on.", "The microphone is on. They can hear you."]) };
                say(l, s).act(Do::MicMute(on))
            }
            "bright_set" => self.light(a, 0),
            "bright_up" => self.light(a, 1),
            "bright_down" => self.light(a, -1),
            "dark_on" | "dark_off" => {
                let on = intent == "dark_on";
                if on == c.dark {
                    return say(l, if on { self.pick(a, &["Već je tamno.", "Tamnije od ovoga nemam."], &["It's dark already.", "This is as dark as it gets."]) } else { self.pick(a, &["Već je svijetlo."], &["It's light already."]) });
                }
                self.back.acts = vec![Do::Dark(!on)];
                let s = if on { self.pick(a, &["Tamni način je uključen.", "Mrak, po želji."], &["Dark mode is on.", "Lights out."]) } else { self.pick(a, &["Svijetli način je uključen.", "Neka bude svjetlo."], &["Light mode is on.", "Light it is."]) };
                say(l, s).act(Do::Dark(on))
            }
            "bt_on" | "bt_off" => {
                let on = intent == "bt_on";
                let Some(is) = c.bluetooth else { return say(l, l.of("Ovo računalo nema Bluetooth.", "This PC has no Bluetooth.")) };
                if is == on {
                    return say(l, if on { l.of("Bluetooth je već uključen.", "Bluetooth is already on.") } else { l.of("Bluetooth je već isključen.", "Bluetooth is already off.") });
                }
                self.back.acts = vec![Do::Bluetooth(!on)];
                say(l, if on { l.of("Uključujem Bluetooth.", "Turning Bluetooth on.") } else { l.of("Isključujem Bluetooth.", "Turning Bluetooth off.") }).act(Do::Bluetooth(on))
            }
            "hp_on" | "hp_off" => {
                let on = intent == "hp_on";
                let Some((name, is)) = &c.headphones else {
                    self.wait = Some((Wait::Sure { acts: vec![Do::Url("ms-settings:bluetooth".into())], done: l.of("Evo postavki. Upari ih pa mi reci opet.", "Here are the settings. Pair them and ask me again.").into(), bad: false }, c.now));
                    let mut r = say(l, l.of("Ne vidim uparene slušalice. Da otvorim Bluetooth postavke?", "I don't see any paired headphones. Shall I open the Bluetooth settings?")).chip(l, "Da", "Yes").chip(l, "Ne", "No");
                    r.asks = true;
                    return r;
                };
                if *is == on {
                    return say(l, if on { l.of("Već su spojene: {}.", "Already connected: {}.") } else { l.of("Nisu ni spojene: {}.", "They aren't connected: {}.") }.replace("{}", name));
                }
                self.back.acts = vec![Do::Headphones(!on)];
                let mut r = say(l, if on { l.of("Spajam: {}.", "Connecting {}.") } else { l.of("Odspajam: {}.", "Disconnecting {}.") }.replace("{}", name));
                if on && c.bluetooth == Some(false) {
                    r = r.act(Do::Bluetooth(true));
                }
                r.act(Do::Headphones(on))
            }
            "battery" => self.battery(a),
            "hp_info" => self.ears(a),
            "play" => match &c.song {
                Some(s) if s.playing => say(l, self.pick(a, &["Već svira.", "Svira cijelo vrijeme, samo pojačaj."], &["It's already playing.", "It's been playing all along. Try the volume."])).card(Card::Song(s.clone())),
                Some(s) => {
                    self.back.acts = vec![Do::Media(Media::Pause)];
                    say(l, self.pick(a, &["Svira.", "Nastavljamo."], &["Playing.", "On we go."])).act(Do::Media(Media::Play)).card(Card::Song(Song { playing: true, ..s.clone() }))
                }
                None => say(l, l.of("Nijedan program ne čeka da nastavi. Reci što da pustim, pa ću potražiti na YouTubeu.", "Nothing's waiting to be played. Tell me what you'd like and I'll look on YouTube.")).chip(l, "Pusti jazz na YouTubeu", "Play some jazz on YouTube"),
            },
            "pause" => match &c.song {
                Some(s) if s.playing => {
                    self.back.acts = vec![Do::Media(Media::Play)];
                    say(l, self.pick(a, &["Pauza.", "Pauzirano."], &["Paused.", "On hold."])).act(Do::Media(Media::Pause)).card(Card::Song(Song { playing: false, ..s.clone() }))
                }
                _ => say(l, self.pick(a, &["Ništa ne svira."], &["Nothing's playing."])),
            },
            "next" | "prev" => {
                let on = intent == "next";
                if c.song.is_none() {
                    return say(l, l.of("Ništa ne svira, pa nema ni sljedeće.", "Nothing's playing, so there's no next one."));
                }
                self.back.acts = vec![Do::Media(if on { Media::Prev } else { Media::Next })];
                say(l, if on { self.pick(a, &["Sljedeća.", "Idemo dalje.", "Preskočeno."], &["Next.", "Moving on.", "Skipped."]) } else { self.pick(a, &["Natrag na prethodnu."], &["Back to the last one."]) }).act(Do::Media(if on { Media::Next } else { Media::Prev }))
            }
            "now_playing" => match &c.song {
                Some(s) if !s.title.is_empty() => {
                    let what = if s.artist.is_empty() { s.title.clone() } else if l.hr() { format!("{}, {}", s.title, s.artist) } else { format!("{} by {}", s.title, s.artist) };
                    say(l, if s.playing { l.of("Svira {}.", "This is {}.") } else { l.of("Pauzirano: {}.", "Paused: {}.") }.replace("{}", &what)).card(Card::Song(s.clone()))
                }
                _ => say(l, self.pick(a, &["Ništa ne svira.", "Ništa ne svira. Tišina, ali u solidnoj izvedbi."], &["Nothing's playing.", "Nothing's playing. Silence, but rather well performed."])),
            },
            "timer_set" => self.timer(a),
            "alarm_set" => self.alarm(a),
            "remind_set" | "remind_what" => self.remind(a),
            "timer_list" => self.timer_list(a),
            "timer_cancel" => self.timer_cancel(a),
            "time" => self.time(a),
            "date" => self.date(a),
            "days_until" => self.days_until(a),
            "weather" => self.weather(a),
            "calc" => self.calc(a),
            "convert" => self.convert(a),
            "web_search" | "youtube" | "wikipedia" | "maps" => self.search(intent, a),
            "site_open" => self.site(a),
            "folder_open" => match folder(&a.t) {
                Some((id, hr, en)) => say(l, l.of("Otvaram mapu {}.", "Opening {}.").replace("mapu Koš", "koš").replace("{}", if id == "trash" { l.of("koš za smeće", "the Trash") } else { l.of(hr, en) }).replace("mapu koš", "koš").replace("mapu Ovo", "Ovo")).act(Do::Folder(id)),
                None => self.app_open(a),
            },
            "settings_open" => {
                if a.has("dock docka doka docku mac shell widgeti widgete widgets menubar traku izbornika launchpad") {
                    return say(l, l.of("Otvaram postavke.", "Opening Settings.")).act(Do::Settings);
                }
                match page(&a.t) {
                    Some((uri, hr, en)) => say(l, l.of("Otvaram postavke: {}.", "Opening settings: {}.").replace("{}", l.of(hr, en))).act(Do::Url(uri.into())),
                    None => say(l, l.of("Otvaram postavke.", "Opening Settings.")).act(Do::Url("ms-settings:".into())),
                }
            }
            "wall_set" | "wall_next" | "wall_on" | "wall_off" => self.wall(intent, a),
            "eq_preset" => self.equalizer(a),
            "bass_up" => self.bass(a, 1),
            "bass_down" => self.bass(a, -1),
            "lock" => say(l, self.pick(a, &["Zaključavam.", "Zaključavam. Bez lozinke nema ni mene."], &["Locking up.", "Locking. No password, no me."])).act(Do::Power(Power::Lock)).hide(),
            "sleep" => {
                if let Some(r) = self.later(a, l.of("Stavi računalo na spavanje", "Put the PC to sleep")) {
                    return r;
                }
                say(l, self.pick(a, &["Računalo ide spavati.", "Laku noć nam oboma."], &["Off to sleep.", "Good night to the both of us."])).act(Do::Power(Power::Sleep)).hide()
            }
            "restart" | "shutdown" | "signout" | "trash_empty" => self.danger(intent, a),
            "screenshot" => say(l, self.pick(a, &["Snimam zaslon.", "Ptičica."], &["Taking a screenshot.", "Say cheese."])).act(Do::Screenshot).hide(),
            "note_add" => self.note(a),
            "sysinfo" => self.sysinfo(a),
            "coin" => {
                let heads = self.dice(2) == 0;
                say(l, if heads { self.pick(a, &["Glava.", "Glava. Kovanica se kune da je pošteno."], &["Heads.", "Heads. The coin swears it was fair."]) } else { self.pick(a, &["Pismo.", "Pismo. Bez prava žalbe."], &["Tails.", "Tails. No appeals."]) }).card(Card::Coin(heads))
            }
            "dice" => {
                let n = numbers(&a.t).iter().map(|n| n.v as usize).find(|n| (1..=6).contains(n)).unwrap_or(if a.has("kockice dice kocke") && !a.has("kockicu") { 2 } else { 1 });
                let v: Vec<u8> = (0..n).map(|_| self.dice(6) as u8 + 1).collect();
                let sum: u32 = v.iter().map(|d| *d as u32).sum();
                let s = if n == 1 { format!("{sum}.") } else { l.of("{}, ukupno {s}.", "{}, {s} in all.").replace("{}", &list(&v.iter().map(|d| d.to_string()).collect::<Vec<_>>(), l)).replace("{s}", &sum.to_string()) };
                say(l, s).card(Card::Dice(v))
            }
            "random_num" => {
                let v: Vec<i64> = numbers(&a.t).iter().map(|n| n.v as i64).collect();
                let (x, y) = match v[..] {
                    [x, y, ..] => (x.min(y), x.max(y)),
                    [y] => (1.min(y), 1.max(y)),
                    _ => (1, 100),
                };
                let n = x + (self.rng.next_u64() >> 12) as i64 % (y - x + 1).max(1);
                say(l, self.pick(a, &["{}.", "{}. Zašto baš taj, ne pitaj."], &["{}.", "{}. Don't ask me why."]).replace("{}", &n.to_string())).card(Card::Big(num(n as f64, l), format!("{} – {}", num(x as f64, l), num(y as f64, l))))
            }
            "choose" => self.choose(a),
            "joke" => {
                let n = JOKES_HR.len();
                let mut i = self.dice(n);
                let key = JOKES_HR.as_ptr() as usize;
                if self.said.iter().any(|s| *s == (key, i)) {
                    i = (i + 1) % n;
                }
                self.said.retain(|s| s.0 != key);
                self.said.push((key, i));
                say(l, l.of(JOKES_HR[i], JOKES_EN[i])).chip(l, "Još jedan", "Another one")
            }
            "greet" => {
                let h = c.hour();
                let s = match h {
                    5..=10 => self.pick(a, &["Dobro jutro. Što radimo?", "Dobro jutro. Kava prvo, ja mogu čekati."], &["Good morning. What are we doing?", "Good morning. Coffee first, I can wait."]),
                    18..=22 => self.pick(a, &["Dobra večer. Slušam.", "Dobra večer. Što zatreba, tu sam."], &["Good evening. I'm listening.", "Good evening. At your service, within reason."]),
                    23 | 0..=4 => self.pick(a, &["Bok. Kasno je, ali tko sam ja da sudim.", "Još si budan. I ja, ali ja nemam izbora."], &["Hello. It's late, but who am I to judge.", "Still up? So am I, but I have no choice."]),
                    _ => self.pick(a, &["Bok. Što treba?", "Zdravo. Slušam.", "Dobar dan. Reci."], &["Hello. What do you need?", "Hi there. I'm listening.", "Hello. Go on."]),
                };
                say(l, s)
            }
            "bye" => say(l, self.pick(a, &["Bok.", "Vidimo se.", "Bok. Bit ću tu, nemam kamo."], &["Bye.", "See you.", "Bye. I'll be here, I've nowhere else to be."])),
            "thanks" => say(l, self.pick(a, &["Nema na čemu.", "Molim, i drugi put.", "Sitnica. Trajalo je manje od milisekunde."], &["You're welcome.", "Any time.", "Don't mention it. It took me under a millisecond."])),
            "who" => say(l, self.pick(a, &["Ja sam Bagley. Malen model, velika mišljenja. Živim na ovom računalu i što mi kažeš, ostaje na njemu.", "Bagley. Otvaram, gasim, brojim i računam, bez plaće i godišnjeg."], &["I'm Bagley. Small model, large opinions. I live on this PC, and what you tell me stays on it.", "Bagley. I open, close, count and calculate, with neither pay nor holidays."])).chip(l, "Što sve znaš?", "What can you do?"),
            "help" => {
                let mut v: Vec<(String, String)> = vec![];
                let skip = self.dice(3);
                for (hr, en) in TRY.iter().skip(skip).step_by(2).take(8) {
                    v.push((l.of(hr, en).into(), String::new()));
                }
                let chips = v.iter().take(3).map(|x| x.0.clone()).collect();
                Answer { chips, ..say(l, self.pick(a, &["Otvaram programe, namještam zvuk i ekran, mjerim vrijeme, računam i tražim. Reci na primjer:", "Svašta pomalo, a kavu ne kuham. Na primjer:"], &["I open apps, set the sound and the screen, keep time, do sums and look things up. Try:", "A bit of everything, except coffee. For instance:"])).card(Card::List(v)) }
            }
            "how" => say(l, self.pick(a, &["Dobro, hvala na pitanju.", "Procesor na {}, raspoloženje slično.", "Radim. Drugo ionako ne znam."], &["Well, thank you for asking.", "CPU at {}, mood to match.", "Working. It's all I know."]).replace("{}", &percent(c.cpu.round() as f64, l))),
            "praise" => say(l, self.pick(a, &["Hvala.", "Znam, ali lijepo je čuti.", "Pocrvenio bih, da imam čime."], &["Thank you.", "I know, but it's nice to hear.", "I'd blush, if I had the equipment."])),
            "insult" => say(l, self.pick(a, &["Primljeno na znanje.", "Pošteno. Reci drugačije, pa ćemo se možda razumjeti.", "I ja sam imao boljih dana."], &["Noted.", "Fair. Put it another way and we may yet understand each other.", "I've had better days myself."])),
            "yes" => say(l, self.pick(a, &["Da, što? Ništa te nisam pitao.", "Slažem se. Samo ne znam s čim."], &["Yes, what? I hadn't asked anything.", "I agree. I just don't know with what."])),
            "no" => say(l, self.pick(a, &["U redu.", "Dobro, onda ništa."], &["All right.", "Fine, never mind."])),
            "repeat" => match self.last.as_ref().map(|x| (x.intent, x.text.clone())) {
                Some((i, s)) => self.run(i, &Ask { text: &s, t: toks(&s), l, c, many: a.many }),
                None => say(l, l.of("Nemam što ponoviti, tek smo počeli.", "Nothing to repeat, we've only just started.")),
            },
            "more" | "less" => self.again(a, if intent == "more" { 1 } else { -1 }),
            "undo" => {
                let b = std::mem::take(&mut self.back);
                if b.acts.is_empty() && b.made.is_empty() && b.gone.is_empty() {
                    return say(l, self.pick(a, &["Nemam što vratiti."], &["There's nothing to undo."]));
                }
                let mut r = say(l, self.pick(a, &["Vraćeno.", "Kao da se ništa nije dogodilo."], &["Undone.", "As if it never happened."]));
                r.acts = b.acts;
                if !b.made.is_empty() || !b.gone.is_empty() {
                    self.timers.cancel(&b.made);
                    for i in b.gone {
                        self.timers.add(i.kind, &i.label, i.at, i.wall, i.len, i.every);
                    }
                    r = r.act(Do::Timers);
                }
                r
            }
            _ => self.lost(a),
        }
    }

    /// "još", "još malo", "manje": the last thing again, in its own way.
    fn again(&mut self, a: &Ask, dir: i32) -> Answer {
        let Some((i, s)) = self.last.as_ref().map(|x| (x.intent, x.text.clone())) else { return say(a.l, a.l.of("Još čega?", "More of what?")) };
        // "jos malo" after "stisaj" goes further down, "manje" after "pojacaj" back
        let way = |down: bool| if dir > 0 && down { -1 } else { dir };
        match i {
            "vol_set" | "vol_up" | "unmute" => self.volume(a, dir),
            "vol_down" | "mute" => self.volume(a, way(true)),
            "bright_set" | "bright_up" => self.light(a, dir),
            "bright_down" => self.light(a, way(true)),
            "bass_up" => self.bass(a, dir),
            "bass_down" => self.bass(a, way(true)),
            "joke" | "coin" | "dice" | "random_num" | "choose" | "next" | "prev" | "wall_next" | "wall_set" if dir > 0 => {
                let i = if i == "wall_set" { "wall_next" } else { i };
                self.run(i, &Ask { text: &s, t: toks(&s), l: a.l, c: a.c, many: a.many })
            }
            _ => say(a.l, if dir > 0 { a.l.of("Još čega?", "More of what?") } else { a.l.of("Manje čega?", "Less of what?") }),
        }
    }

    fn ask_more(&mut self, a: &Ask, intent: &'static str, hr: &str, en: &str) -> Answer {
        self.wait = Some((Wait::More { intent, text: a.text.into() }, a.c.now));
        Answer { asks: true, ..say(a.l, a.l.of(hr, en)) }
    }

    // -------------------------------------------------------------- apps and windows
    fn app_open(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        let (run, all) = (find_app(&a.t, &c.running), find_app(&a.t, &c.apps));
        let fresh = has_row(&a.t, "novi prozor") || has_row(&a.t, "new window") || a.has("novi novu");
        if let Some(f) = run.filter(|r| r.score >= 82 && !fresh && all.as_ref().is_none_or(|x| x.score <= r.score + 4)) {
            let app = c.running[f.i].clone();
            if same(&app.name, &c.front) {
                return say(l, self.pick(a, &["{} je već ispred tebe.", "Gledaš u njega: {}."], &["{} is right in front of you.", "You're looking at it: {}."]).replace("{}", &brief(&app.name))).card(Card::App(app, l.of("Već otvoreno", "Already open").into()));
            }
            let s = self.pick(a, &["Prebacujem na {}."], &["Switching to {}.", "Back to {}."]).replace("{}", &acc(&brief(&app.name)));
            return say(l, s).act(Do::Switch(app.clone())).card(Card::App(app, l.of("Otvoreno", "Open").into()));
        }
        if let Some(f) = all {
            let app = c.apps[f.i].clone();
            if f.score < 82 {
                self.wait = Some((Wait::Sure { acts: vec![Do::Open(app.clone())], done: l.of("Otvaram {}.", "Opening {}.").replace("{}", &acc(&brief(&app.name))), bad: false }, c.now));
                let s = l.of("Misliš na {}?", "Do you mean {}?").replace("{}", &acc(&brief(&app.name)));
                return Answer { asks: true, ..say(l, s).chip(l, "Da", "Yes").chip(l, "Ne", "No") };
            }
            self.back.acts = vec![Do::Close(app.clone())];
            let s = self.pick(a, &["Otvaram {}.", "{n}, stiže.", "{n}. Izvoli."], &["Opening {n}.", "{n}, coming up.", "{n}. There you go."]).replace("{}", &acc(&brief(&app.name))).replace("{n}", &brief(&app.name));
            return say(l, s).act(Do::Open(app.clone())).card(Card::App(app, l.of("Otvoreno", "Opened").into()));
        }
        // it opens, but it is no program
        if let Some(s) = site(&a.t) {
            return say(l, l.of("Otvaram {}.", "Opening {}.").replace("{}", s.1)).act(Do::Url(s.0.into()));
        }
        if folder(&a.t).is_some() {
            return self.run("folder_open", a);
        }
        if a.has("postavke postavki settings") {
            return self.run("settings_open", a);
        }
        if let Some(n) = known_app(&a.t) {
            let n = capital(n);
            return say(l, l.of("{} nije instaliran na ovom računalu.", "{} isn't installed on this PC.").replace("{}", &n));
        }
        let left = rest(a.text, &a.t, NOT_APPS, NOT_APPS);
        if left.is_empty() {
            return self.ask_more(a, "app_open", "Što da otvorim?", "What shall I open?");
        }
        let s = self.pick(a, &["Nemam program koji se zove „{}”.", "„{}” ne nalazim među programima."], &["I can't find an app called “{}”.", "There's no “{}” among the apps here."]).replace("{}", &short(&left, 40));
        Answer { lost: a.t.len() > 3, ..say(l, s) }
    }

    fn app_close(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        if a.has("osim except izuzev") {
            return self.run("close_all", a);
        }
        if let Some(f) = find_app(&a.t, &c.running).filter(|f| f.score >= 82) {
            let app = c.running[f.i].clone();
            // to open it again, it must be one of those that can be started
            self.back.acts = find_app(&toks(&app.name), &c.apps).map(|f| Do::Open(c.apps[f.i].clone())).into_iter().collect();
            let s = self.pick(a, &["Zatvaram {}.", "Zatvaram {}. Pitat će ako ima nešto nespremljeno."], &["Closing {}.", "Closing {}. It'll ask if anything is unsaved."]).replace("{}", &acc(&brief(&app.name)));
            return say(l, s).act(Do::Close(app.clone())).card(Card::App(app, l.of("Zatvoreno", "Closed").into()));
        }
        if let Some(n) = find_app(&a.t, &c.apps).filter(|f| f.score >= 82).map(|f| brief(&c.apps[f.i].name)).or(known_app(&a.t).map(capital)) {
            return say(l, self.pick(a, &["{} ionako ne radi."], &["{} isn't running anyway."]).replace("{}", &n));
        }
        // "ovo", "taj program", "igricu"
        let left = rest(a.text, &a.t, NOT_APPS, NOT_APPS);
        if !left.is_empty() && !a.has("igru igricu igrica game") {
            return say(l, l.of("Ne vidim da je otvoreno: „{}”.", "I don't see that open: “{}”.").replace("{}", &short(&left, 40)));
        }
        if c.front.is_empty() {
            return say(l, l.of("Ispred nema nijednog prozora.", "There's no window in front."));
        }
        self.back.acts = find_app(&toks(&c.front), &c.apps).map(|f| Do::Open(c.apps[f.i].clone())).into_iter().collect();
        say(l, l.of("Zatvaram {}.", "Closing {}.").replace("{}", &acc(&brief(&c.front)))).act(Do::CloseFront)
    }

    fn app_hide(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        if a.has("ostalo ostale ostali druge drugo others other else rest") {
            return say(l, l.of("Sakrivam sve ostalo.", "Hiding everything else.")).act(Do::HideOthers);
        }
        if let Some(f) = find_app(&a.t, &c.running).filter(|f| f.score >= 82) {
            let app = c.running[f.i].clone();
            self.back.acts = vec![Do::Switch(app.clone())];
            return say(l, l.of("Sakrivam {}.", "Hiding {}.").replace("{}", &acc(&brief(&app.name)))).act(Do::Hide(app));
        }
        if a.has("sve all everything") {
            return self.run("show_desktop", a);
        }
        if let Some(f) = find_app(&a.t, &c.apps).filter(|f| f.score >= 82) {
            return say(l, l.of("{} ionako ne radi.", "{} isn't running anyway.").replace("{}", &brief(&c.apps[f.i].name)));
        }
        if c.front.is_empty() {
            return say(l, l.of("Ispred nema nijednog prozora.", "There's no window in front."));
        }
        say(l, l.of("Sakrivam {}.", "Hiding {}.").replace("{}", &acc(&brief(&c.front)))).act(Do::HideFront)
    }

    fn window(&mut self, a: &Ask, side: Side) -> Answer {
        let (l, c) = (a.l, a.c);
        let app = find_app(&a.t, &c.running).filter(|f| f.score >= 82).map(|f| c.running[f.i].clone());
        if app.is_none() {
            if let Some(f) = find_app(&a.t, &c.apps).filter(|f| f.score >= 90) {
                return say(l, l.of("{} ionako ne radi.", "{} isn't running.").replace("{}", &brief(&c.apps[f.i].name)));
            }
            if c.front.is_empty() && !a.many {
                return say(l, l.of("Ispred nema nijednog prozora.", "There's no window in front."));
            }
        }
        let s = match side {
            Side::Left => self.pick(a, &["Prozor ide na lijevu polovicu."], &["On the left half."]),
            Side::Right => self.pick(a, &["Prozor ide na desnu polovicu."], &["On the right half."]),
            Side::Full => self.pick(a, &["Preko cijelog ekrana."], &["The full screen."]),
            Side::Min => self.pick(a, &["Spušteno u Dock."], &["Down in the Dock."]),
        };
        let s = match &app {
            Some(x) if !same(&x.name, &c.front) => format!("{}: {}", brief(&x.name), lower(&s)),
            _ => s,
        };
        say(l, s).act(Do::Window(side, app))
    }

    // -------------------------------------------------------------- sound and light
    /// Where a level should go, 0..100.
    fn goal(&self, a: &Ask, now: f64, dir: i32, step: f64) -> Option<f64> {
        let v = match level(&a.t, dir) {
            Some(Level::To(x)) => x,
            Some(Level::By(x)) => now + x,
            Some(Level::Half) => {
                if dir > 0 {
                    now * 1.5
                } else {
                    now / 2.0
                }
            }
            None if dir == 0 => return None,
            None => now + step * dir as f64,
        };
        Some(v.clamp(0.0, 100.0).round())
    }
    fn volume(&mut self, a: &Ask, dir: i32) -> Answer {
        let (l, c) = (a.l, a.c);
        let Some(v) = c.volume else { return say(l, l.of("Ne vidim nijedan zvučni uređaj.", "I can't find a sound device.")) };
        let now = (v * 100.0).round() as f64;
        let Some(to) = self.goal(a, now, dir, 10.0) else { return self.ask_more(a, "vol_set", "Na koliko?", "To what?") };
        let gauge = Card::Gauge(Gauge::Sound, to as f32 / 100.0, to < 0.5);
        if to == now && !c.muted {
            let s = if to >= 100.0 {
                self.pick(a, &["Već je na najjačem.", "Već je na najjačem. Glasnije od toga su samo susjedi na vratima."], &["It's at maximum already.", "It's at maximum already. The next step up is the neighbours at the door."])
            } else if to <= 0.0 {
                l.of("Tiše od ničega ne ide.", "It doesn't get quieter than nothing.").into()
            } else {
                l.of("Već je na {}.", "It's at {} already.").replace("{}", &percent(to, l))
            };
            return say(l, s).card(gauge);
        }
        self.back.acts = vec![Do::Volume(v)];
        let p = percent(to, l);
        let s = if to >= 100.0 {
            self.pick(a, &["Zvuk je na {}.", "Zvuk je na {}. Susjedi zahvaljuju."], &["The volume is at {}.", "The volume is at {}. The neighbours send their regards."])
        } else if to <= 0.0 {
            self.pick(a, &["Zvuk je na nuli."], &["The volume is at zero."])
        } else {
            self.pick(a, &["Zvuk je na {}."], &["The volume is at {}."])
        };
        let mut r = say(l, s.replace("{}", &p));
        if c.muted && to > 0.0 {
            r = r.act(Do::Mute(false));
            self.back.acts.push(Do::Mute(true));
        }
        r.act(Do::Volume(to as f32 / 100.0)).card(gauge)
    }
    fn light(&mut self, a: &Ask, dir: i32) -> Answer {
        let (l, c) = (a.l, a.c);
        let Some(v) = c.brightness else { return say(l, l.of("Ovaj ekran ne da da mu itko mijenja svjetlinu.", "This display won't let anyone change its brightness.")) };
        let now = (v * 100.0).round() as f64;
        let Some(to) = self.goal(a, now, dir, 15.0) else { return self.ask_more(a, "bright_set", "Na koliko?", "To what?") };
        let gauge = Card::Gauge(Gauge::Light, to as f32 / 100.0, false);
        let p = percent(to, l);
        if to == now {
            return say(l, if to >= 100.0 { l.of("Svjetlije od ovoga je samo prozor.", "Any brighter and it's a window.").to_string() } else { l.of("Svjetlina je već na {}.", "The brightness is at {} already.").replace("{}", &p) }).card(gauge);
        }
        self.back.acts = vec![Do::Brightness(v)];
        let s = if to >= 95.0 { self.pick(a, &["Svjetlina je na {}.", "Svjetlina je na {}. Sunčane naočale idu posebno."], &["The brightness is at {}.", "The brightness is at {}. Sunglasses sold separately."]) } else { self.pick(a, &["Svjetlina je na {}."], &["The brightness is at {}."]) };
        say(l, s.replace("{}", &p)).act(Do::Brightness(to as f32 / 100.0)).card(gauge)
    }
    fn bass(&mut self, a: &Ask, dir: i32) -> Answer {
        let (l, c) = (a.l, a.c);
        let to = match level(&a.t, dir) {
            Some(Level::To(x)) if x > 15.0 => x / 100.0 * 15.0,
            Some(Level::To(x)) => x,
            Some(Level::By(x)) if x.abs() <= 15.0 => c.bass as f64 + if x.abs() == 6.0 { x / 3.0 } else { x },
            Some(Level::By(x)) => c.bass as f64 + x / 5.0,
            Some(Level::Half) => c.bass as f64 / 2.0,
            None => c.bass as f64 + 3.0 * dir as f64,
        }
        .clamp(0.0, 15.0)
        .round() as f32;
        let gauge = Card::Gauge(Gauge::Bass, to / 15.0, false);
        if to == c.bass && c.eq {
            return say(l, if to >= 15.0 { l.of("Bas je već na najjačem. Čuju ga i ispod nas.", "The bass is at maximum already. They can feel it downstairs.") } else { l.of("Basa više nema za oduzeti.", "There's no bass left to take away.") }).card(gauge);
        }
        self.back.acts = vec![Do::Bass(c.bass)];
        let mut r = say(l, l.of("Bas: +{} dB.", "Bass: +{} dB.").replace("{}", &num(to as f64, l)));
        if !c.eq && to > 0.0 {
            r = r.act(Do::Eq(true, None));
        }
        r.act(Do::Bass(to)).card(gauge)
    }
    fn equalizer(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        let was = PRESETS.iter().find(|p| p.0 == c.preset).map(|p| p.0);
        self.back.acts = vec![Do::Eq(c.eq, was)];
        if let Some(p) = preset(&a.t) {
            return say(l, l.of("Ekvilajzer: {}.", "Equalizer: {}.").replace("{}", l.of(p.1, p.2))).act(Do::Eq(true, Some(p.0)));
        }
        if a.has("iskljuci ugasi makni off disable gasi stop") {
            return say(l, l.of("Ekvilajzer je isključen.", "The equalizer is off.")).act(Do::Eq(false, None));
        }
        if a.has("ukljuci upali on enable aktiviraj pali") {
            return say(l, l.of("Ekvilajzer je uključen.", "The equalizer is on.")).act(Do::Eq(true, None));
        }
        let v: Vec<String> = PRESETS.iter().map(|p| l.of(p.1, p.2).to_string()).collect();
        self.ask_more(a, "eq_preset", "", "").with(format!("{} {}.", l.of("Koji? Ima ih osam:", "Which one? There are eight:"), list(&v, l)))
    }

    /// Which headphones these are, and what they do with the noise around.
    fn ears(&mut self, a: &Ask) -> Answer {
        let l = a.l;
        let Some(h) = a.c.hp.clone() else {
            return say(l, if a.c.headphones.is_some() { l.of("Ne znam što te slušalice mogu, ne javljaju svoj model.", "I can't tell what those headphones can do. They don't say which model they are.") } else { l.of("Ne vidim uparene slušalice.", "I don't see any paired headphones.") });
        };
        let mut model = h.model.clone();
        if l.hr() {
            for (en, hr) in [("1st generation", "1. generacija"), ("2nd generation", "2. generacija"), ("3rd generation", "3. generacija"), ("4th generation", "4. generacija"), ("5th generation", "5. generacija"), ("with ANC", "s poništavanjem buke")] {
                model = model.replace(en, hr);
            }
        }
        let can = match (h.cancels, h.voices) {
            (Some(true), Some(true)) => l.of("Poništavaju buku i imaju transparentnost, koja propušta glasove.", "They have noise cancellation, and transparency, which lets voices in."),
            (Some(true), _) => l.of("Poništavaju buku, a transparentnost nemaju.", "They have noise cancellation, but no transparency."),
            (Some(false), _) => l.of("Nemaju poništavanje buke ni transparentnost.", "They have no noise cancellation or transparency."),
            _ => "",
        };
        let how = if h.stem { l.of("Mijenjaš ih tako da držiš dršku dok ne zazvoni; iz Windowsa se to ne može.", "Hold a stem until it chimes to switch. Windows can't do it.") } else { "" };
        say(l, [format!("{model}."), can.into(), how.into()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "))
    }

    fn battery(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        if c.batteries.is_empty() {
            return say(l, self.pick(a, &["Nijedan uređaj ne javlja koliko ima baterije."], &["No device is telling me about its battery."]));
        }
        let kind = |words: &str, names: &[&str]| a.has(words).then(|| c.batteries.iter().filter(|b| { let n = b.0.to_lowercase(); names.iter().any(|x| n.contains(x)) }).cloned().collect::<Vec<_>>());
        let some = kind(EARS, &["airpod", "bud", "head", "phone", "slušal", "wh-", "wf-", "jbl", "beats"])
            .or_else(|| kind("mis misa misu mouse", &["mouse", "miš", "mx "]))
            .or_else(|| kind("kontroler kontrolera kontroleru kontroleri dzojstik dzojstika joystick gamepad gamepada controller controllers dualsense xbox", &["controller", "dualsense", "dualshock", "xbox", "gamepad"]))
            .or_else(|| kind("tipkovnica tipkovnice tipkovnici keyboard", &["keyb", "tipkov", "keys"]))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| c.batteries.clone());
        let v: Vec<String> = some.iter().map(|b| format!("{} {}", b.0, percent(b.1 as f64, l))).collect();
        let low = some.iter().map(|b| b.1).min().unwrap_or(100);
        let mut s = format!("{}.", list(&v, l));
        if low < 20 && !a.many {
            s += &self.pick(a, &[" Punjač bi bio lijepa gesta."], &[" A charger would be a kind gesture."]);
        }
        say(l, s).card(Card::List(some.iter().map(|b| (b.0.clone(), percent(b.1 as f64, l))).collect()))
    }

    // -------------------------------------------------------------- time
    /// What a timer is for: "timer 10 minuta za jaja", "pasta timer for 8 minutes".
    fn label(a: &Ask, spans: &[(usize, usize)]) -> String {
        let used = |i: usize| spans.iter().any(|s| i >= s.0 && i < s.1);
        let lead = ["za", "for", "named", "called", "imenom", "ime", "zvan", "zove", "nazvan", "nazovi", "naziv", "nazivom", "label", "oznakom", "labeled"];
        let polite = ["molim", "te", "please", "pls", "bagley", "mi", "ga", "a", "an", "the", "hvala", "thanks", "me", "od", "of"];
        for i in 0..a.t.len() {
            if used(i) || !lead.contains(&a.t[i].w.as_str()) || a.t.get(i + 1).is_none() || used(i + 1) {
                continue;
            }
            let mut v = spans.to_vec();
            v.push((0, i + 1));
            let s = without(a.text, &a.t, &v);
            let st = toks(&s);
            let s = rest(&s, &st, &polite, &polite);
            if !s.is_empty() {
                return if a.l.hr() && a.t[i].w == "za" { nominative(&s) } else { s };
            }
        }
        // a word right before "timer"
        if let Some(i) = a.t.iter().position(|w| ["timer", "tajmer", "alarm"].contains(&w.w.as_str())) {
            if i > 0 && !used(i - 1) && a.t[i - 1].w.len() > 2 && !NOT_APPS.contains(&a.t[i - 1].w.as_str()) && !VERBS.contains(&a.t[i - 1].w.as_str()) && !["novi", "jos", "set", "minute", "hour", "second", "mali"].contains(&a.t[i - 1].w.as_str()) {
                return a.text[a.t[i - 1].at..a.t[i - 1].end].to_string();
            }
        }
        String::new()
    }

    fn timer(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        // "timere od 5, 10 i 15 minuta" is three of them
        let ns = numbers(&a.t);
        let mut found: Vec<Span> = vec![];
        if let Some(d) = duration(&a.t) {
            found.push(d);
            if ns.len() > 1 && a.has("timere timera timeri timers tajmere tajmera tajmeri") {
                if let Some(last) = ns.iter().find(|n| n.from == d.from) {
                    let unit = d.secs / last.v.max(1.0);
                    let mut v: Vec<Span> = ns.iter().filter(|n| n.to <= d.from && n.v > 0.0 && !a.t.get(n.to).is_some_and(|w| w.w.starts_with("timer") || w.w.starts_with("tajmer"))).map(|n| Span { secs: n.v * unit, from: n.from, to: n.to }).collect();
                    v.push(d);
                    found = v;
                }
            }
        }
        if found.is_empty() {
            // "timer do 6"
            if let Some(w) = when(&a.t, c.today(), false).filter(|w| w.min.is_some()) {
                if let Some(at) = w.at(c.local(), false) {
                    found.push(Span { secs: (at - c.local()) as f64, from: 0, to: 0 });
                }
            }
        }
        if found.is_empty() {
            // a bare number in an answer to "na koliko" is minutes
            match ns.last() {
                Some(n) if n.v > 0.0 => found.push(Span { secs: n.v * 60.0, from: n.from, to: n.to }),
                _ => return self.ask_more(a, "timer_set", "Na koliko?", "For how long?"),
            }
        }
        let spans: Vec<(usize, usize)> = found.iter().map(|s| (if s.from > 0 && ["za", "od", "na", "for", "of"].contains(&a.t[s.from - 1].w.as_str()) { s.from - 1 } else { s.from }, s.to)).collect();
        let name = if found.len() == 1 { short(&hooks(&Brain::label(a, &spans)), 60) } else { String::new() };
        let mut ids = vec![];
        for s in &found {
            let secs = (s.secs.round() as i64).max(0);
            if secs == 0 {
                return say(l, l.of("Timer od nula sekundi je upravo istekao.", "A timer of zero seconds has just gone off."));
            }
            if secs > 7 * 86400 {
                return say(l, l.of("Toliko dugo ne brojim. Za to je podsjetnik.", "I don't count that long. That's what reminders are for."));
            }
            match self.timers.add(Kind::Timer, &name, c.now + secs, false, secs, 0) {
                Some(i) => ids.push(i),
                None => return say(l, l.of("Timera je već previše. Otkaži neki.", "There are too many timers already. Cancel some.")),
            }
        }
        self.back.made = ids.clone();
        let t = list(&found.iter().map(|s| span(s.secs.round() as i64, l)).collect::<Vec<_>>(), l);
        let s = if !name.is_empty() {
            l.of("Timer „{n}”: {}.", "“{n}” timer: {}.").replace("{n}", &name).replace("{}", &t)
        } else {
            self.pick(a, &["Odbrojavam {}.", "Timer ide: {}."], &["Counting down {}.", "{}, starting now."]).replace("{}", &t)
        };
        say(l, s).act(Do::Timers).card(Card::Timers(ids)).chip(l, "Otkaži timer", "Cancel the timer")
    }

    fn alarm(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        let w = when(&a.t, c.today(), true);
        let timed = w.as_ref().is_some_and(|w| w.min.is_some());
        let d = duration(&a.t).filter(|_| !timed);
        let (at, every, spans) = match (&w, d) {
            (_, Some(d)) => (c.local() + d.secs as i64, 0, vec![(if d.from > 0 { d.from - 1 } else { 0 }, d.to)]),
            (Some(w), _) if timed => match w.at(c.local(), true) {
                Some(at) => (at, w.every, w.spans.clone()),
                None => return self.ask_more(a, "alarm_set", "Za kad?", "For when?"),
            },
            _ => return self.ask_more(a, "alarm_set", "U koliko sati?", "At what time?"),
        };
        let name = short(&hooks(&Brain::label(a, &spans)), 60);
        let Some(id) = self.timers.add(Kind::Alarm, &name, at, true, 0, every) else { return say(l, l.of("Budilica je već previše. Otkaži neku.", "There are too many alarms already. Cancel some.")) };
        self.back.made = vec![id];
        let left = at - c.local();
        let mut s = if every != 0 {
            l.of("Budilica zvoni {e} u {t}.", "The alarm will ring {e} at {t}.").replace("{e}", &super::say::every(every, l)).replace("{t}", &clock(at.rem_euclid(86400) / 60, l, c.clock24))
        } else {
            l.of("Budilica zvoni {}.", "The alarm will ring {}.").replace("{}", &moment(at, c.local(), l, c.clock24))
        };
        if !a.many && every == 0 {
            let night = c.hour() >= 21 || c.hour() < 5;
            let how = span(left / MINUTE * MINUTE, l);
            if night && left < 6 * 3600 && left > 1800 {
                s += &l.of(" To je {} sna, ako zaspiš odmah.", " That's {} of sleep, if you nod off right now.").replace("{}", &how);
            } else if left < 86400 && left >= MINUTE {
                s += &l.of(" Za {}.", " That's in {}.").replace("{}", &how);
            }
        }
        say(l, s).act(Do::Timers).card(Card::Timers(vec![id]))
    }

    fn remind(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        let w = when(&a.t, c.today(), false);
        let d = duration(&a.t);
        let mut spans: Vec<(usize, usize)> = vec![];
        if let Some(d) = d {
            // "za 10 minuta", "kad prođe sat vremena", "in an hour"
            let mut from = d.from;
            while from > 0 && ["za", "nakon", "poslije", "in", "after", "kad", "kada", "prode", "prodje", "from", "within", "tocno"].contains(&a.t[from - 1].w.as_str()) {
                from -= 1;
            }
            let mut to = d.to;
            while a.t.get(to).is_some_and(|w| ["vremena", "time", "now", "from", "otprilike", "od", "sada", "sad"].contains(&w.w.as_str())) {
                to += 1;
            }
            spans.push((from, to));
        }
        let w = w.filter(|w| d.is_none() || w.day.is_some());
        if let Some(w) = &w {
            spans.extend(w.spans.iter().copied());
        }
        // the words of the command itself
        let lead = ["podsjeti", "podsjetis", "podsjetit", "podsjetnik", "podsjetnika", "podsjecaj", "postavi", "stavi", "dodaj", "napravi", "namjesti", "me", "mi", "javi", "reci", "molim", "te", "bagley", "hej", "ej", "mozes", "mozeli", "moze", "li", "hocu", "treba", "trebam", "zelim", "daj", "novi", "nemoj", "zaboravit", "remind", "reminder", "set", "a", "an", "the", "add", "create", "please", "can", "you", "could", "would", "tell", "make", "new", "i", "need", "want", "ping", "hey", "up", "upozori", "za"];
        let mut k = 0;
        while k < a.t.len() && (lead.contains(&a.t[k].w.as_str()) || spans.iter().any(|s| k >= s.0 && k < s.1)) {
            k += 1;
        }
        spans.push((0, k));
        let raw = without(a.text, &a.t, &spans);
        let rt = toks(&raw);
        let raw = rest(&raw, &rt, &["me", "mi"], &["molim", "te", "please", "pls", "bagley", "u", "at", "za"]);
        let what = short(&errand(&raw, l), 160);
        let (at, wall, every) = match (d, &w) {
            (Some(d), None) => (c.now + d.secs as i64, false, 0),
            (_, Some(w)) => match w.at(c.local(), false) {
                Some(at) => (at, true, w.every),
                None => return self.ask_more(a, "remind_set", "Kad da te podsjetim?", "When shall I remind you?"),
            },
            _ => return self.ask_more(a, "remind_set", "Kad da te podsjetim?", "When shall I remind you?"),
        };
        let Some(id) = self.timers.add(Kind::Reminder, &what, at, wall, 0, every) else { return say(l, l.of("Podsjetnika je već previše. Otkaži neki.", "There are too many reminders already. Cancel some.")) };
        self.back.made = vec![id];
        let at = match (every, d.filter(|_| !wall)) {
            (0, Some(d)) => format!("{} {}", l.of("za", "in"), span(d.secs as i64, l)),
            (0, None) => moment(at, c.local(), l, c.clock24),
            _ => format!("{} {} {}", super::say::every(every, l), l.of("u", "at"), clock(at.rem_euclid(86400) / 60, l, c.clock24)),
        };
        let s = if what.is_empty() {
            self.pick(a, &["Podsjetit ću te {}. Na što, to znaš samo ti."], &["I'll remind you {}. Of what, only you know."]).replace("{}", &at)
        } else if !l.hr() && raw.to_lowercase().starts_with("to ") {
            format!("I'll remind you {at} to {what}.")
        } else {
            l.of("Podsjetit ću te {}: {w}.", "I'll remind you {}: {w}.").replace("{}", &at).replace("{w}", &what)
        };
        say(l, s).act(Do::Timers).card(Card::Timers(vec![id]))
    }

    /// One of them in a few words.
    fn told(i: &Item, l: Lang, c: &Ctx) -> String {
        let name = if i.label.is_empty() { String::new() } else { format!(" „{}”", i.label) };
        let name = if l.hr() { name } else { name.replace('„', "“") };
        match i.kind {
            Kind::Timer => format!("{}{name}: {} {}", l.of("timer", "timer"), l.of("još", "still"), span(i.left(c.now, c.offset), l)),
            Kind::Alarm if i.every != 0 => format!("{}{name} {} {} {}", l.of("budilica", "alarm"), super::say::every(i.every, l), l.of("u", "at"), clock(i.local(c.offset).rem_euclid(86400) / 60, l, c.clock24)),
            Kind::Alarm => format!("{}{name} {}", l.of("budilica", "alarm"), moment(i.local(c.offset), c.local(), l, c.clock24)),
            Kind::Reminder => format!("{}{name} {}", l.of("podsjetnik", "reminder"), moment(i.local(c.offset), c.local(), l, c.clock24)),
        }
    }

    /// Those a sentence is about, by their kind.
    fn meant(&self, a: &Ask) -> Vec<u32> {
        let kind = if a.has("alarm alarme alarma alarmi alarms budilicu budilica budilice budilicom") { Some(Kind::Alarm) } else if a.has("podsjetnik podsjetnike podsjetnika podsjetnici reminder reminders") { Some(Kind::Reminder) } else if a.has("timer timere timera timeri timers tajmer tajmere tajmera countdown odbrojavanje stopericu") { Some(Kind::Timer) } else { None };
        let v: Vec<u32> = self.timers.sorted(a.c.offset).iter().filter(|i| kind.is_none_or(|k| k == i.kind)).map(|i| i.id).collect();
        // "ugasi alarm" while only a timer runs: people mix them up
        if v.is_empty() && self.timers.items.len() == 1 {
            return self.timers.items.iter().map(|i| i.id).collect();
        }
        v
    }

    fn timer_list(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        let ids = self.meant(a);
        if ids.is_empty() {
            return say(l, self.pick(a, &["Ništa ne odbrojava.", "Ništa nije namješteno. Vrijeme ide i bez toga."], &["Nothing's set.", "Nothing's set. Time passes anyway."])).chip(l, "Timer 10 minuta", "Set a timer for 10 minutes");
        }
        let v: Vec<String> = ids.iter().filter_map(|i| self.timers.get(*i)).take(4).map(|i| Brain::told(i, l, c)).collect();
        let more = ids.len() - v.len();
        let mut s = capital(&if more > 0 { v.join(", ") } else { list(&v, l) });
        if more > 0 {
            s += &l.of(" i još {}", " and {} more").replace("{}", &more.to_string());
        }
        say(l, format!("{s}.")).card(Card::Timers(ids))
    }

    fn timer_cancel(&mut self, a: &Ask) -> Answer {
        let l = a.l;
        let ids = self.meant(a);
        if ids.is_empty() {
            return say(l, self.pick(a, &["Nemam što otkazati, ništa nije namješteno."], &["There's nothing to cancel, nothing's set."]));
        }
        if ids.len() == 1 || a.has("sve svi all every everything") {
            return self.cancel(a, &ids);
        }
        // by what it is called, by how long it runs, by when it rings
        let named: Vec<u32> = ids.iter().copied().filter(|i| self.timers.get(*i).is_some_and(|i| !i.label.is_empty() && toks(&i.label).iter().any(|w| w.w.len() > 2 && a.t.iter().any(|x| x.w.len() > 2 && (x.w.starts_with(w.w.trim_end_matches(['a', 'e', 'i', 'o', 'u'])) || slips(&x.w, &w.w) <= 1))))).collect();
        if named.len() == 1 {
            return self.cancel(a, &named);
        }
        if let Some(d) = duration(&a.t) {
            if let Some(i) = ids.iter().copied().find(|i| self.timers.get(*i).is_some_and(|i| i.kind == Kind::Timer && i.len == d.secs as i64)) {
                return self.cancel(a, &[i]);
            }
        }
        if let Some(m) = when(&a.t, a.c.today(), true).and_then(|w| w.min) {
            let v: Vec<u32> = ids.iter().copied().filter(|i| self.timers.get(*i).is_some_and(|i| i.kind != Kind::Timer && [m, m + 720].contains(&(i.local(a.c.offset).rem_euclid(86400) / 60)))).collect();
            if v.len() == 1 {
                return self.cancel(a, &v);
            }
        }
        let v: Vec<String> = ids.iter().filter_map(|i| self.timers.get(*i)).take(4).map(|i| Brain::told(i, l, a.c)).collect();
        self.wait = Some((Wait::Which(ids.clone()), a.c.now));
        let s = format!("{} {}.", l.of("Koji od njih? Imaš:", "Which one? You have:"), list(&v, l));
        Answer { asks: true, ..say(l, s).card(Card::Timers(ids)).chip(l, "Sve", "All of them") }
    }

    fn cancel(&mut self, a: &Ask, ids: &[u32]) -> Answer {
        let l = a.l;
        let gone: Vec<Item> = ids.iter().filter_map(|i| self.timers.get(*i)).cloned().collect();
        self.timers.cancel(ids);
        let s = match &gone[..] {
            [] => return say(l, l.of("Taj je već istekao.", "That one has gone off already.")),
            [i] => match i.kind {
                Kind::Timer => l.of("Timer je otkazan.", "The timer is off.").to_string(),
                Kind::Alarm => l.of("Budilica je otkazana.", "The alarm is off.").into(),
                Kind::Reminder => l.of("Podsjetnik je otkazan.", "The reminder is gone.").into(),
            },
            v => {
                let n = v.len() as i64;
                if l.hr() {
                    format!("Otkazano, {} {n}.", plural(n, "ukupno", "sva", "svih"))
                } else {
                    format!("All {n} cancelled.")
                }
            }
        };
        self.back = Back { gone, ..Default::default() };
        say(l, s).act(Do::Timers)
    }

    fn time(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        let min = c.local().rem_euclid(86400) / 60;
        if let Some(t) = town(&a.t, l.hr()) {
            let known = town_named(&t.name).map(|x| x.0).or_else(|| town(&toks(&t.name), true).and_then(|x| town_named(&x.name)).map(|x| x.0));
            if let Some(off) = known.and_then(|n| zone(n, c.now)) {
                let there = (c.now + off).rem_euclid(86400) / 60;
                let diff = (off - c.offset) / 3600;
                let place = if l.hr() { t.locative.as_ref().map(|x| format!("U {x} je")).unwrap_or(format!("{}:", t.name)) } else { format!("It's") };
                let time = clock(there, l, c.clock24);
                let s = if l.hr() { format!("{place} {time}.") } else { format!("{place} {time} in {}.", t.name) };
                let gap = if diff == 0 { l.of("isto kao ovdje", "same as here").into() } else if l.hr() { format!("{} {} {}", diff.abs(), plural(diff, "sat", "sata", "sati"), if diff > 0 { "ispred nas" } else { "iza nas" }) } else { format!("{} hour{} {}", diff.abs(), if diff.abs() == 1 { "" } else { "s" }, if diff > 0 { "ahead of us" } else { "behind us" }) };
                return say(l, s).card(Card::Big(time, format!("{}, {gap}", t.name)));
            }
            if t.locative.is_none() && known.is_none() {
                return say(l, l.of("Ne znam koliko je sati u mjestu {}.", "I don't know the time in {}.").replace("{}", &t.name));
            }
        }
        let time = clock(min, l, c.clock24);
        let late = (60..300).contains(&min);
        let s = if late { self.pick(a, &["Sad je {}.", "Sad je {}. Samo kažem."], &["It's {}.", "It's {}. Just saying."]) } else { self.pick(a, &["Sad je {}."], &["It's {}."]) };
        say(l, s.replace("{}", &time)).card(Card::Big(time, format!("{}, {}", capital(day_name(weekday(c.today()), l)), date_long(c.today(), l, true))))
    }

    fn date(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        let today = c.today();
        if a.has("tjedan week") && a.has("koji which number broj what") {
            let w = week(today);
            return say(l, l.of("Ovo je {}. tjedan u godini.", "This is week {} of the year.").replace("{}", &w.to_string()));
        }
        if a.has("godina year") && a.t.len() <= 5 {
            return say(l, l.of("Ovo je {}. godina.", "It's {}.").replace("{}", &date_of(today).0.to_string()));
        }
        let day = when(&a.t, today, false).and_then(|w| w.day).unwrap_or(0);
        let day = if a.has("jucer yesterday") { -1 } else if a.has("prekjucer") { -2 } else { day };
        let d = today + day;
        let (wd, long) = (day_name(weekday(d), l), date_long(d, l, true));
        let s = match day {
            0 => l.of("Danas je {w}, {d}", "It's {w}, {d}."),
            1 => l.of("Sutra je {w}, {d}", "Tomorrow is {w}, {d}."),
            2 => l.of("Prekosutra je {w}, {d}", "The day after tomorrow is {w}, {d}."),
            -1 => l.of("Jučer je bila {w}, {d}", "Yesterday was {w}, {d}."),
            -2 => l.of("Prekjučer je bila {w}, {d}", "That was {w}, {d}."),
            _ => l.of("To je {w}, {d}", "That's {w}, {d}."),
        };
        let s = if day < 0 && !wd.ends_with('a') { s.replace("bila", "bio") } else { s.into() };
        say(l, s.replace("{w}", wd).replace("{d}", &long)).card(Card::Big(capital(wd), long))
    }

    fn days_until(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        let today = c.today();
        let (day, gen, en) = match event(&a.t, today) {
            Some((d, hr, en)) => (d, hr.to_string(), en.to_string()),
            None => match date(&a.t).map(|_| ()).and_then(|_| when(&a.t, today, false)).and_then(|w| w.day).or_else(|| when(&a.t, today, false).and_then(|w| w.day)) {
                Some(d) => (today + d, date_long(today + d, Lang::Hr, false), date_long(today + d, Lang::En, false)),
                None => return self.ask_more(a, "days_until", "Do kojeg datuma?", "Until which date?"),
            },
        };
        let n = day - today;
        let full = format!("{}, {}", day_name(weekday(day), l), date_long(day, l, true));
        let s = match n {
            0 => l.of("To je danas.", "That's today.").to_string(),
            1 => l.of("Do {} je još jedan dan: sutra.", "One day until {}: it's tomorrow.").replace("{}", l.of(&gen, &en)),
            _ if l.hr() => format!("Do {gen} {} još {n} {}.", if plural(n, "1", "2", "5") == "2" { "su" } else { "je" }, plural(n, "dan", "dana", "dana")),
            _ => format!("{n} days until {en}."),
        };
        say(l, s).card(Card::Big(if n == 0 { l.of("Danas", "Today").into() } else if l.hr() { format!("{n} {}", plural(n, "dan", "dana", "dana")) } else { format!("{n} day{}", if n == 1 { "" } else { "s" }) }, capital(&full)))
    }

    // -------------------------------------------------------------- the weather
    fn weather(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        let place = town(&a.t, l.hr());
        let day = when(&a.t, c.today(), false).and_then(|w| w.day).unwrap_or(0);
        if day > 6 {
            return say(l, self.pick(a, &["Toliko daleko nitko ne vidi, samo neki to ne priznaju."], &["Nobody can see that far, though some won't admit it."]));
        }
        let about = if a.has("snijeg snijega snow snowing snjezit") {
            About::Snow
        } else if a.has("kisa kisu kise kisi kisobran kisobrana padat padati pada rain raining rainy umbrella pljusak wet") {
            About::Rain
        } else if a.has("hladno hladnije jaknu jakna jaknom cold colder jacket coat kaput freezing chilly zima smrzava ledeno sal kapu") {
            About::Cold
        } else if a.has("toplo toplije vruce warm hot vrucina kratke shorts") {
            About::Warm
        } else {
            About::All
        };
        let day = day.max(0) as usize;
        match (&place, &c.sky) {
            (None, Some(s)) if day < s.days.len() => self.sky(s, day, about, l),
            _ => {
                let name = place.map(|p| p.name).unwrap_or_default();
                say(l, self.pick(a, &["Gledam."], &["Let me look."])).act(Do::Sky { place: name, day, about })
            }
        }
    }

    /// The weather that was asked for, once it is there (`Do::Sky`).
    pub fn sky(&mut self, s: &Sky, day: usize, about: About, l: Lang) -> Answer {
        let Some(&(hi, lo, code, wet_p)) = s.days.get(day) else { return say(l, l.of("Prognoza ne ide tako daleko.", "The forecast doesn't go that far.")) };
        let today = day == 0;
        let known = town_named(&s.place).or_else(|| town(&toks(&s.place), true).and_then(|t| town_named(&t.name)));
        let here = |cap: bool| match known {
            _ if s.place.is_empty() => String::new(),
            Some(t) if l.hr() => format!("{} {}", if cap { "U" } else { "u" }, t.2),
            _ if l.hr() => String::new(),
            _ => format!("in {}", s.place),
        };
        let what = |c: i32| sky_words(c, l);
        // the hours that are left today say more than one word for the whole day
        let soon = s.hours.iter().find(|h| wet(h.2) || snowy(h.2));
        let will = if today { wet(s.code) || snowy(s.code) || soon.is_some() || wet(code) || snowy(code) } else { wet(code) || snowy(code) || wet_p >= 50 };
        let snow = if today { snowy(s.code) || s.hours.iter().any(|h| snowy(h.2)) || snowy(code) } else { snowy(code) };
        let when_hr = ["danas", "sutra", "prekosutra"].get(day).copied().unwrap_or("taj dan");
        let when_en = ["today", "tomorrow"].get(day).copied().unwrap_or("that day");
        let chance = if wet_p > 0 { format!(" ({})", percent(wet_p as f64, l)) } else { String::new() };
        let mut out = String::new();
        match about {
            About::Rain | About::Snow => {
                let asked = if about == About::Snow { snow } else { will && !snow || wet(s.code) };
                out = if asked {
                    match (l.hr(), about) {
                        (true, About::Snow) => format!("Da, {when_hr} izgleda na snijeg{chance}."),
                        (true, _) => format!("Da, {when_hr} izgleda na kišu{chance}. Kišobran nije loša ideja."),
                        (false, About::Snow) => format!("Yes, it looks like snow {when_en}{chance}."),
                        (false, _) => format!("Yes, it looks like rain {when_en}{chance}. An umbrella wouldn't hurt."),
                    }
                } else if snow && about == About::Rain {
                    if l.hr() { format!("Ne kiša, nego snijeg {when_hr}{chance}.") } else { format!("Not rain, but snow {when_en}{chance}.") }
                } else if l.hr() {
                    format!("Ne izgleda tako{}.", if today { "" } else if day == 1 { " za sutra" } else { "" })
                } else {
                    format!("It doesn't look like it{}.", if today { "" } else if day == 1 { " tomorrow" } else { "" })
                } + " ";
            }
            About::Cold | About::Warm => {
                let t = if today { s.feels } else { (hi + lo) / 2.0 };
                let cold = t < 14.0;
                let yes = cold == (about == About::Cold);
                out = match (l.hr(), yes, cold) {
                    (true, true, true) => "Da, obuci se. ",
                    (true, true, false) => "Da. ",
                    (true, false, true) => "Baš i ne, hladno je. ",
                    (true, false, false) => "Ne, jakna može ostati doma. ",
                    (false, true, true) => "Yes, wrap up. ",
                    (false, true, false) => "Yes. ",
                    (false, false, true) => "Not really, it's cold. ",
                    (false, false, false) => "No, the jacket can stay at home. ",
                }
                .into();
            }
            About::All => {}
        }
        if today {
            let feels = (s.feels - s.temp).abs() >= 3.0;
            if l.hr() {
                let h = here(true);
                out += &if h.is_empty() { format!("{}{} i {}", if s.place.is_empty() { String::new() } else { format!("{}: ", s.place) }, degrees(s.temp, l), what(s.code)) } else { format!("{h} je {} i {}", degrees(s.temp, l), what(s.code)) };
                if feels {
                    out += &format!(", a osjeća se kao {}", degrees(s.feels, l));
                }
                out += &format!(". Danas od {} do {}.", degrees(lo, l), degrees(hi, l));
            } else {
                let h = here(true);
                out += &format!("It's {} and {}{}", degrees(s.temp, l), what(s.code), if h.is_empty() { String::new() } else { format!(" {h}") });
                if feels {
                    out += &format!(", feels like {}", degrees(s.feels, l));
                }
                out += &format!(". Between {} and {} today.", degrees(lo, l), degrees(hi, l));
            }
        } else if l.hr() {
            let h = here(false);
            let w = if day <= 2 { capital(when_hr) } else { "Taj dan".into() };
            out += &format!("{w}{}: {}, od {} do {}.", if h.is_empty() { String::new() } else { format!(" {h}") }, what(code), degrees(lo, l), degrees(hi, l));
        } else {
            let h = here(false);
            out += &format!("{}{}: {}, {} to {}.", capital(when_en), if h.is_empty() { String::new() } else { format!(" {h}") }, what(code), degrees(lo, l), degrees(hi, l));
        }
        let mut r = say(l, out.trim()).card(Card::Sky(s.clone(), day));
        if today {
            r = r.chip(l, "A sutra?", "And tomorrow?");
        }
        (r.intent, r.p) = ("weather", 1.0);
        r
    }
    /// It could not be found out.
    pub fn no_sky(&mut self, place: &str, offline: bool, l: Lang) -> Answer {
        if offline {
            return say(l, l.of("Ne mogu do prognoze. Pogledaj kroz prozor, tako sam i ja mislio.", "I can't reach the forecast. Try the window, that was my plan too."));
        }
        if place.is_empty() {
            return say(l, l.of("Ne znam gdje si. Upiši grad u widget s vremenom, ili pitaj „vrijeme u Zagrebu”.", "I don't know where you are. Type your city into the weather widget, or ask for the weather in a town.")).chip(l, "Vrijeme u Zagrebu", "Weather in London");
        }
        say(l, l.of("Ne nalazim mjesto {}.", "I can't find a place called {}.").replace("{}", place))
    }

    // -------------------------------------------------------------- sums
    fn calc(&mut self, a: &Ask) -> Answer {
        let l = a.l;
        let Some(e) = sum(&a.t) else {
            if convert(&a.t).is_some() {
                return self.convert(a);
            }
            return self.ask_more(a, "calc", "Što da izračunam?", "What shall I work out?");
        };
        let Some(v) = calc(&e) else {
            return if e.contains("/0") { say(l, self.pick(a, &["S nulom se ne dijeli. I drugi su probali."], &["You can't divide by zero. Others have tried."])) } else { self.lost(a) };
        };
        self.result = Some(v);
        let out = num(v, l);
        // as it was written, if it was written with signs
        let what = if a.t.iter().any(|w| w.w.len() > 1 && w.w.chars().all(|c| c.is_ascii_lowercase())) {
            let lead = ["koliko", "kolko", "je", "iznosi", "izracunaj", "zbroji", "sta", "sto", "what", "whats", "is", "how", "much", "calculate", "compute", "work", "out", "bagley", "molim", "te", "mi", "reci", "please", "to", "are", "hej", "a", "daj", "racunaj"];
            let s = rest(a.text, &a.t, &lead, &["je", "molim", "te", "please", "=", "koliko", "to", "equals", "jednako", "iznosi"]);
            if s.is_empty() {
                a.text.into()
            } else {
                s
            }
        } else {
            pretty(&e)
        };
        say(l, self.pick(a, &["{}.", "To je {}."], &["{}.", "That's {}."]).replace("{}", &out)).card(Card::Sum(short(&what, 48), out))
    }

    fn convert(&mut self, a: &Ask) -> Answer {
        let l = a.l;
        let Some(x) = convert(&a.t) else {
            // money other than the kuna changes by the hour
            if a.has("dolar dolara dolare usd dollars dollar funta funti funte gbp pounds franak franaka chf jen yen bitcoin btc euro eura eur euros") {
                let q = rest(a.text, &a.t, &["koliko", "kolko", "je", "what", "whats", "is", "how", "much"], &["molim", "te", "please"]);
                self.wait = Some((Wait::Sure { acts: vec![Do::Url(search(&q))], done: l.of("Evo.", "There you go.").into(), bad: false }, a.c.now));
                let mut r = say(l, l.of("Tečaj se mijenja brže nego što ga pamtim. Da potražim?", "Exchange rates move faster than my memory. Shall I look it up?")).chip(l, "Da", "Yes").chip(l, "Ne", "No");
                r.asks = true;
                return r;
            }
            if sum(&a.t).is_some_and(|s| calc(&s).is_some()) {
                return self.calc(a);
            }
            return self.lost(a);
        };
        self.result = Some(x.out);
        let short = |v: f64| {
            // enough digits to use, not more
            let k = if v.abs() >= 100.0 { 10.0 } else if v.abs() >= 1.0 { 100.0 } else { return num((v * 1e5).round() / 1e5, l) };
            num((v * k).round() / k, l)
        };
        let (from, to) = (format!("{}\u{a0}{}", short(x.v), x.from), format!("{}\u{a0}{}", short(x.out), x.to));
        say(l, l.of("{a} je {b}.", "{a} is {b}.").replace("{a}", &from).replace("{b}", &to)).card(Card::Sum(from, to))
    }

    fn choose(&mut self, a: &Ask) -> Answer {
        let l = a.l;
        let lead = ["izaberi", "odaberi", "biraj", "odluci", "izmedju", "izmedu", "da", "li", "je", "bolje", "bagley", "mi", "molim", "te", "za", "mene", "sto", "sta", "reci", "hej", "daj", "hocu", "ajde", "choose", "between", "pick", "decide", "should", "i", "or", "for", "me", "please", "one", "of", "hey", "whats", "better", "what", "is", "help", "select", "jel", "ili"];
        let body = rest(a.text, &a.t, &lead, &["molim", "te", "please", "bagley", "ne", "znam", "odluciti"]);
        let t = toks(&body);
        let or = t.iter().any(|w| ["ili", "or", "il", "vs"].contains(&w.w.as_str()));
        let mut v: Vec<String> = vec![];
        let mut from = 0;
        for i in 0..=t.len() {
            let cut = i == t.len() || ["ili", "or", "il", "vs"].contains(&t[i].w.as_str()) || !or && ["i", "and"].contains(&t[i].w.as_str());
            let comma = i > from && i < t.len() && body[t[i - 1].end..t[i].at].contains(',');
            if cut || comma {
                if i > from {
                    v.push(body[t[from].at..t[i - 1].end].to_string());
                }
                from = i + cut as usize;
            }
        }
        v.retain(|s| !s.is_empty());
        if v.len() < 2 {
            return self.ask_more(a, "choose", "Između čega?", "Between what?");
        }
        let i = self.dice(v.len());
        let s = capital(&short(&hooks(&v[i]), 60));
        say(l, self.pick(a, &["{}.", "{}. Bez obrazloženja.", "{}. Ako pogriješim, nismo se čuli."], &["{}.", "{}. No reasons given.", "{}. If I'm wrong, we never spoke."]).replace("{}", &s))
    }

    // -------------------------------------------------------------- looking for things
    fn search(&mut self, intent: &'static str, a: &Ask) -> Answer {
        let l = a.l;
        let (lead, tail) = query_words(intent);
        let mut q = rest(a.text, &a.t, lead, tail);
        if q.is_empty() {
            return match intent {
                "youtube" => say(l, l.of("Otvaram YouTube.", "Opening YouTube.")).act(Do::Url("https://www.youtube.com".into())),
                "maps" => say(l, l.of("Otvaram karte.", "Opening the maps.")).act(Do::Url("https://www.google.com/maps".into())),
                "wikipedia" => self.ask_more(a, intent, "Što da potražim na Wikipediji?", "What shall I look up on Wikipedia?"),
                _ => self.ask_more(a, intent, "Što da potražim?", "What shall I look for?"),
            };
        }
        let (url, s) = match intent {
            "youtube" => (format!("https://www.youtube.com/results?search_query={}", enc(&q)), self.pick(a, &["Na YouTubeu: „{}”."], &["On YouTube: “{}”."])),
            "wikipedia" => (format!("https://{}.wikipedia.org/w/index.php?search={}", l.of("hr", "en"), enc(&q)), self.pick(a, &["Na Wikipediji: „{}”.", "Wikipedija o tome: „{}”. Vjeruj, ali provjeri."], &["On Wikipedia: “{}”.", "Wikipedia on “{}”. Trust, but verify."])),
            "maps" => {
                let way = a.has("put putanju rutu ruta navigacija navigiraj kako directions route navigate doci dodem dodjem stici get drive way vozi") && !has_row(&a.t, "u blizini") && !a.has("najbliza najblizi najblize nearest closest near");
                if let Some(t) = town(&a.t, l.hr()).filter(|t| t.locative.is_some() && toks(&q).len() <= t.to - t.from) {
                    q = t.name;
                }
                (if way { format!("https://www.google.com/maps/dir/?api=1&destination={}", enc(&q)) } else { format!("https://www.google.com/maps/search/?api=1&query={}", enc(&q)) }, if way { l.of("Evo puta: {}.", "Here's the way: {}.").into() } else { l.of("Na karti: {}.", "On the map: {}.").into() })
            }
            _ => (search(&q), self.pick(a, &["Tražim „{}”."], &["Searching for “{}”."])),
        };
        say(l, s.replace("{}", &short(&q, 48))).act(Do::Url(url))
    }

    fn site(&mut self, a: &Ask) -> Answer {
        let l = a.l;
        if let Some(u) = domain(a.text) {
            let name = u.split("//").nth(1).unwrap_or(&u).trim_end_matches('/').to_string();
            return say(l, l.of("Otvaram {}.", "Opening {}.").replace("{}", &short(&name, 40))).act(Do::Url(u));
        }
        if let Some(s) = site(&a.t) {
            return say(l, l.of("Otvaram {}.", "Opening {}.").replace("{}", s.1)).act(Do::Url(s.0.into()));
        }
        self.app_open(a)
    }

    fn wall(&mut self, intent: &str, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        if c.scenes.is_empty() {
            return say(l, l.of("Ovdje nema živih pozadina.", "There are no live wallpapers here."));
        }
        self.back.acts = if c.wall { vec![Do::Scene(c.scene.clone())] } else { vec![Do::Wall(false)] };
        if intent == "wall_off" || intent == "wall_on" {
            let on = intent == "wall_on";
            if on == c.wall {
                return say(l, if on { l.of("Pozadina se već miče.", "The wallpaper is on already.") } else { l.of("Pozadina ionako miruje.", "The wallpaper is off already.") });
            }
            self.back.acts = vec![Do::Wall(!on)];
            return say(l, if on { l.of("Živa pozadina je uključena.", "The live wallpaper is on.") } else { l.of("Živa pozadina je isključena.", "The live wallpaper is off.") }).act(Do::Wall(on));
        }
        let i = c.scenes.iter().position(|s| s.0 == c.scene).unwrap_or(0);
        let n = c.scenes.len();
        let to = match scene(&a.t, &c.scenes) {
            Some(k) => k,
            None if intent == "wall_next" && a.has("nasumicnu nasumicno random bilo slucajnu iznenadi surprise any koju") && n > 1 => (i + 1 + self.dice(n - 1)) % n,
            None if intent == "wall_next" => (i + if a.has("prethodnu proslu previous last") { n - 1 } else { 1 }) % n,
            None => {
                let v: Vec<String> = c.scenes.iter().map(|s| s.1.clone()).collect();
                let s = format!("{} {}.", l.of("Koju? Imam:", "Which one? I have:"), list(&v, l));
                let mut r = self.ask_more(a, "wall_set", "", "").with(s);
                r.chips = v.into_iter().take(3).collect();
                return r;
            }
        };
        let (id, name) = c.scenes[to].clone();
        if to == i && c.wall {
            return say(l, l.of("{} je već na zidu.", "{} is up already.").replace("{}", &name));
        }
        say(l, self.pick(a, &["Pozadina: {}."], &["Wallpaper: {}."]).replace("{}", &name)).act(Do::Scene(id))
    }

    // -------------------------------------------------------------- the PC
    /// "ugasi komp za pola sata": not by itself, but it can remind.
    fn later(&mut self, a: &Ask, what: &str) -> Option<Answer> {
        let (l, c) = (a.l, a.c);
        let secs = duration(&a.t).map(|d| d.secs as i64).or_else(|| when(&a.t, c.today(), false).filter(|w| w.min.is_some()).and_then(|w| w.at(c.local(), false)).map(|at| at - c.local()))?;
        let at = c.now + secs;
        self.wait = Some((Wait::More { intent: "remind_set", text: String::new() }, c.now));
        // a yes makes a reminder of it
        let id = self.timers.add(Kind::Reminder, what, at, false, 0, 0)?;
        self.wait = None;
        self.back.made = vec![id];
        let when = if secs < 86400 && duration(&a.t).is_some() { format!("{} {}", l.of("za", "in"), span(secs, l)) } else { moment(at + c.offset, c.local(), l, c.clock24) };
        Some(say(l, l.of("Sam to neću, bez tebe. Podsjetit ću te {}.", "I won't do that unattended. I'll remind you {} instead.").replace("{}", &when)).act(Do::Timers).card(Card::Timers(vec![id])).chip(l, "Vrati", "Undo"))
    }

    fn danger(&mut self, intent: &'static str, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        if intent != "trash_empty" {
            let what = match intent {
                "restart" => l.of("Ponovno pokreni računalo", "Restart the PC"),
                "signout" => l.of("Odjavi se", "Sign out"),
                _ => l.of("Ugasi računalo", "Shut down the PC"),
            };
            if let Some(r) = self.later(a, what) {
                return r;
            }
        }
        let (act, ask, yes, done) = match intent {
            "restart" => (Do::Power(Power::Restart), l.of("Ponovno pokrenuti računalo? Programi će se zatvoriti.", "Restart the PC? Your apps will close."), l.of("Ponovno pokreni", "Restart"), l.of("Vraćam se odmah.", "Back in a moment.")),
            "signout" => (Do::Power(Power::SignOut), l.of("Odjaviti te? Programi će se zatvoriti.", "Sign you out? Your apps will close."), l.of("Odjavi me", "Sign Out"), l.of("Odjavljujem.", "Signing out.")),
            "trash_empty" => (Do::EmptyTrash, l.of("Isprazniti koš? To se ne može vratiti.", "Empty the Trash? That can't be undone."), l.of("Isprazni", "Empty Trash"), l.of("Koš je prazan.", "The Trash is empty.")),
            _ => (Do::Power(Power::Shutdown), l.of("Ugasiti računalo? Programi će se zatvoriti.", "Shut down the PC? Your apps will close."), l.of("Ugasi", "Shut Down"), l.of("Laku noć.", "Good night.")),
        };
        self.wait = Some((Wait::Sure { acts: vec![act], done: done.into(), bad: true }, c.now));
        let mut r = say(l, ask).card(Card::Sure { text: ask.into(), yes: yes.into(), no: l.of("Odustani", "Cancel").into(), bad: true });
        r.asks = true;
        r
    }

    fn note(&mut self, a: &Ask) -> Answer {
        let l = a.l;
        let lead = ["zapisi", "zabiljezi", "pribiljezi", "dodaj", "stavi", "upisi", "napisi", "napravi", "nova", "novu", "novi", "u", "na", "biljeske", "biljeskama", "biljesku", "biljeska", "biljezi", "note", "notes", "mi", "si", "da", "molim", "te", "bagley", "hej", "ej", "popis", "listu", "zabiljesku", "nesto", "ovo", "moze", "mozes", "li", "zapamti", "za", "take", "a", "make", "add", "to", "my", "the", "down", "jot", "write", "that", "this", "please", "can", "you", "hey", "put", "of", "it", "new", "create", "save", "remember", "zapisat", "dodat", "hocu", "treba"];
        // "zapiši da ..." has its lead at the front only; "to" and "a" may begin what is written
        let tail = ["molim", "te", "please", "bagley"];
        let mut s = rest(a.text, &a.t, &lead, &tail);
        for t in [" u bilješke", " u biljeske", " u bilješku", " u biljesku", " na popis", " na listu", " to my notes", " to the notes", " to my note", " to the note", " in my notes", " to the list", " to my list"] {
            if s.to_lowercase().ends_with(t) && s.len() > t.len() {
                s.truncate(s.len() - t.len());
            }
        }
        let s = capital(hooks(s.trim_start_matches([':', '-', ' ', ','])).trim());
        if s.is_empty() {
            return self.ask_more(a, "note_add", "Što da zapišem?", "What shall I write down?");
        }
        say(l, self.pick(a, &["Zapisano.", "Zapisano. Papir pamti."], &["Noted.", "Written down, so you needn't remember it."])).act(Do::Note(s.clone())).card(Card::Note(s))
    }

    fn sysinfo(&mut self, a: &Ask) -> Answer {
        let (l, c) = (a.l, a.c);
        let gb = |b: u64| {
            let v = b as f64 / 1073741824.0;
            format!("{}\u{a0}GB", num(if v >= 100.0 { v.round() } else { (v * 10.0).round() / 10.0 }, l))
        };
        let ram = (l.of("Memorija", "Memory").to_string(), l.of("{u} od {a}", "{u} of {a}").replace("{u}", &gb(c.mem.1)).replace("{a}", &gb(c.mem.0)));
        let cpu = (l.of("Procesor", "Processor").to_string(), percent(c.cpu.round() as f64, l));
        let disk = c.disk.map(|(all, used)| (l.of("Slobodno na disku", "Free on the disk").to_string(), l.of("{u} od {a}", "{u} of {a}").replace("{u}", &gb(all.saturating_sub(used))).replace("{a}", &gb(all))));
        let up = (l.of("Radi već", "Running for").to_string(), span(c.uptime as i64 / 60 * 60, l));
        if a.has("ram rama ramu memorija memorije memoriju memory") && !a.has("disk disku storage") {
            let free = c.mem.0.saturating_sub(c.mem.1);
            let s = l.of("Zauzeto je {u} od {a}, slobodno {f}.", "{u} of {a} in use, {f} free.").replace("{u}", &gb(c.mem.1)).replace("{a}", &gb(c.mem.0)).replace("{f}", &gb(free));
            return say(l, s).card(Card::List(vec![ram]));
        }
        if let Some(d) = disk.clone().filter(|_| a.has("disk disku diska diskom prostora prostor mjesta storage space drive ssd")) {
            return say(l, l.of("Na disku je slobodno {}.", "{} free on the disk.").replace("{}", &d.1)).card(Card::List(vec![d]));
        }
        if a.has("upaljen upaljeno dugo long uptime ukljuceno ukljucen") {
            return say(l, l.of("Računalo radi već {}.", "This PC has been on for {}.").replace("{}", &up.1)).card(Card::List(vec![up]));
        }
        let names = a.has("kakav koji imam have model specs specifikacije kakvu koju which what") && !a.has("koliko much usage");
        if a.has("procesor procesora cpu processor") {
            if names && !c.cpu_name.is_empty() {
                return say(l, format!("{}.", c.cpu_name)).card(Card::List(vec![(cpu.0, c.cpu_name.clone())]));
            }
            return say(l, l.of("Procesor radi na {}.", "The processor is at {}.").replace("{}", &cpu.1)).card(Card::List(vec![cpu]));
        }
        if a.has("graficka graficku grafike gpu graphics grafika") && !c.gpu_name.is_empty() {
            return say(l, format!("{}.", c.gpu_name)).card(Card::List(vec![(l.of("Grafika", "Graphics").into(), c.gpu_name.clone())]));
        }
        let mut v = vec![];
        if names || a.has("specs specifikacije konfiguracija") {
            v.extend([(l.of("Procesor", "Processor").to_string(), c.cpu_name.clone()), (l.of("Grafika", "Graphics").to_string(), c.gpu_name.clone())].into_iter().filter(|x| !x.1.is_empty()));
        }
        if v.is_empty() {
            v.push(cpu);
        }
        v.push(ram);
        v.extend(disk);
        v.push(up);
        let busy = c.cpu >= 80.0 || c.mem.0 > 0 && c.mem.1 as f64 / c.mem.0 as f64 > 0.9;
        let s = if busy { self.pick(a, &["Ima posla, ali drži se."], &["Busy, but holding up."]) } else { self.pick(a, &["Sve u redu.", "Sve u redu. Bolje nego ja ponedjeljkom."], &["All in order.", "All in order. Better than me on a Monday."]) };
        say(l, s).card(Card::List(v))
    }

    // -------------------------------------------------------------- from outside
    /// What to say when something went off.
    pub fn rang(&mut self, due: &[Due], c: &Ctx) -> Answer {
        let l = self.lang;
        let mut v: Vec<String> = vec![];
        for d in due {
            let i = &d.item;
            let late = if d.late > 90 { l.of(" Trebalo je zvoniti prije {}, ali računalo je spavalo.", " It should have gone off {} ago, but the PC was asleep.").replace("{}", &span(d.late / 60 * 60, l)) } else { String::new() };
            v.push(match i.kind {
                Kind::Timer if i.label.is_empty() => l.of("Vrijeme je isteklo: {}.", "Time's up: {}.").replace("{}", &span(i.len, l)),
                Kind::Timer => l.of("Vrijeme je isteklo: {}.", "Time's up: {}.").replace("{}", &i.label),
                Kind::Alarm => format!("{}{}", l.of("Budilica: ", "Alarm: "), if i.label.is_empty() { clock(i.local(c.offset).rem_euclid(86400) / 60, l, c.clock24) } else { i.label.clone() }) + ".",
                Kind::Reminder if i.label.is_empty() => l.of("Rekao si da te podsjetim. Evo.", "You asked me to remind you. Consider it done.").into(),
                Kind::Reminder => format!("{}.", capital(&i.label)),
            } + &late);
        }
        Answer { intent: "rang", p: 1.0, ..say(l, v.join(" ")) }
    }

    /// Some things to say, for the empty panel.
    pub fn ideas(&self, c: &Ctx) -> Vec<String> {
        let l = self.only.unwrap_or(self.lang);
        let mut v: Vec<(&str, &str)> = vec![];
        if c.song.as_ref().is_some_and(|s| s.playing) {
            v.push(("Što svira?", "What's playing?"));
            v.push(("Sljedeća pjesma", "Next song"));
        }
        if !self.timers.items.is_empty() {
            v.push(("Koliko još?", "How much longer?"));
        }
        let h = c.hour();
        if h >= 20 || h < 3 {
            v.push(("Probudi me sutra u 7", "Wake me up tomorrow at 7"));
            if !c.dark {
                v.push(("Tamni način", "Dark mode"));
            }
        }
        if h >= 5 && h < 12 {
            v.push(("Kakvo je vrijeme?", "What's the weather like?"));
        }
        for x in [("Timer 10 minuta", "Set a timer for 10 minutes"), ("Stavi zvuk na 30", "Set the volume to 30"), ("Kakvo je vrijeme?", "What's the weather like?"), ("Što sve znaš?", "What can you do?")] {
            if !v.contains(&x) {
                v.push(x);
            }
        }
        v.into_iter().take(4).map(|x| l.of(x.0, x.1).to_string()).collect()
    }

    /// A tool the big model asked for (llm.rs): run like a sentence that was understood, with the
    /// same checks and the same questions.
    pub fn tool(&mut self, name: &str, args: &serde_json::Value, c: &Ctx, l: Lang) -> Option<Answer> {
        let s = |k: &str| args[k].as_str().map(|s| s.to_string()).or_else(|| args[k].as_f64().map(|v| v.to_string())).unwrap_or_default().trim().chars().take(200).collect::<String>();
        let n = |k: &str| args[k].as_f64().or_else(|| args[k].as_str().and_then(|s| s.trim().trim_end_matches('%').parse().ok()));
        let (intent, text): (&'static str, String) = match name {
            "open_app" => ("app_open", format!("open {}", s("name"))),
            "close_app" => ("app_close", format!("close {}", s("name"))),
            "set_volume" => ("vol_set", format!("volume {}", n("percent")?.clamp(0.0, 100.0).round())),
            "set_brightness" => ("bright_set", format!("brightness {}", n("percent")?.clamp(0.0, 100.0).round())),
            "dark_mode" => (if args["on"].as_bool()? { "dark_on" } else { "dark_off" }, "dark mode".into()),
            "music" => (
                match s("action").as_str() {
                    "play" => "play",
                    "pause" => "pause",
                    "next" => "next",
                    "previous" => "prev",
                    _ => return None,
                },
                "music".into(),
            ),
            "set_timer" => ("timer_set", format!("timer {} seconds{}", (n("minutes")? * 60.0).round(), if s("label").is_empty() { String::new() } else { format!(" for {}", s("label")) })),
            "weather" => ("weather", if s("place").is_empty() { "weather".into() } else { format!("weather in {}", s("place")) }),
            "web_search" => ("web_search", format!("search for {}", s("query"))),
            "youtube" => ("youtube", format!("youtube {}", s("query"))),
            "add_note" => ("note_add", format!("note: {}", s("text"))),
            "lock" => ("lock", "lock".into()),
            _ => return None,
        };
        if matches!(name, "open_app" | "close_app") && s("name").is_empty() || matches!(name, "web_search" | "youtube") && s("query").is_empty() || name == "add_note" && s("text").is_empty() {
            return None;
        }
        self.wait = None;
        let mut r = self.run(intent, &Ask { text: &text, t: toks(&text), l, c, many: false });
        (r.intent, r.p) = (intent, 1.0);
        self.last = Some(Last { intent, text, verb: String::new(), at: c.now });
        Some(r)
    }

    /// The big model has answered: the open question of the small one is off.
    pub fn answered(&mut self) {
        self.wait = None;
    }
    /// How Croatian a sentence is (0 = cannot tell); for the switches.
    pub fn croatian(&self, text: &str) -> f64 {
        self.guess(text).hr
    }
    pub fn waits(&self) -> bool {
        self.wait.is_some()
    }
}

impl Answer {
    fn with(mut self, s: String) -> Answer {
        self.say = s;
        self
    }
}

/// A word or two that people say in either language ("timer", "chrome", "i discord"): the talk goes
/// on in the one it was in.
fn both(t: &[Tok], c: &Ctx) -> bool {
    const SHARED: [&str; 40] = ["i", "a", "stop", "ok", "okej", "timer", "alarm", "mute", "unmute", "play", "pause", "next", "bluetooth", "screenshot", "restart", "reset", "reboot", "shutdown", "sleep", "lock", "wifi", "desktop", "youtube", "google", "netflix", "facebook", "instagram", "random", "volume", "max", "min", "spotify", "x", "party", "bye", "hi", "da", "no", "undo", "help"];
    if t.len() > 3 || t.iter().any(|w| ["da", "no"].contains(&w.w.as_str())) {
        return false;
    }
    let app = find_app(t, &c.apps).filter(|f| f.score >= 90).map(|f| f.from..f.to).unwrap_or(0..0);
    t.iter().enumerate().all(|(i, w)| app.contains(&i) || SHARED.contains(&w.w.as_str()) || w.w.chars().all(|c| c.is_ascii_digit()))
}

/// The first letter small, for the middle of a sentence.
fn lower(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_lowercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// A sum with the signs of a schoolbook.
fn pretty(e: &str) -> String {
    let mut o = String::new();
    for c in e.chars().filter(|c| !c.is_whitespace()) {
        match c {
            '*' => o.push_str(" × "),
            '/' => o.push_str(" ÷ "),
            '+' => o.push_str(" + "),
            '-' if o.is_empty() || o.ends_with([' ', '(']) => o.push('−'),
            '-' => o.push_str(" − "),
            c => o.push(c),
        }
    }
    o
}

/// His name at the front (or at the end) is only a call.
fn call(text: &str) -> &str {
    let mut s = text.trim();
    let t = toks(s);
    let him = |w: &str| ["bagley", "bagli", "begli", "bejgli", "bagly", "begley", "baglei", "beglej", "baglej", "bagleyu"].contains(&w);
    let mut k = 0;
    while k < t.len() && (["hej", "ej", "hey", "ok", "okej", "oj", "e", "yo", "alo"].contains(&t[k].w.as_str())) {
        k += 1;
    }
    if k < t.len() && him(&t[k].w) && k <= 2 {
        s = t.get(k + 1).map(|n| &s[n.at..]).unwrap_or("");
    }
    let t = toks(s);
    if t.len() > 1 && him(&t[t.len() - 1].w) {
        s = s[..t[t.len() - 2].end].trim_end();
    }
    s
}

/// One thing said across the word at `k`: "5 minuta i 30 sekundi", "dvadeset i pet", "u 7 i 30".
fn bridged(t: &[Tok], from: usize, k: usize, r: usize) -> bool {
    let over = |a: usize, b: usize| a < k && b > k.max(r - 1);
    if duration(&t[from..]).is_some_and(|d| over(from + d.from, from + d.to)) || numbers(&t[from..]).iter().any(|n| over(from + n.from, from + n.to)) {
        return true;
    }
    when(&t[from..], 20000, true).is_some_and(|w| w.spans.iter().any(|s| over(from + s.0, from + s.1)))
}

fn search(q: &str) -> String {
    format!("https://www.google.com/search?q={}", enc(q))
}
pub fn enc(s: &str) -> String {
    s.trim().bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else if b == b' ' { "+".into() } else { format!("%{b:02X}") }).collect()
}

/// Seconds from UTC in a town, now.
fn zone(name: &str, now: i64) -> Option<i64> {
    let z = ZONES.iter().find(|z| z.0 == name);
    let (std, rule) = match z {
        Some(z) => (z.1 as i64, z.2),
        // everything near is on our time
        None => (1, 1),
    };
    let (y, _, _) = date_of(now.div_euclid(86400));
    // the n-th Sunday of a month (0 = the last)
    let sunday = |m: i64, n: i64| {
        if n == 0 {
            let last = days_of(if m == 12 { y + 1 } else { y }, m % 12 + 1, 1) - 1;
            last - weekday(last)
        } else {
            let first = days_of(y, m, 1);
            first + (7 - weekday(first)) % 7 + 7 * (n - 1)
        }
    };
    let dst = match rule {
        1 => (sunday(3, 0) * 86400 + 3600..sunday(10, 0) * 86400 + 3600).contains(&now),
        2 => (sunday(3, 2) * 86400 + 7200 - std * 3600..sunday(11, 1) * 86400 + 3600 - std * 3600).contains(&now),
        3 => !(sunday(4, 1) * 86400 + 7200 - std * 3600..sunday(10, 1) * 86400 + 7200 - std * 3600).contains(&now),
        _ => false,
    };
    Some((std + dst as i64) * 3600)
}

/// The week of the year, the ISO way.
fn week(day: i64) -> i64 {
    let thu = day - (weekday(day) + 6) % 7 + 3;
    let (y, _, _) = date_of(thu);
    (thu - days_of(y, 1, 1)) / 7 + 1
}

/// What the made-up PC looks like after this.
pub fn pretend(c: &mut Ctx, d: &Do) {
    match d {
        Do::Volume(v) => c.volume = Some(*v),
        Do::Mute(m) => c.muted = *m,
        Do::MicMute(m) => c.mic_muted = Some(*m),
        Do::Brightness(v) => c.brightness = Some(*v),
        Do::Dark(d) => c.dark = *d,
        Do::Bluetooth(b) => c.bluetooth = Some(*b),
        Do::Headphones(h) => c.headphones.iter_mut().for_each(|x| x.1 = *h),
        Do::Media(m) => c.song.iter_mut().for_each(|s| s.playing = *m != Media::Pause),
        Do::Scene(s) => (c.scene, c.wall) = (s.clone(), true),
        Do::Wall(w) => c.wall = *w,
        Do::Bass(b) => c.bass = *b,
        Do::Eq(on, p) => {
            c.eq = *on;
            if let Some(p) = p {
                c.preset = p.to_string();
            }
        }
        Do::Open(a) | Do::Switch(a) => {
            if !c.running.iter().any(|r| r.name == a.name) {
                c.running.push(App { id: a.id.replacen("i:", "r:", 1), name: a.name.clone() });
            }
            c.front = a.name.clone();
        }
        Do::Close(a) => {
            c.running.retain(|r| r.name != a.name);
            if c.front == a.name {
                c.front.clear();
            }
        }
        Do::CloseFront => {
            let f = std::mem::take(&mut c.front);
            c.running.retain(|r| r.name != f);
        }
        Do::CloseAll(but) => {
            c.running.retain(|r| Some(r) == but.as_ref());
            c.front.clear();
        }
        _ => {}
    }
}

/// A made-up PC on the last evening of 2026, for the tests, the switches and the previews.
pub fn sample() -> Ctx {
    let apps = |v: &[&str], pre: &str| v.iter().map(|n| App { id: format!("{pre}{}", plain(n).replace(' ', "-")), name: n.to_string() }).collect::<Vec<_>>();
    let sky = Sky {
        place: "Zagreb".into(),
        temp: 2.4,
        feels: -1.6,
        code: 3,
        day: false,
        hours: vec![(19, 2.1, 3), (20, 1.6, 3), (21, 1.0, 71), (22, 0.4, 73), (23, 0.1, 73), (0, -0.3, 71)],
        days: vec![(3.8, -0.6, 73, 70), (1.2, -3.4, 71, 55), (4.6, -2.0, 2, 10), (6.1, 0.3, 61, 65), (7.4, 1.8, 3, 20), (5.0, -0.2, 0, 0), (3.3, -1.5, 45, 5)],
    };
    Ctx {
        // Thursday, 31 December 2026, 18:42 in Zagreb
        now: 20818 * 86400 + 17 * 3600 + 42 * 60,
        offset: 3600,
        clock24: false,
        apps: apps(
            &["Google Chrome", "Discord", "Spotify", "Steam", "Visual Studio Code", "Notepad", "Microsoft Edge", "Word", "Excel", "PowerPoint", "Calculator", "WhatsApp", "VLC media player", "OBS Studio", "Adobe Photoshop 2026", "Paint", "Settings", "Task Manager", "Counter-Strike 2", "Minecraft Launcher", "Rocket League", "Kerbal Space Program", "LM Studio", "File Explorer", "Snipping Tool", "Clock", "Camera", "Opera", "Epic Games Launcher", "Telegram Desktop"],
            "i:",
        ),
        running: apps(&["Google Chrome", "Discord", "Spotify", "Visual Studio Code"], "r:"),
        front: "Google Chrome".into(),
        volume: Some(0.4),
        muted: false,
        mic_muted: Some(false),
        brightness: Some(0.7),
        dark: false,
        bluetooth: Some(true),
        headphones: Some(("AirPods Pro".into(), false)),
        hp: Some(Hp { model: "AirPods Pro, 1st generation".into(), cancels: Some(true), voices: Some(true), stem: true }),
        batteries: vec![("AirPods Pro".into(), 82), ("MX Master 3S".into(), 45), ("Keyboard K380".into(), 14)],
        song: Some(Song { title: "Midnight Rail".into(), artist: "The Paper Lanterns".into(), playing: true }),
        sky: Some(sky),
        cpu: 12.0,
        mem: (17_179_869_184, 9_878_424_780),
        disk: Some((1_000_204_886_016, 612_000_000_000)),
        uptime: 5 * 3600 + 12 * 60,
        cpu_name: "AMD Ryzen 5 5600".into(),
        gpu_name: "NVIDIA GeForce RTX 3060".into(),
        scenes: [("flux", "Flux"), ("dancers", "Neon Dancers"), ("space", "Space"), ("islands", "Islands"), ("city", "Neon City"), ("cave", "Crystal Cave"), ("ocean", "Ocean")].iter().map(|x| (x.0.into(), x.1.into())).collect(),
        scene: "space".into(),
        wall: true,
        eq: true,
        preset: "flat".into(),
        bass: 3.0,
    }
}

#[cfg(test)]
mod headphones {
    use super::*;

    #[test]
    fn says_what_the_headphones_can_do() {
        let c = sample();
        let mut b = Brain::seeded(Lang::En, 7);
        for s in ["which generation are my airpods", "do my airpods have noise cancellation", "turn on transparency"] {
            let r = b.ask(s, &c);
            assert_eq!(r.intent, "hp_info", "{s}");
            assert!(r.say.contains("1st generation") && r.say.contains("lets voices in") && r.say.contains("stem"), "{}", r.say);
        }
        for s in ["koja su generacija moje airpodsice, mislim airpodsi", "imaju li slušalice poništavanje buke"] {
            let r = b.ask(s, &c);
            assert!(r.intent == "hp_info" && r.say.contains("1. generacija") && r.say.contains("propušta glasove"), "{s}: {} {}", r.intent, r.say);
        }
        // what it knew before is not caught by this
        for (s, i) in [("connect my airpods", "hp_on"), ("koliko baterije imaju slušalice", "battery"), ("odspoji slušalice", "hp_off")] {
            assert_eq!(b.ask(s, &c).intent, i, "{s}");
        }
        let none = Ctx { hp: None, ..c };
        assert!(b.ask("do my headphones have noise cancellation", &none).say.contains("can't tell"));
    }
}
