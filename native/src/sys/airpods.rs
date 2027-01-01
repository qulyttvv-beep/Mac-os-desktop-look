// Headphones. AirPods and Beats announce themselves over Bluetooth LE (model, batteries, lid,
// in-ear sensors); every pair that is paired with this PC is followed through Core Audio and
// can be connected with one click. One thread: it sleeps until something arrives, scans only
// when a pair of Apple's is paired and somebody wants to know, and stops when the PC sleeps.
//
// The announcement is Apple's "proximity pairing" message. Its layout was worked out by
// furiousMAC/continuity, OpenPods, AirPodsDesktop, CAPod and LibrePods. They disagree about
// which bud the in-ear bits mean; the rule here is the one all published samples obey (tests).
//
// The names of these devices contain people's names: they go on the screen, never in the log.
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::core::*;
use windows::Devices::Bluetooth::Advertisement::*;
use windows::Devices::Radios::*;
use windows::Foundation::TypedEventHandler;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::*;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToGUID;
use windows::Win32::System::Com::*;
use windows::Win32::System::Power::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::util::{from_pwstr, from_wide, now, WStr};

// ------------------------------------------------------------------ models
/// What a pair looks like: chooses the 3D model on the card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shape {
    /// AirPods 1 and 2: a long stem, no ear tips
    Long,
    /// AirPods 3 to 5: a short stem, no ear tips
    Short,
    /// AirPods Pro: a short stem and silicone tips
    Tips,
    /// AirPods Max
    Max,
    /// any other pair of buds
    #[default]
    Buds,
    /// any other headphones with a band
    Headphones,
    /// connected the same way, but not headphones: there is no card for it
    Speaker,
}

#[derive(Debug, PartialEq)]
pub struct Model {
    pub id: u16,
    pub name: &'static str,
    /// with the generation said in full
    pub full: &'static str,
    pub shape: Shape,
    /// one battery for the whole headset
    pub one: bool,
    /// what it does with the noise around
    can: u8,
}
const CANCELS: u8 = 1;
/// transparency: voices and the world around come through
const VOICES: u8 = 2;
/// Adaptive Audio and Conversation Awareness
const ADAPTS: u8 = 4;
const BOTH: u8 = CANCELS | VOICES;
const ALL: u8 = BOTH | ADAPTS;
/// not known: nothing is said about it
const UNSAID: u8 = 128;
const fn m(id: u16, name: &'static str, full: &'static str, shape: Shape, one: bool, can: u8) -> Model {
    Model { id, name, full, shape, one, can }
}
/// The numbers are Bluetooth product ids: the same in the announcement and in the pairing.
const MODELS: [Model; 30] = [
    m(0x2002, "AirPods", "AirPods, 1st generation", Shape::Long, false, 0),
    m(0x200f, "AirPods 2", "AirPods, 2nd generation", Shape::Long, false, 0),
    m(0x2013, "AirPods 3", "AirPods, 3rd generation", Shape::Short, false, 0),
    m(0x2019, "AirPods 4", "AirPods, 4th generation", Shape::Short, false, 0),
    m(0x201b, "AirPods 4 ANC", "AirPods, 4th generation with ANC", Shape::Short, false, ALL),
    m(0x2036, "AirPods 5", "AirPods, 5th generation", Shape::Short, false, ALL),
    m(0x2030, "AirPods 5", "AirPods, 5th generation", Shape::Short, false, ALL),
    m(0x200e, "AirPods Pro", "AirPods Pro, 1st generation", Shape::Tips, false, BOTH),
    m(0x2014, "AirPods Pro 2", "AirPods Pro, 2nd generation (Lightning)", Shape::Tips, false, ALL),
    m(0x2024, "AirPods Pro 2 USB-C", "AirPods Pro, 2nd generation (USB-C)", Shape::Tips, false, ALL),
    m(0x2027, "AirPods Pro 3", "AirPods Pro, 3rd generation", Shape::Tips, false, ALL),
    m(0x200a, "AirPods Max", "AirPods Max, 1st generation (Lightning)", Shape::Max, true, BOTH),
    m(0x201f, "AirPods Max USB-C", "AirPods Max, 1st generation (USB-C)", Shape::Max, true, BOTH),
    m(0x202d, "AirPods Max 2", "AirPods Max, 2nd generation", Shape::Max, true, ALL),
    m(0x200b, "Powerbeats Pro", "Powerbeats Pro", Shape::Buds, false, 0),
    m(0x201d, "Powerbeats Pro 2", "Powerbeats Pro 2", Shape::Buds, false, BOTH),
    m(0x2011, "Beats Studio Buds", "Beats Studio Buds", Shape::Buds, false, BOTH),
    m(0x2016, "Beats Studio Buds +", "Beats Studio Buds +", Shape::Buds, false, BOTH),
    m(0x2012, "Beats Fit Pro", "Beats Fit Pro", Shape::Buds, false, BOTH),
    m(0x2026, "Beats Solo Buds", "Beats Solo Buds", Shape::Buds, false, 0),
    m(0x2003, "Powerbeats 3", "Powerbeats 3", Shape::Buds, true, 0),
    m(0x200d, "Powerbeats 4", "Powerbeats 4", Shape::Buds, true, 0),
    m(0x2005, "BeatsX", "BeatsX", Shape::Buds, true, 0),
    m(0x2010, "Beats Flex", "Beats Flex", Shape::Buds, true, 0),
    m(0x2006, "Beats Solo 3", "Beats Solo 3", Shape::Headphones, true, 0),
    m(0x2025, "Beats Solo 4", "Beats Solo 4", Shape::Headphones, true, 0),
    m(0x200c, "Beats Solo Pro", "Beats Solo Pro", Shape::Headphones, true, BOTH),
    m(0x2009, "Beats Studio 3", "Beats Studio 3", Shape::Headphones, true, CANCELS),
    m(0x2017, "Beats Studio Pro", "Beats Studio Pro", Shape::Headphones, true, BOTH),
    m(0x2038, "Beats 360", "Beats 360", Shape::Headphones, true, UNSAID),
];
pub fn model(id: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.id == id)
}

/// What a pair can do, as far as that is known.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct About {
    /// "AirPods Pro, 1st generation"
    pub model: &'static str,
    pub cancels: Option<bool>,
    pub voices: Option<bool>,
    pub adapts: bool,
    /// How to go from one to the other on the headphones themselves. From Windows it cannot be
    /// done: Apple's commands go over an L2CAP channel, which Windows opens for drivers only.
    pub switch: &'static str,
}
/// Other brands, by their name: cancels noise, lets voices in, how to switch.
const OTHERS: [(&str, bool, bool, &str); 3] = [
    ("redmi buds 6 active", false, false, ""),
    ("wh-1000xm", true, true, "Press the button on the left cup"),
    ("wf-1000xm", true, true, "Tap the left bud"),
];
pub fn about(p: &Pods) -> About {
    if let Some(m) = model(p.model) {
        if m.can == UNSAID {
            return About { model: m.full, ..Default::default() };
        }
        let cancels = m.can & CANCELS != 0;
        let switch = match m.shape {
            Shape::Tips | Shape::Short if cancels => "Hold a stem until it chimes",
            Shape::Max if cancels => "Press the long button",
            _ => "",
        };
        return About { model: m.full, cancels: Some(cancels), voices: Some(m.can & VOICES != 0), adapts: m.can & ADAPTS != 0, switch };
    }
    let n = p.name.to_lowercase();
    OTHERS.iter().find(|o| n.contains(o.0)).map(|o| About { cancels: Some(o.1), voices: Some(o.2), switch: o.3, ..Default::default() }).unwrap_or_default()
}

/// Other brands say only "headset" about themselves, the rest is in the name.
fn shape_of(name: &str, minor: u8) -> Shape {
    let n = name.to_lowercase();
    let has = |l: &[&str]| l.iter().any(|w| n.contains(w));
    if has(&["bud", "pods", "earphone", "earbuds", "tws", "freeclip", "linkbuds", "in-ear"]) || n.starts_with("wf-") {
        Shape::Buds
    } else if has(&["headphone", "over-ear", "quietcomfort", "momentum", "wh-", "wh1", "live 6", "tune 7", "space one", "headset", "arctis", "cloud"]) {
        Shape::Headphones
    } else {
        // the class of device: 5 loudspeaker, 7 portable, 8 car, 10 hi-fi; 6 is headphones,
        // but buds use it as well
        match minor {
            5 | 7..=10 => Shape::Speaker,
            _ => Shape::Buds,
        }
    }
}

// ------------------------------------------------------------------ the announcement
/// One battery: percent (steps of ten) when known, and whether it charges.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cell {
    pub pct: Option<u8>,
    pub charging: bool,
}
/// Something that is true of the left and of the right bud.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pair {
    pub left: bool,
    pub right: bool,
}
impl Pair {
    pub fn count(self) -> u8 {
        self.left as u8 + self.right as u8
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Advert {
    pub model: u16,
    pub left: Cell,
    pub right: Cell,
    pub case: Cell,
    /// headsets with one battery use this one instead of the three
    pub one: Cell,
    pub worn: Pair,
    /// lying in the case
    pub cased: Pair,
    /// who speaks: one of the buds, or both when it is a headset
    pub speaks: Pair,
    /// who it knows anything about: the other bud only while the two are in touch
    pub knows: Pair,
    /// lid open? Known only while a bud in the case speaks
    pub lid: Option<bool>,
    /// counts the lid's openings and closings, 0 to 7
    pub lids: u8,
    pub colour: u8,
    /// 0 not connected to anything, 4 idle, 5 music, 6 call, 7 ringing, 9 hanging up
    pub link: u8,
}

/// Reads the data of Apple's manufacturer section (what follows the company number).
pub fn parse(d: &[u8]) -> Option<Advert> {
    // the section is a row of messages: type, length, body. Ours is type 7 with 25 bytes;
    // copies of AirPods send 19 bytes that do not follow this layout
    let mut rest = d;
    let b = loop {
        let (&[ty, len], tail) = rest.split_first_chunk::<2>()?;
        let body = tail.get(..len as usize)?;
        if ty == 0x07 && len == 0x19 {
            break body;
        }
        rest = &tail[len as usize..];
    };
    // 1 = a pair in use, 0 = one that waits to be paired (laid out differently)
    if b[0] != 1 {
        return None;
    }
    let (id, st, pods, misc) = (u16::from_le_bytes([b[1], b[2]]), b[3], b[4], b[5]);
    let bit = |n: u8| st >> n & 1 == 1;
    let cell = |v: u8, charging: bool| Cell { pct: (v != 15).then(|| v.min(10) * 10), charging: charging && v != 15 };
    let mut a = Advert {
        model: id,
        left: Cell::default(),
        right: Cell::default(),
        case: Cell::default(),
        one: Cell::default(),
        worn: Pair::default(),
        cased: Pair::default(),
        speaks: Pair { left: true, right: true },
        knows: Pair { left: true, right: true },
        lid: None,
        lids: b[6] & 7,
        colour: b[7],
        link: b[8],
    };
    let (low, high) = (cell(pods & 15, misc & 0x10 != 0), cell(pods >> 4, misc & 0x20 != 0));
    if let Some(m) = model(id).filter(|m| m.one) {
        a.one = low;
        // the first two AirPods Max say "worn" in bit 5; the third has a sensor in each cup
        let on = m.shape == Shape::Max && if id == 0x202d { bit(1) || bit(3) } else { bit(5) };
        a.worn = Pair { left: on, right: on };
        return Some(a);
    }
    // the bud that speaks comes first everywhere; bit 5 says that it is the left one
    let left = bit(5);
    (a.left, a.right) = if left { (low, high) } else { (high, low) };
    a.case = cell(misc & 15, misc & 0x40 != 0);
    // the two in-ear bits change places with the speaking side, and once more while the
    // speaking bud lies in the case
    let in_case = bit(6);
    a.worn = if left != in_case { Pair { left: bit(1), right: bit(3) } } else { Pair { left: bit(3), right: bit(1) } };
    a.cased = if bit(2) {
        Pair { left: true, right: true }
    } else if bit(4) || in_case {
        Pair { left: left == in_case, right: left != in_case }
    } else {
        Pair::default()
    };
    // a bud charges in the case and nowhere else: right after it was taken out the flag still
    // stands, and the two buds do not even agree whose it is
    a.left.charging &= a.cased.left;
    a.right.charging &= a.cased.right;
    a.speaks = Pair { left, right: !left };
    // "not worn" about a bud with an unknown battery means only that nothing is known
    let other = if left { a.right.pct.is_some() || a.worn.right || a.cased.right } else { a.left.pct.is_some() || a.worn.left || a.cased.left };
    a.knows = Pair { left: left || other, right: !left || other };
    a.lid = (in_case || bit(2)).then(|| b[6] >> 3 & 1 == 0);
    Some(a)
}

// ------------------------------------------------------------------ following one pair
/// Weaker than this (dBm) is another room or another flat. A PC under a desk hears a case on
/// the desk at about -60, across the room at -65 to -75, next door at -85.
const FLOOR: i16 = -82;
/// ...while it plays sound for this PC its owner may walk around.
const FLOOR_IN_USE: i16 = -92;
/// The case was opened near the PC.
const NEAR: i16 = -72;
/// Windows says this when the radio has not measured the message.
const NO_SIGNAL: i16 = -127;
/// So many seconds without a word: gone. (Buds in a closed case fall silent.)
const GONE: f64 = 45.0;
/// A headset without a case speaks whenever it moves: it is news only after a real absence.
const GONE_ONE: f64 = 300.0;
/// How long an address is believed: they change every quarter of an hour or so.
const KNOWN: f64 = 60.0;
/// What a bud says about itself outweighs what the other one says for this long.
const OWN: f64 = 2.5;
/// The second bud may tell of the same opening this much later.
const AGAIN: f64 = 20.0;

struct Source {
    addr: u64,
    at: f64,
    rssi: f32,
}
/// A battery and when it was read. Nobody tells everything: a bud knows its own and, while
/// the two are in touch, the other's; the case only speaks through a bud lying in it.
#[derive(Clone, Copy, Default)]
struct Kept {
    cell: Cell,
    at: f64,
}
impl Kept {
    fn hear(&mut self, new: Cell, t: f64) {
        if new.pct.is_some() {
            *self = Kept { cell: new, at: t };
        }
    }
    fn fade(&mut self, t: f64, keep: f64) {
        if t - self.at > keep {
            self.cell = Cell::default();
        }
    }
    /// Could the battery have come from here to there since? Buds lose ten percent in half
    /// an hour and win them back in five minutes. After a while nobody can tell.
    fn fits(&self, c: Cell, t: f64) -> Option<bool> {
        let age = t - self.at;
        let (a, b) = (self.cell.pct?, c.pct?);
        (age < 1800.0).then(|| a.abs_diff(b) as f64 <= 10.0 + 10.0 * (age / 300.0).floor())
    }
}
/// One bud. It speaks for itself from an address of its own.
#[derive(Clone, Copy, Default)]
struct Bud {
    bat: Kept,
    worn: Option<bool>,
    /// said once about the ear, not believed yet
    said: Option<bool>,
    cased: Option<bool>,
    /// anything known of it at
    at: f64,
    /// spoke for itself at
    own: Option<f64>,
    /// what it said about the lid last: open, and its count of openings and closings
    lids: Option<(bool, u8)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Near,
    Update,
    Gone,
    Ear(Pair, Pair),
}

/// One pair, followed through its messages. The addresses are random and change now and then,
/// and other people have the same model: a new address is believed when it tells the same
/// story, from not too far away.
#[derive(Default)]
struct Follow {
    src: Vec<Source>,
    /// heard last at
    last: Option<f64>,
    bud: [Bud; 2],
    case: Kept,
    one: Kept,
    /// as the buds in the case say; None when nobody is in there
    lid: Option<bool>,
    colour: u8,
    /// opened at this time, but too far away so far
    opened: Option<f64>,
    /// the last opening
    open_at: Option<f64>,
    here: bool,
}

impl Follow {
    fn worn(&self) -> Pair {
        Pair { left: self.bud[0].worn == Some(true), right: self.bud[1].worn == Some(true) }
    }
    fn cased(&self) -> Pair {
        Pair { left: self.bud[0].cased == Some(true), right: self.bud[1].cased == Some(true) }
    }

    /// Is this message from the pair as it was when it was last heard? None: can't tell.
    fn fits(&self, ad: &Advert, t: f64) -> Option<bool> {
        let known = [self.bud[0].bat.fits(ad.left, t), self.bud[1].bat.fits(ad.right, t), self.case.fits(ad.case, t), self.one.fits(ad.one, t), (self.last.is_some() && self.colour != ad.colour).then_some(false)];
        known.into_iter().flatten().reduce(|a, b| a && b)
    }

    /// Is this message from the pair we follow?
    fn ours(&mut self, addr: u64, rssi: i16, ad: &Advert, in_use: bool, t: f64) -> bool {
        self.src.retain(|s| t - s.at < KNOWN);
        if let Some(s) = self.src.iter_mut().find(|s| s.addr == addr) {
            // once known it stays known, however weak it gets
            if rssi != NO_SIGNAL {
                s.rssi += (rssi as f32 - s.rssi) * 0.3;
            }
            s.at = t;
            return true;
        }
        if rssi == NO_SIGNAL {
            return false;
        }
        let fits = self.fits(ad, t);
        let floor = if in_use { FLOOR_IN_USE } else { FLOOR };
        let ok = match self.src.iter().max_by(|a, b| a.at.total_cmp(&b.at)) {
            // the other bud, or the same one with its next address
            Some(_) if fits != Some(false) => rssi >= floor,
            // another story while ours speaks: somebody else's. It takes over only when ours
            // has been quiet for a while and this one is much closer
            Some(s) => !in_use && t - s.at > 10.0 && rssi >= NEAR && rssi as f32 > s.rssi + 10.0,
            // nothing for a minute: ours when the story goes on, or when it is close (a long
            // charge changes the story)
            None if in_use => rssi >= if fits == Some(false) { FLOOR } else { floor },
            None => rssi >= if fits == Some(true) { floor } else { NEAR },
        };
        if ok {
            if fits == Some(false) {
                *self = Follow::default();
            }
            self.src.push(Source { addr, at: t, rssi: rssi as f32 });
        }
        ok
    }

    fn hear(&mut self, addr: u64, rssi: i16, ad: &Advert, in_use: bool, t: f64) -> Vec<Step> {
        if !self.ours(addr, rssi, ad, in_use, t) {
            return vec![];
        }
        let before = self.view();
        let single = ad.speaks == Pair { left: true, right: true };
        let fresh = self.last.is_none_or(|at| t - at > if single { GONE_ONE } else { GONE });
        self.last = Some(t);
        self.colour = ad.colour;
        self.here = true;
        self.case.hear(ad.case, t);
        self.one.hear(ad.one, t);
        let mut out = vec![];

        // the lid, from a bud in the case. A lid that opens is news; a bud that is put back
        // into the open case is not
        if single {
            if fresh {
                self.opened = Some(t);
            }
        } else if let Some(open) = ad.lid {
            let b = &mut self.bud[ad.speaks.right as usize];
            let put_back = b.cased == Some(false) && t - b.at < GONE;
            // it closed and opened again, and we missed the first half
            let moved = b.lids.replace((open, ad.lids)).is_some_and(|(o, n)| o && n != ad.lids) && self.open_at.is_none_or(|at| t - at > AGAIN);
            if !open {
                self.opened = None;
            } else if put_back {
                self.open_at = Some(t);
            } else if fresh || self.lid != Some(true) || moved {
                (self.opened, self.open_at) = (Some(t), Some(t));
            }
            self.lid = Some(open);
        }
        if let Some(at) = self.opened {
            if rssi >= NEAR && rssi != NO_SIGNAL {
                out.push(Step::Near);
                self.opened = None;
            } else if t - at > 8.0 {
                self.opened = None;
            }
        }

        // the buds. What one says about the ear has to be said twice in a row
        let (mut was, mut changed) = (self.worn(), false);
        for (i, (cell, own, known, in_ear, cased)) in [(ad.left, ad.speaks.left, ad.knows.left, ad.worn.left, ad.cased.left), (ad.right, ad.speaks.right, ad.knows.right, ad.worn.right, ad.cased.right)].into_iter().enumerate() {
            let b = &mut self.bud[i];
            if own {
                b.own = Some(t);
            } else if !known || b.own.is_some_and(|at| t - at < OWN) {
                continue;
            }
            b.at = t;
            b.bat.hear(cell, t);
            b.cased = Some(cased);
            if !cased {
                (b.bat.cell.charging, b.lids) = (false, None);
            }
            match b.worn {
                None => {
                    b.worn = Some(in_ear);
                    *(if i == 0 { &mut was.left } else { &mut was.right }) = in_ear;
                }
                Some(w) if w == in_ear => b.said = None,
                Some(_) if b.said == Some(in_ear) => (b.worn, b.said, changed) = (Some(in_ear), None, true),
                Some(_) => b.said = Some(in_ear),
            }
        }
        if self.bud.iter().all(|b| b.cased == Some(false)) {
            // nobody is left to say how the lid is
            self.lid = None;
        }
        if changed {
            out.push(Step::Ear(was, self.worn()));
        }
        if before != self.view() && !out.contains(&Step::Near) {
            out.insert(0, Step::Update);
        }
        out
    }

    /// What can be seen of the pair.
    fn view(&self) -> (Cell, Cell, Cell, Cell, Option<bool>, Pair, Pair) {
        (self.bud[0].bat.cell, self.bud[1].bat.cell, self.case.cell, self.one.cell, self.lid, self.cased(), self.worn())
    }

    /// Time passes without a message.
    fn quiet(&mut self, t: f64) -> Vec<Step> {
        if !self.here || self.last.is_none_or(|at| t - at < GONE) {
            return vec![];
        }
        // the batteries stay as the last word; ears and lid are not known any more
        for b in &mut self.bud {
            *b = Bud { bat: b.bat, ..Default::default() };
            b.bat.cell.charging = false;
        }
        (self.here, self.lid, self.opened) = (false, None, None);
        vec![Step::Gone]
    }

    /// Old numbers are worse than none.
    fn fade(&mut self, t: f64) {
        self.bud.iter_mut().for_each(|b| b.bat.fade(t, 1800.0));
        self.case.fade(t, 7200.0);
        self.one.fade(t, 1800.0);
    }

    /// When `quiet` has something to say next.
    fn due(&self) -> Option<f64> {
        self.last.filter(|_| self.here).map(|at| at + GONE)
    }
}

// ------------------------------------------------------------------ what follows from it
/// Says 20 % and 10 % once each; a charge arms it again.
#[derive(Default)]
struct LowMark(u8);
impl LowMark {
    fn check(&mut self, c: Cell) -> Option<u8> {
        let p = c.pct?;
        if c.charging || p >= 30 {
            self.0 = 0;
            return None;
        }
        let mark = if p <= 10 { 10 } else { 20 };
        if p > 20 || (self.0 != 0 && mark >= self.0) {
            return None;
        }
        self.0 = mark;
        Some(p)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Pause,
    Resume,
}
/// A bud that leaves the ear pauses the music, and it goes on when the bud is back: only what
/// was paused this way, only within ten minutes, only while the sound goes to that pair.
#[derive(Default)]
pub struct EarPause {
    /// when, and how many buds were in the ears until then
    paused: Option<(f64, u8)>,
}
impl EarPause {
    pub fn ear(&mut self, was: Pair, is: Pair, playing: bool, output: bool, t: f64) -> Option<Press> {
        if playing {
            // it plays: whatever was paused has been resumed by hand
            self.paused = None;
        }
        if is.count() < was.count() {
            if !(playing && output) {
                return None;
            }
            self.paused = Some((t, was.count()));
            return Some(Press::Pause);
        }
        let (at, n) = self.paused?;
        if t - at > 600.0 {
            self.paused = None;
        } else if is.count() > was.count() && is.count() >= n {
            self.paused = None;
            return output.then_some(Press::Resume);
        }
        None
    }
    /// The pair was disconnected: what it paused stays paused.
    pub fn forget(&mut self) {
        self.paused = None;
    }
}

/// A pair as the rest of the shell sees it.
#[derive(Clone, Default, PartialEq)]
pub struct Pods {
    /// names the pair for `connect`: the container all its Windows devices share
    pub id: GUID,
    /// as Windows calls it: usually with its owner's name, so never log it
    pub name: String,
    /// Apple's model number, 0 for other brands
    pub model: u16,
    pub shape: Shape,
    pub colour: u8,
    pub left: Cell,
    pub right: Cell,
    pub case: Cell,
    pub one: Cell,
    pub lid: Option<bool>,
    pub worn: Pair,
    /// lying in the case
    pub cased: Pair,
    /// plays sound for this PC (Windows' audio connection, not only Bluetooth)
    pub connected: bool,
    /// heard from in the last seconds
    pub near: bool,
}
impl std::fmt::Debug for Pods {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let c = |c: Cell| format!("{}{}", c.pct.map_or("--".into(), |p| p.to_string()), if c.charging { "+" } else { "" });
        write!(f, "{:04x} {:?} L{} R{} case {} one {} lid {:?} worn {}/{} {}{}", self.model, self.shape, c(self.left), c(self.right), c(self.case), c(self.one), self.lid, self.worn.left as u8, self.worn.right as u8, if self.connected { "connected " } else { "" }, if self.near { "near" } else { "" })
    }
}
impl Pods {
    /// The battery that matters while it is used: the emptier bud outside the case, or the
    /// headset's own.
    pub fn level(&self) -> Option<u8> {
        self.low_cell().pct
    }
    fn low_cell(&self) -> Cell {
        if self.one.pct.is_some() {
            return self.one;
        }
        [self.left, self.right].into_iter().filter(|c| c.pct.is_some() && !c.charging).min_by_key(|c| c.pct).unwrap_or(Cell { pct: None, charging: true })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PodsEvent {
    /// The case was opened close by after an absence (or a headset without a case appeared).
    Near(Pods),
    /// Batteries, lid, ears: something changed.
    Update(Pods),
    /// Nothing heard for a while.
    Gone(GUID),
    /// Sound can go to the pair now. Any brand; `shape` says what it is.
    Connected(Pods),
    Disconnected(Pods),
    /// A click on Connect or Disconnect led nowhere.
    ConnectFailed(Pods),
    /// The pair in use is down to this many percent (at 20 and at 10, once each).
    Low(Pods, u8),
    EarOut(Pods),
    EarIn(Pods),
    /// The media key to press now: see `press`.
    Press(Press),
}

/// What the shell wants to know. With everything off nothing runs at all.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Opts {
    pub card: bool,
    pub ear_pause: bool,
    pub low_battery: bool,
}
impl Opts {
    fn any(&self) -> bool {
        self.card || self.ear_pause || self.low_battery
    }
}

/// Headphones Windows knows: paired, whether they are here or not.
#[derive(Clone, Debug, Default, PartialEq)]
struct Head {
    id: GUID,
    name: String,
    apple: bool,
    product: u16,
    shape: Shape,
    connected: bool,
    /// connected to this PC last at (a FILETIME, only for comparing)
    last: u64,
    battery: Option<u8>,
}
#[derive(Default)]
struct Unit {
    head: Head,
    f: Follow,
    low: LowMark,
    /// Windows dropped it at this time: reported when it stays so
    off: Option<f64>,
}
impl Unit {
    fn pods(&self) -> Pods {
        let h = &self.head;
        let mut p = Pods { id: h.id, name: h.name.clone(), model: if h.apple { h.product } else { 0 }, shape: h.shape, connected: h.connected, ..Default::default() };
        let f = &self.f;
        if f.last.is_some() {
            (p.left, p.right, p.case, p.one, p.lid, p.cased, p.worn) = f.view();
            (p.colour, p.near) = (f.colour, f.here);
        }
        // other brands, and Apple's before the first announcement: what Windows was told
        if p.left.pct.is_none() && p.right.pct.is_none() && p.one.pct.is_none() && h.connected {
            p.one.pct = h.battery;
        }
        p
    }
}

/// How long a connection may take after the click.
const PATIENCE: f64 = 15.0;
/// Changing profile drops the connection for a moment.
const DROPPED: f64 = 1.5;

/// Everything that is decided, without a call to Windows.
#[derive(Default)]
struct Core {
    o: Opts,
    units: Vec<Unit>,
    /// the first look only tells how things are
    looked: bool,
    asked: Option<(GUID, bool, f64)>,
    /// connected by a click: the sound should go there
    make_default: Option<GUID>,
    pause: EarPause,
    /// listening since: what is heard first was there before
    since: f64,
    /// ears of the pair in use, before and after
    ear: Option<(GUID, Pair, Pair)>,
}
/// So long after the start of a scan an open case is no news.
const SETTLE: f64 = 5.0;
impl Core {
    fn heads(&mut self, new: Vec<Head>, t: f64) -> Vec<PodsEvent> {
        let mut out = vec![];
        self.units.retain(|u| new.iter().any(|h| h.id == u.head.id));
        for h in new {
            let i = self.units.iter().position(|u| u.head.id == h.id).unwrap_or_else(|| {
                self.units.push(Unit { head: Head { connected: false, ..h.clone() }, ..Default::default() });
                self.units.len() - 1
            });
            let u = &mut self.units[i];
            let was = u.head.connected;
            let on = h.connected;
            u.head = Head { connected: was, ..h };
            if on {
                u.off = None;
                u.head.connected = true;
                if !was && self.looked {
                    let p = u.pods();
                    if self.asked.is_some_and(|(id, on, _)| on && id == p.id) {
                        (self.asked, self.make_default) = (None, Some(p.id));
                    }
                    out.push(PodsEvent::Connected(p));
                }
            } else if was && u.off.is_none() {
                u.off = Some(t);
            }
        }
        // the pair in use first, then the one used last
        self.units.sort_by(|a, b| (b.head.connected, b.head.last).cmp(&(a.head.connected, a.head.last)));
        self.looked = true;
        out.extend(self.low());
        out
    }

    fn advert(&mut self, addr: u64, rssi: i16, ad: &Advert, t: f64) -> Vec<PodsEvent> {
        // the units are sorted: of two pairs of the same model the one in use answers
        let Some(u) = self.units.iter_mut().find(|u| u.head.apple && u.head.product == ad.model) else { return vec![] };
        let mut steps = u.f.hear(addr, rssi, ad, u.head.connected, t);
        if t - self.since < SETTLE {
            steps.iter_mut().filter(|s| **s == Step::Near).for_each(|s| *s = Step::Update);
        }
        self.steps(ad.model, steps)
    }

    fn steps(&mut self, model: u16, steps: Vec<Step>) -> Vec<PodsEvent> {
        let Some(u) = self.units.iter().find(|u| u.head.apple && u.head.product == model) else { return vec![] };
        let p = u.pods();
        let mut out = vec![];
        for s in steps {
            match s {
                Step::Near if self.o.card => out.push(PodsEvent::Near(p.clone())),
                Step::Near | Step::Update => out.push(PodsEvent::Update(p.clone())),
                Step::Gone => out.push(PodsEvent::Gone(p.id)),
                Step::Ear(was, is) if p.connected => {
                    self.ear = Some((p.id, was, is));
                    match is.count().cmp(&was.count()) {
                        std::cmp::Ordering::Less => out.push(PodsEvent::EarOut(p.clone())),
                        std::cmp::Ordering::Greater => out.push(PodsEvent::EarIn(p.clone())),
                        _ => {}
                    }
                }
                Step::Ear(..) => {}
            }
        }
        out.extend(self.low());
        out
    }

    fn low(&mut self) -> Vec<PodsEvent> {
        let on = self.o.low_battery;
        self.units.iter_mut().filter(|u| on && u.head.connected).filter_map(|u| {
            let p = u.pods();
            u.low.check(p.low_cell()).map(|n| PodsEvent::Low(p, n))
        }).collect()
    }

    /// The connection attempt was turned down.
    fn refused(&mut self, id: GUID) -> Vec<PodsEvent> {
        self.asked = None;
        self.units.iter().find(|u| u.head.id == id).map(|u| PodsEvent::ConnectFailed(u.pods())).into_iter().collect()
    }

    fn tick(&mut self, t: f64) -> Vec<PodsEvent> {
        let mut out = vec![];
        self.units.iter_mut().for_each(|u| u.f.fade(t));
        let quiet: Vec<(u16, Vec<Step>)> = self.units.iter_mut().filter(|u| u.head.apple).map(|u| (u.head.product, u.f.quiet(t))).filter(|q| !q.1.is_empty()).collect();
        for (m, s) in quiet {
            out.extend(self.steps(m, s));
        }
        for u in &mut self.units {
            if u.off.is_some_and(|at| t - at >= DROPPED) {
                u.off = None;
                u.head.connected = false;
                u.low = LowMark::default();
                self.pause.forget();
                if self.asked.is_some_and(|(id, on, _)| !on && id == u.head.id) {
                    self.asked = None;
                }
                out.push(PodsEvent::Disconnected(u.pods()));
            }
        }
        if let Some((id, _, _)) = self.asked.filter(|a| t >= a.2) {
            out.extend(self.refused(id));
        }
        out
    }

    fn due(&self) -> Option<f64> {
        let quiet = self.units.iter().filter_map(|u| u.f.due());
        let off = self.units.iter().filter_map(|u| u.off.map(|t| t + DROPPED));
        quiet.chain(off).chain(self.asked.map(|a| a.2)).min_by(f64::total_cmp)
    }

    /// Listening costs the radio a little: only when a pair of Apple's is paired, and
    /// without the card only while it plays.
    fn wants_scan(&self) -> bool {
        self.units.iter().any(|u| u.head.apple && model(u.head.product).is_some() && (self.o.card || (self.o.any() && u.head.connected)))
    }
    /// Batteries of other brands come from Windows, which does not say when they change.
    fn wants_battery(&self) -> bool {
        self.o.any() && self.units.iter().any(|u| u.head.connected && !(u.head.apple && u.f.here))
    }
}

/// The pair a bare "connect my headphones" means: the one that spoke last, or else the one
/// used last. To disconnect: the one that is connected.
fn choose<'a>(heads: &'a [Head], on: bool, near: Option<GUID>) -> Option<&'a Head> {
    let mut l: Vec<&Head> = heads.iter().filter(|h| h.shape != Shape::Speaker && h.connected != on).collect();
    l.sort_by_key(|h| std::cmp::Reverse((near == Some(h.id), h.last)));
    l.first().copied()
}

// ------------------------------------------------------------------ Windows: what is paired
const fn key(fmtid: u128, pid: u32) -> DEVPROPKEY {
    DEVPROPKEY { fmtid: GUID::from_u128(fmtid), pid }
}
const BT: u128 = 0x2bd67d8b_8beb_48d5_87e0_6cda3428040a;
const BT_VENDOR: DEVPROPKEY = key(BT, 7);
const BT_PRODUCT: DEVPROPKEY = key(BT, 8);
const BT_CLASS: DEVPROPKEY = key(BT, 10);
const BT_LAST: DEVPROPKEY = key(BT, 11);
const BATTERY: DEVPROPKEY = key(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5, 2);
const PKEY_CONTAINER: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c), pid: 2 };
const PKEY_ENUMERATOR: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 24 };
const APPLE: u16 = 0x004c;

/// A property of a device node, as bytes.
fn prop(node: u32, k: &DEVPROPKEY) -> Option<Vec<u8>> {
    let mut b = [0u8; 512];
    let (mut n, mut ty) = (b.len() as u32, DEVPROPTYPE(0));
    let r = unsafe { CM_Get_DevNode_PropertyW(node, k, &mut ty, Some(b.as_mut_ptr()), &mut n, 0) };
    (r == CR_SUCCESS && n > 0).then(|| b[..(n as usize).min(b.len())].to_vec())
}
fn prop_num(node: u32, k: &DEVPROPKEY) -> Option<u64> {
    let b = prop(node, k)?;
    let mut v = [0u8; 8];
    let n = b.len().min(8);
    v[..n].copy_from_slice(&b[..n]);
    Some(u64::from_le_bytes(v))
}

/// The nodes under one of Windows' Bluetooth enumerators: (id, node). They stay while a
/// device is paired, switched on or not.
fn nodes(enumerator: &str) -> Vec<(String, u32)> {
    let f = WStr::new(enumerator);
    let mut len = 0u32;
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut len, f.pcwstr(), CM_GETIDLIST_FILTER_ENUMERATOR) != CR_SUCCESS || len < 2 {
            return vec![];
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_ID_ListW(f.pcwstr(), &mut buf, CM_GETIDLIST_FILTER_ENUMERATOR) != CR_SUCCESS {
            return vec![];
        }
        buf.split(|&c| c == 0).filter(|s| !s.is_empty()).filter_map(|s| {
            let id = String::from_utf16_lossy(s);
            let mut node = 0u32;
            (CM_Locate_DevNodeW(&mut node, WStr::new(&id).pcwstr(), CM_LOCATE_DEVNODE_PHANTOM) == CR_SUCCESS).then_some((id, node))
        }).collect()
    }
}

/// An audio device of a pair.
struct End {
    dev: IMMDevice,
    owner: GUID,
    active: bool,
    /// the telephone quality of a call, not music
    calls: bool,
    output: bool,
}
fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
fn owner(dev: &IMMDevice) -> Result<GUID> {
    unsafe { PropVariantToGUID(&dev.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_CONTAINER)?) }
}
/// The Bluetooth ones among the audio devices, connected or not.
fn ends(en: &IMMDeviceEnumerator) -> Vec<End> {
    let mut out = vec![];
    unsafe {
        for (flow, output) in [(eRender, true), (eCapture, false)] {
            let Ok(col) = en.EnumAudioEndpoints(flow, DEVICE_STATE(DEVICE_STATEMASK_ALL)) else { continue };
            for i in 0..col.GetCount().unwrap_or(0) {
                let Ok(dev) = col.Item(i) else { continue };
                let _ = (|| -> Result<()> {
                    let ps = dev.OpenPropertyStore(STGM_READ)?;
                    let by = ps.GetValue(&PKEY_ENUMERATOR)?.to_string().to_uppercase();
                    if by.starts_with("BTH") {
                        out.push(End { owner: PropVariantToGUID(&ps.GetValue(&PKEY_CONTAINER)?)?, active: dev.GetState()? == DEVICE_STATE_ACTIVE, calls: by.starts_with("BTHHF"), output, dev: dev.clone() });
                    }
                    Ok(())
                })();
            }
        }
    }
    out
}

/// The headphones paired with this PC. Read from the device tree and Core Audio: no radio,
/// no Bluetooth request, a few milliseconds.
fn paired(ends: &[End]) -> Vec<Head> {
    let mut out: Vec<Head> = vec![];
    let mut batteries: Vec<(GUID, u8)> = vec![];
    for list in ["BTHENUM", "BTHLE"] {
        for (id, node) in nodes(list) {
            let Some(c) = prop(node, &DEVPKEY_Device_ContainerId).filter(|b| b.len() == 16) else { continue };
            let c = unsafe { std::ptr::read_unaligned(c.as_ptr() as *const GUID) };
            // the battery is written on the node of one of the services
            if let Some(b) = prop_num(node, &BATTERY) {
                batteries.push((c, b.min(100) as u8));
            }
            if !id.to_uppercase().contains("\\DEV_") || out.iter().any(|h| h.id == c) || !ends.iter().any(|e| e.owner == c && e.output) {
                continue;
            }
            // class of device: bits 8 to 12 say audio (4), bits 2 to 7 which kind
            let class = prop_num(node, &BT_CLASS).unwrap_or(0);
            if class != 0 && class >> 8 & 0x1f != 4 {
                continue;
            }
            let name = prop(node, &DEVPKEY_Device_FriendlyName).map(|b| from_wide(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())).unwrap_or_default();
            let apple = prop_num(node, &BT_VENDOR) == Some(APPLE as u64);
            let product = prop_num(node, &BT_PRODUCT).unwrap_or(0) as u16;
            let shape = model(product).filter(|_| apple).map_or_else(|| shape_of(&name, (class >> 2 & 0x3f) as u8), |m| m.shape);
            out.push(Head { id: c, name, apple, product, shape, connected: ends.iter().any(|e| e.owner == c && e.output && e.active), last: prop_num(node, &BT_LAST).unwrap_or(0), battery: None });
        }
    }
    for h in &mut out {
        h.battery = batteries.iter().find(|b| b.0 == h.id).map(|b| b.1);
    }
    out
}
fn look() -> Vec<Head> {
    enumerator().map(|en| paired(&ends(&en))).unwrap_or_default()
}

/// Is this pair where the sound goes?
fn is_output(id: GUID) -> bool {
    unsafe { enumerator().and_then(|en| owner(&en.GetDefaultAudioEndpoint(eRender, eConsole)?)).is_ok_and(|o| o == id) }
}

// ------------------------------------------------------------------ connecting
/// The driver behind an audio device: the filter its connector leads to.
fn filter(en: &IMMDeviceEnumerator, dev: &IMMDevice) -> Result<IKsControl> {
    unsafe {
        let topo: IDeviceTopology = dev.Activate(CLSCTX_ALL, None)?;
        let part: IPart = topo.GetConnector(0)?.GetConnectedTo()?.cast()?;
        let id = from_pwstr(part.GetTopologyObject()?.GetDeviceId()?);
        en.GetDevice(WStr::new(&id).pcwstr())?.Activate(CLSCTX_ALL, None)
    }
}
fn bt_property(k: &IKsControl, id: KSPROPERTY_BTAUDIO, flags: u32) -> Result<u32> {
    let p = KSIDENTIFIER { Anonymous: KSIDENTIFIER_0 { Anonymous: KSIDENTIFIER_0_0 { Set: KSPROPSETID_BtAudio, Id: id.0 as u32, Flags: flags } } };
    let (mut got, mut n) = (0u32, 0u32);
    unsafe {
        if flags & KSPROPERTY_TYPE_BASICSUPPORT != 0 {
            k.KsProperty(&p, size_of::<KSIDENTIFIER>() as u32, &mut got as *mut u32 as _, 4, &mut n)?;
        } else {
            k.KsProperty(&p, size_of::<KSIDENTIFIER>() as u32, std::ptr::null_mut(), 0, &mut n)?;
        }
    }
    Ok(got)
}
/// Asks the audio driver of the pair to connect or disconnect. No rights needed. Yes means
/// that the driver tries: whether it worked shows in the state of the audio device.
fn ask(id: GUID, on: bool) -> bool {
    let Ok(en) = enumerator() else { return false };
    let what = if on { KSPROPERTY_ONESHOT_RECONNECT } else { KSPROPERTY_ONESHOT_DISCONNECT };
    let mut ok = false;
    for e in ends(&en).iter().filter(|e| e.owner == id && e.active != on) {
        match filter(&en, &e.dev).and_then(|k| bt_property(&k, what, KSPROPERTY_TYPE_GET)) {
            Ok(_) => ok = true,
            Err(e) => crate::util::log_once(&format!("[pods] {} refused: {:08x}", if on { "connect" } else { "disconnect" }, e.code().0)),
        }
    }
    ok
}
/// The pair a click connected becomes the output, like on the Mac.
fn make_default(id: GUID) {
    if is_output(id) {
        return;
    }
    let Ok(en) = enumerator() else { return };
    let l = ends(&en);
    if let Some(e) = l.iter().filter(|e| e.owner == id && e.output && e.active).min_by_key(|e| e.calls) {
        unsafe {
            crate::sys::audio::set_default(&e.dev.GetId().map(|p| from_pwstr(p)).unwrap_or_default());
        }
    }
}

static LAST: Mutex<Option<GUID>> = Mutex::new(None);
/// Connects or disconnects the headphones: the pair whose case was opened last, or the one
/// used last. Returns at once; what became of it arrives as an event.
pub fn connect(on: bool) {
    let near = *LAST.lock().unwrap();
    let _ = std::thread::Builder::new().name("pods-link".into()).stack_size(256 * 1024).spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        if let Some(h) = choose(&look(), on, near) {
            ask(h.id, on);
        }
    });
}

// ------------------------------------------------------------------ what plays
/// The program whose playback an ear pauses, for going on with the same one.
static PAUSED: Mutex<String> = Mutex::new(String::new());
fn session(pick: impl Fn(&str, bool) -> bool) -> Option<(windows::Media::Control::GlobalSystemMediaTransportControlsSession, String)> {
    use windows::Media::Control::*;
    let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok()?.join().ok()?;
    let first = mgr.GetCurrentSession().ok();
    first.into_iter().chain(mgr.GetSessions().ok()?).find_map(|s| {
        let app = s.SourceAppUserModelId().ok()?.to_string();
        let on = s.GetPlaybackInfo().ok()?.PlaybackStatus().ok()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        pick(&app, on).then_some((s, app))
    })
}
/// Pause or go on, exactly that and never a toggle. Slow: not on the UI thread.
pub fn press(p: Press) {
    match p {
        Press::Pause => {
            if let Some((s, app)) = session(|_, on| on) {
                *PAUSED.lock().unwrap() = app;
                let _ = s.TryPauseAsync().and_then(|a| a.join());
            }
        }
        Press::Resume => {
            let app = std::mem::take(&mut *PAUSED.lock().unwrap());
            if let Some((s, _)) = session(|a, on| a == app && !on) {
                let _ = s.TryPlayAsync().and_then(|a| a.join());
            }
        }
    }
}

// ------------------------------------------------------------------ the thread
enum Msg {
    Advert(u64, i16, Advert),
    /// the scan ended by itself: Bluetooth is off or missing
    Stopped,
    Radio,
    /// an audio device came, went or changed its state
    Audio,
    Sleep,
    Wake,
    Set(Opts),
    Connect(GUID, bool),
    Asked(GUID, bool),
    Quit,
}

/// A passive scan for the pairing message.
struct Scan {
    w: BluetoothLEAdvertisementWatcher,
    got: i64,
    end: i64,
}
fn bytes(b: &windows::Storage::Streams::IBuffer) -> Result<Vec<u8>> {
    let n = b.Length()? as usize;
    let p = unsafe { b.cast::<windows::Win32::System::WinRT::IBufferByteAccess>()?.Buffer()? };
    Ok(if n == 0 || p.is_null() { vec![] } else { unsafe { std::slice::from_raw_parts(p, n) }.to_vec() })
}
impl Scan {
    /// `only`: a kind of section and the first bytes it must have. Windows compares them, so
    /// this process wakes for nothing else. `got` is called with the address, the signal, the
    /// company and its data.
    fn start(only: Option<(u8, &[u8])>, got: impl Fn(u64, i16, u16, &[u8]) + Send + 'static, end: impl Fn() + Send + 'static) -> Result<Scan> {
        let w = BluetoothLEAdvertisementWatcher::new()?;
        // passive: only listens, asks nobody anything
        w.SetScanningMode(BluetoothLEScanningMode::Passive)?;
        if let Some((kind, head)) = only {
            let dw = windows::Storage::Streams::DataWriter::new()?;
            dw.WriteBytes(head)?;
            let f = BluetoothLEAdvertisementFilter::new()?;
            f.BytePatterns()?.Append(&BluetoothLEAdvertisementBytePattern::Create(kind, 0, &dw.DetachBuffer()?)?)?;
            w.SetAdvertisementFilter(&f)?;
        }
        let got = w.Received(&TypedEventHandler::new(move |_, a: Ref<BluetoothLEAdvertisementReceivedEventArgs>| {
            let a = a.ok()?;
            for m in a.Advertisement()?.ManufacturerData()? {
                got(a.BluetoothAddress()?, a.RawSignalStrengthInDBm()?, m.CompanyId()?, &bytes(&m.Data()?)?);
            }
            Ok(())
        }))?;
        let end = w.Stopped(&TypedEventHandler::new(move |_, _| {
            end();
            Ok(())
        }))?;
        let s = Scan { w, got, end };
        s.w.Start()?;
        Ok(s)
    }
}
impl Drop for Scan {
    fn drop(&mut self) {
        let _ = self.w.RemoveReceived(self.got);
        let _ = self.w.RemoveStopped(self.end);
        let _ = self.w.Stop();
    }
}

#[implement(IMMNotificationClient)]
struct Listener(Sender<Msg>);
impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        let _ = self.0.send(Msg::Audio);
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        let _ = self.0.send(Msg::Audio);
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        let _ = self.0.send(Msg::Audio);
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}
struct AudioWatch(IMMDeviceEnumerator, IMMNotificationClient);
impl AudioWatch {
    fn new(tx: &Sender<Msg>) -> Result<AudioWatch> {
        let en = enumerator()?;
        let l: IMMNotificationClient = Listener(tx.clone()).into();
        unsafe { en.RegisterEndpointNotificationCallback(&l)? };
        Ok(AudioWatch(en, l))
    }
}
impl Drop for AudioWatch {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.UnregisterEndpointNotificationCallback(&self.1);
        }
    }
}

struct RadioWatch(Radio, i64);
impl RadioWatch {
    fn new(tx: &Sender<Msg>) -> Option<RadioWatch> {
        let r = Radio::GetRadiosAsync().ok()?.join().ok()?.into_iter().find(|r| r.Kind().is_ok_and(|k| k == RadioKind::Bluetooth))?;
        let tx = tx.clone();
        let c = r.StateChanged(&TypedEventHandler::new(move |_, _| {
            let _ = tx.send(Msg::Radio);
            Ok(())
        })).ok()?;
        Some(RadioWatch(r, c))
    }
}
impl Drop for RadioWatch {
    fn drop(&mut self) {
        let _ = self.0.RemoveStateChanged(self.1);
    }
}

/// Sleep and wake, straight from Windows: no window needed.
struct PowerWatch(isize, *mut Sender<Msg>);
unsafe extern "system" fn power(ctx: *const std::ffi::c_void, what: u32, _: *const std::ffi::c_void) -> u32 {
    let tx = &*(ctx as *const Sender<Msg>);
    match what {
        PBT_APMSUSPEND => drop(tx.send(Msg::Sleep)),
        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => drop(tx.send(Msg::Wake)),
        _ => {}
    }
    0
}
impl PowerWatch {
    fn new(tx: &Sender<Msg>) -> Option<PowerWatch> {
        let ctx = Box::into_raw(Box::new(tx.clone()));
        let p = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(power), Context: ctx as _ };
        let mut h: *mut std::ffi::c_void = std::ptr::null_mut();
        let r = unsafe { PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK, HANDLE(&p as *const _ as _), &mut h) };
        if r != ERROR_SUCCESS {
            unsafe { drop(Box::from_raw(ctx)) };
            return None;
        }
        Some(PowerWatch(h as isize, ctx))
    }
}
impl Drop for PowerWatch {
    fn drop(&mut self) {
        unsafe {
            // waits for a callback that is running; only then the sender may go
            if PowerUnregisterSuspendResumeNotification(HPOWERNOTIFY(self.0)) == ERROR_SUCCESS {
                drop(Box::from_raw(self.1));
            }
        }
    }
}

struct Out {
    hwnd: isize,
    msg: u32,
    queue: Mutex<Vec<PodsEvent>>,
    pods: Mutex<Vec<Pods>>,
}
impl Out {
    fn send(&self, ev: Vec<PodsEvent>) {
        if ev.is_empty() {
            return;
        }
        let first = {
            let mut q = self.queue.lock().unwrap();
            let first = q.is_empty();
            q.extend(ev);
            // nobody is listening: keep the newest
            let n = q.len();
            q.drain(..n.saturating_sub(64));
            first
        };
        if first && self.hwnd != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), self.msg, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// The headphones of this PC. Dropping it stops everything.
pub struct Airpods {
    tx: Sender<Msg>,
    out: Arc<Out>,
}
impl Airpods {
    /// `msg` is posted to `notify` when there is something to read with `events`.
    pub fn start(notify: HWND, msg: u32, o: Opts) -> Airpods {
        let (tx, rx) = channel();
        let out = Arc::new(Out { hwnd: notify.0 as isize, msg, queue: Mutex::new(vec![]), pods: Mutex::new(vec![]) });
        let (tx2, out2) = (tx.clone(), out.clone());
        let _ = std::thread::Builder::new().name("pods".into()).stack_size(512 * 1024).spawn(move || run(rx, tx2, out2, o));
        Airpods { tx, out }
    }
    /// The settings changed.
    pub fn set(&self, o: Opts) {
        let _ = self.tx.send(Msg::Set(o));
    }
    /// What happened since the last call.
    pub fn events(&self) -> Vec<PodsEvent> {
        std::mem::take(&mut self.out.queue.lock().unwrap())
    }
    /// Every paired pair as it is now: the one in use first, then by last use.
    pub fn pods(&self) -> Vec<Pods> {
        self.out.pods.lock().unwrap().clone()
    }
    /// Connects or disconnects one pair (`Pods::id`). Answers with Connected, Disconnected or
    /// ConnectFailed.
    pub fn connect(&self, id: GUID, on: bool) {
        let _ = self.tx.send(Msg::Connect(id, on));
    }
}
impl Drop for Airpods {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Quit);
    }
}

/// The section of a message that belongs to the maker: company number (Apple's), then the
/// pairing message with its length and the mark of a pair in use.
const MAKER: u8 = 0xff;
const PAIRING: [u8; 5] = [0x4c, 0, 0x07, 0x19, 0x01];

fn run(rx: Receiver<Msg>, tx: Sender<Msg>, out: Arc<Out>, o: Opts) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut core = Core { o, ..Default::default() };
    // held for as long as they are wanted; dropping one takes it back from Windows
    let (mut audio, mut radio, mut scan, mut _power) = (None, None, None, None);
    let (mut asleep, mut fails) = (false, 0usize);
    // when to look at the paired devices, to try the scan again, to read other batteries
    let (mut look_at, mut scan_at, mut batt_at) = (Some(0.0), 0.0f64, None);
    loop {
        let t = now();
        let on = core.o.any();
        if !on {
            (audio, radio, scan, _power) = (None, None, None, None);
            look_at = None;
        } else if audio.is_none() {
            audio = AudioWatch::new(&tx).ok();
            _power = PowerWatch::new(&tx);
            look_at = Some(t);
        }
        if on && !asleep && core.wants_scan() {
            if scan.is_none() && t >= scan_at {
                if radio.is_none() || fails > 0 {
                    // a new adapter is a new radio
                    radio = RadioWatch::new(&tx);
                }
                let (a, b) = (tx.clone(), tx.clone());
                scan = Scan::start(Some((MAKER, &PAIRING)), move |addr, rssi, company, d| {
                    if let Some(ad) = parse(d).filter(|_| company == APPLE) {
                        let _ = a.send(Msg::Advert(addr, rssi, ad));
                    }
                }, move || {
                    let _ = b.send(Msg::Stopped);
                }).ok();
                if scan.is_none() {
                    let _ = tx.send(Msg::Stopped);
                }
                (scan_at, core.since) = (f64::INFINITY, t);
            }
        } else {
            scan = None;
            scan_at = t;
        }
        if on && look_at.is_some_and(|at| t >= at) {
            look_at = None;
            let ev = core.heads(look(), t);
            batt_at = core.wants_battery().then_some(t + if ev.iter().any(|e| matches!(e, PodsEvent::Connected(_))) { 4.0 } else { 120.0 });
            out.send(ev);
            if let Some(id) = core.make_default.take() {
                make_default(id);
            }
            continue;
        }
        *out.pods.lock().unwrap() = core.units.iter().map(|u| u.pods()).collect();
        // asleep until something is due
        let next = [look_at, scan_at.is_finite().then_some(scan_at).filter(|_| on && !asleep && core.wants_scan()), batt_at.filter(|_| on), core.due()].into_iter().flatten().fold(f64::INFINITY, f64::min);
        let msg = if next.is_finite() {
            match rx.recv_timeout(Duration::from_secs_f64((next - now()).clamp(0.0, 3600.0) + 0.005)) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            }
        };
        let t = now();
        let mut ev = vec![];
        match msg {
            Some(Msg::Advert(addr, rssi, ad)) => {
                fails = 0;
                ev = core.advert(addr, rssi, &ad, t);
                if let Some(PodsEvent::Near(p)) = ev.iter().find(|e| matches!(e, PodsEvent::Near(_))) {
                    *LAST.lock().unwrap() = Some(p.id);
                }
                if let Some((id, was, is)) = core.ear.take().filter(|_| core.o.ear_pause) {
                    // asked only now: these take a few milliseconds
                    let (playing, output) = (session(|_, on| on).is_some(), is_output(id));
                    ev.extend(core.pause.ear(was, is, playing, output, t).map(PodsEvent::Press));
                }
            }
            Some(Msg::Stopped) => {
                scan = None;
                scan_at = t + [5.0, 15.0, 30.0, 60.0][fails.min(3)];
                fails += 1;
            }
            Some(Msg::Radio) => {
                scan = None;
                (scan_at, fails) = (t + 1.0, 0);
            }
            // several arrive for one change
            Some(Msg::Audio) => look_at = Some(t + 0.3),
            Some(Msg::Sleep) => (asleep, scan) = (true, None),
            Some(Msg::Wake) => {
                asleep = false;
                (scan_at, fails, look_at) = (t + 2.0, 0, Some(t + 2.0));
            }
            Some(Msg::Set(o)) => {
                if !core.o.any() {
                    core = Core::default();
                }
                core.o = o;
            }
            Some(Msg::Connect(id, on)) => {
                core.asked = Some((id, on, t + PATIENCE));
                let tx = tx.clone();
                // the driver may take its time
                let _ = std::thread::Builder::new().name("pods-link".into()).stack_size(256 * 1024).spawn(move || {
                    unsafe {
                        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    }
                    let _ = tx.send(Msg::Asked(id, ask(id, on)));
                });
            }
            Some(Msg::Asked(id, ok)) => {
                if !ok && core.asked.is_some_and(|a| a.0 == id) {
                    ev = core.refused(id);
                }
            }
            Some(Msg::Quit) => return,
            None => {
                if batt_at.is_some_and(|at| t >= at) {
                    batt_at = None;
                    look_at = Some(t);
                }
            }
        }
        ev.extend(core.tick(t));
        out.send(ev);
    }
}

// ------------------------------------------------------------------ tests from the command line
/// `--airpods-scan <seconds>`: listens and says what kind of messages are in the air.
/// `--airpods-probe`: finds the paired headphones and asks their driver what it can do.
/// Neither prints a name or an address, neither changes anything.
pub fn cli(args: &[String]) -> bool {
    if let Some(i) = args.iter().position(|a| a == "--airpods-scan") {
        scan_test(args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(10.0f64).clamp(1.0, 60.0));
        return true;
    }
    if args.iter().any(|a| a == "--airpods-probe") {
        probe();
        return true;
    }
    false
}

fn scan_test(secs: f64) {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    let _ = (|| -> Result<()> {
        let a = windows::Devices::Bluetooth::BluetoothAdapter::GetDefaultAsync()?.join()?;
        println!("radio on: {:?}; low energy {}, can listen {}, filters in the radio {}", crate::sys::info::bluetooth(), a.IsLowEnergySupported()?, a.IsCentralRoleSupported()?, a.IsAdvertisementOffloadSupported()?);
        let show = |n: &str, p: Result<BluetoothLEAdvertisementScanParameters>| match p {
            Ok(p) => println!("  {n}: listens {:.1} ms of every {:.1} ms", p.ScanWindow().unwrap_or(0) as f32 * 0.625, p.ScanInterval().unwrap_or(0) as f32 * 0.625),
            Err(e) => println!("  {n}: {:08x}", e.code().0),
        };
        show("a new watcher", BluetoothLEAdvertisementWatcher::new()?.ScanParameters());
        show("beside other radio traffic", BluetoothLEAdvertisementScanParameters::CoexistenceOptimized());
        show("low latency", BluetoothLEAdvertisementScanParameters::LowLatency());
        // the same few seconds with both: is anything missed?
        for low in [false, true] {
            let n = Arc::new(AtomicU32::new(0));
            let (n2, w) = (n.clone(), BluetoothLEAdvertisementWatcher::new()?);
            w.SetScanningMode(BluetoothLEScanningMode::Passive)?;
            if low {
                w.SetScanParameters(&BluetoothLEAdvertisementScanParameters::LowLatency()?)?;
            }
            w.Received(&TypedEventHandler::new(move |_, _: Ref<BluetoothLEAdvertisementReceivedEventArgs>| {
                n2.fetch_add(1, Relaxed);
                Ok(())
            }))?;
            w.Start()?;
            std::thread::sleep(Duration::from_secs_f64((secs / 4.0).max(1.0)));
            w.Stop()?;
            println!("  {}: {} messages in {:.1} s", if low { "low latency" } else { "as it comes" }, n.load(Relaxed), (secs / 4.0).max(1.0));
        }
        Ok(())
    })();
    let secs = secs / 2.0;
    let (tx, rx) = channel::<Option<(u64, i16, u16, Vec<u8>)>>();
    let end = tx.clone();
    let t0 = now();
    // everything in the air, and next to it the scan the app uses: they must agree
    let all = Scan::start(None, move |a, r, c, d| {
        let _ = tx.send(Some((a, r, c, d.to_vec())));
    }, move || {
        let _ = end.send(None);
    });
    static FILTERED: AtomicU32 = AtomicU32::new(0);
    let ours = Scan::start(Some((MAKER, &PAIRING)), |_, _, _, _| {
        FILTERED.fetch_add(1, Relaxed);
    }, || {});
    let (all, ours) = match (all, ours) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return println!("no scan: {:08x} {}", e.code().0, e.message()),
    };
    // Does the filter mean what we think? Take the first section heard from anybody (never a
    // name), filter for its first bytes, and see whether the filtered scan hears it as well.
    static HEARD: AtomicU32 = AtomicU32::new(0);
    static SAME: AtomicU32 = AtomicU32::new(0);
    type Section = (u8, Vec<u8>);
    let first: Arc<Mutex<Option<Section>>> = Arc::default();
    let f2 = first.clone();
    let more = all.w.Received(&TypedEventHandler::new(move |_, a: Ref<BluetoothLEAdvertisementReceivedEventArgs>| {
        HEARD.fetch_add(1, Relaxed);
        for s in a.ok()?.Advertisement()?.DataSections()? {
            let (k, d) = (s.DataType()?, bytes(&s.Data()?)?);
            let mut f = f2.lock().unwrap();
            match f.as_ref() {
                Some((k0, d0)) if *k0 == k && d.starts_with(d0) => {
                    SAME.fetch_add(1, Relaxed);
                }
                None if !matches!(k, 8 | 9) && d.len() > 1 => *f = Some((k, d[..d.len().min(4)].to_vec())),
                _ => {}
            }
        }
        Ok(())
    }));
    static PATTERN: AtomicU32 = AtomicU32::new(0);
    let mut check = None;
    let mut kinds = std::collections::BTreeMap::<u8, u32>::new();
    let mut companies = std::collections::BTreeMap::<u16, u32>::new();
    let mut pods: Vec<(u64, Advert, u32, i32, i16)> = vec![];
    // what each speaker said, without the encrypted part: who, status bytes, first at, count
    let mut said: Vec<(usize, Vec<u8>, f64, f64, u32)> = vec![];
    let (mut n, mut pairing) = (0, 0);
    while now() - t0 < secs {
        if check.is_none() {
            if let Some((k, d)) = first.lock().unwrap().clone() {
                SAME.store(0, Relaxed);
                println!("filter check: section type {k:02x}, its first {} bytes, after {:.1} s", d.len(), now() - t0);
                let w = Scan::start(Some((k, &d)), |_, _, _, _| {}, || {});
                if let Ok(w) = &w {
                    let _ = w.w.Received(&TypedEventHandler::new(|_, _: Ref<BluetoothLEAdvertisementReceivedEventArgs>| {
                        PATTERN.fetch_add(1, Relaxed);
                        Ok(())
                    }));
                }
                check = w.ok();
            }
        }
        match rx.recv_timeout(Duration::from_secs_f64((secs - (now() - t0)).clamp(0.001, 0.2))) {
            Ok(Some((a, r, c, d))) => {
                n += 1;
                *companies.entry(c).or_default() += 1;
                if c != APPLE {
                    continue;
                }
                *kinds.entry(d.first().copied().unwrap_or(0)).or_default() += 1;
                pairing += d.starts_with(&PAIRING[2..]) as u32;
                if let Some(ad) = parse(&d) {
                    match pods.iter_mut().find(|p| p.0 == a) {
                        Some(p) => (p.1, p.2, p.3, p.4) = (ad, p.2 + 1, p.3 + r as i32, p.4.max(r)),
                        None => pods.push((a, ad, 1, r as i32, r)),
                    }
                    let who = pods.iter().position(|p| p.0 == a).unwrap_or(0) + 1;
                    let (b, t) = (d[3..11].to_vec(), now() - t0);
                    match said.iter_mut().rev().find(|s| s.0 == who) {
                        Some(s) if s.1 == b => (s.3, s.4) = (t, s.4 + 1),
                        _ => said.push((who, b, t, t, 1)),
                    }
                }
            }
            Ok(None) => {
                println!("the scan stopped by itself: Bluetooth is off or missing");
                break;
            }
            Err(_) => {}
        }
    }
    if let Ok(more) = more {
        let _ = all.w.RemoveReceived(more);
    }
    println!("filter check: {} such sections heard since, {} through the filter", SAME.load(Relaxed), PATTERN.load(Relaxed));
    println!("{:.1} s, scan status {:?} (1 = running), {} messages, {n} with manufacturer data, by company: {companies:04x?}", now() - t0, all.w.Status().map(|s| s.0), HEARD.load(Relaxed));
    drop((all, ours, check));
    println!("Apple's, by type: {kinds:02x?}; pairing messages: {pairing}, through the filter: {}, understood: {} from {} addresses", FILTERED.load(Relaxed), pods.iter().map(|p| p.2).sum::<u32>(), pods.len());
    let mine: Vec<u16> = look().iter().filter(|h| h.apple).map(|h| h.product).collect();
    for (_, ad, n, sum, max) in &pods {
        println!("  {n} x, {} dBm on average, {max} at best, paired model: {}, {ad:?}", sum / *n as i32, mine.contains(&ad.model));
    }
    for (who, b, first, last, n) in &said {
        println!("  speaker {who}, {first:.1} to {last:.1} s, {n} x: {}", b.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" "));
    }
}

fn probe() {
    let t = now();
    let Ok(en) = enumerator() else { return println!("no audio service") };
    let l = ends(&en);
    let heads = paired(&l);
    println!("{} Bluetooth audio devices, {} pairs of headphones, read in {:.1} ms", l.len(), heads.len(), (now() - t) * 1000.0);
    for (i, h) in heads.iter().enumerate() {
        println!("pair {}: apple {} product {:04x} {:?} connected {} battery {:?} default output {}", i + 1, h.apple, h.product, h.shape, h.connected, h.battery, is_output(h.id));
        for e in l.iter().filter(|e| e.owner == h.id) {
            let t = now();
            let r = filter(&en, &e.dev);
            let ask = |id| match &r {
                Ok(k) => match bt_property(k, id, KSPROPERTY_TYPE_BASICSUPPORT) {
                    Ok(f) => format!("supported (flags {f:x})"),
                    Err(e) => format!("no ({:08x})", e.code().0),
                },
                Err(e) => format!("no driver ({:08x})", e.code().0),
            };
            println!("  {} {}: connect {}, disconnect {} ({:.1} ms)", if e.output { "output" } else { "microphone" }, if e.calls { "for calls" } else { "for music" }, ask(KSPROPERTY_ONESHOT_RECONNECT), ask(KSPROPERTY_ONESHOT_DISCONNECT), (now() - t) * 1000.0);
        }
    }
    println!("connect would take pair {:?}, disconnect {:?}", choose(&heads, true, None).and_then(|c| heads.iter().position(|h| h == c)).map(|i| i + 1), choose(&heads, false, None).and_then(|c| heads.iter().position(|h| h == c)).map(|i| i + 1));
    println!("plays now: {}", session(|_, on| on).is_some());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sample: the bytes after "07 19 01", the encrypted rest filled with zeros.
    fn ad(hex: &str) -> Advert {
        parse(&raw(hex)).expect(hex)
    }
    fn raw(hex: &str) -> Vec<u8> {
        let mut d = vec![0x07, 0x19, 0x01];
        d.extend(hex.split(' ').map(|h| u8::from_str_radix(h, 16).unwrap()));
        d.resize(27, 0);
        d
    }
    fn pc(pct: u8) -> Cell {
        Cell { pct: (pct != 255).then_some(pct), charging: false }
    }
    fn ch(pct: u8) -> Cell {
        Cell { pct: Some(pct), charging: true }
    }
    const NONE: Pair = Pair { left: false, right: false };
    const BOTH: Pair = Pair { left: true, right: true };
    const L: Pair = Pair { left: true, right: false };
    const R: Pair = Pair { left: false, right: true };

    #[test]
    fn published_samples() {
        // (message, left, right, case, in the ears, in the case, lid open)
        let list: [(&str, Cell, Cell, Cell, Pair, Pair, Option<bool>); 23] = [
            // AirPods Pro: both in the open case, both charging
            ("0E 20 54 AA B5 31 00 00", ch(100), ch(100), pc(50), NONE, BOTH, Some(true)),
            ("0E 20 00 F3 8F 02 00 04", pc(255), pc(30), pc(255), NONE, NONE, None),
            ("0E 20 2B 66 8F 01 00 05", pc(60), pc(60), pc(255), BOTH, NONE, None),
            ("0E 20 0B 66 8F 01 00 05", pc(60), pc(60), pc(255), BOTH, NONE, None),
            ("0E 20 03 66 8F 01 00 05", pc(60), pc(60), pc(255), R, NONE, None),
            ("0E 20 01 66 8F 01 00 05", pc(60), pc(60), pc(255), NONE, NONE, None),
            ("0E 20 09 66 8F 01 00 05", pc(60), pc(60), pc(255), L, NONE, None),
            // the same moment told by the bud in the case and by the bud in the ear
            ("0E 20 53 66 96 53 00 05", pc(60), ch(60), pc(60), L, R, Some(true)),
            ("0E 20 33 66 A6 02 00 05", pc(60), ch(60), pc(60), L, R, None),
            ("0E 20 2B 76 8F 02 00 05", pc(60), pc(70), pc(255), BOTH, NONE, None),
            ("0E 20 0B F9 8F 03 00 05", pc(255), pc(90), pc(255), BOTH, NONE, None),
            ("0E 20 51 9A 98 33 00 04", pc(90), ch(100), pc(80), NONE, R, Some(true)),
            // just taken out: both say 9, "the speaking bud charges", which cannot be
            ("0E 20 0B 98 94 52 00 05", pc(90), pc(80), pc(40), BOTH, NONE, None),
            ("0E 20 2B 89 94 52 00 05", pc(90), pc(80), pc(40), BOTH, NONE, None),
            // AirPods Pro 3 and AirPods 5
            ("27 20 0B 99 8F 11 00 04", pc(90), pc(90), pc(255), BOTH, NONE, None),
            ("27 20 53 AA 98 32 00 05", pc(100), ch(100), pc(80), L, R, Some(true)),
            ("36 20 75 99 F9 51 00 04", ch(90), ch(90), ch(90), NONE, BOTH, Some(true)),
            ("36 20 15 99 F9 59 00 04", ch(90), ch(90), ch(90), NONE, BOTH, Some(false)),
            ("36 20 14 99 F9 58 00 00", ch(90), ch(90), ch(90), NONE, BOTH, Some(false)),
            // Beats Fit Pro, Powerbeats Pro, the first AirPods
            ("12 20 20 FA 8F 01 11 24", pc(100), pc(255), pc(255), NONE, NONE, None),
            ("12 20 04 FA 92 54 11 24", pc(255), ch(100), pc(20), NONE, BOTH, Some(true)),
            ("0B 20 21 AA 8F 02 44 24", pc(100), pc(100), pc(255), NONE, NONE, None),
            ("02 20 55 AA 56 31 00 00", pc(100), ch(100), ch(60), NONE, BOTH, Some(true)),
        ];
        for (hex, left, right, case, worn, cased, lid) in list {
            let a = ad(hex);
            assert_eq!((a.left, a.right, a.case), (left, right, case), "{hex}");
            assert_eq!((a.worn, a.cased, a.lid), (worn, cased, lid), "{hex}");
        }
    }

    #[test]
    fn charging_side() {
        // who charges, and that the same bud is the one in the case
        for (hex, side) in [("0E 20 51 89 94 52 00 00", R), ("0E 20 31 98 A4 01 00 00", R), ("0E 20 71 98 94 52 00 05", L), ("0E 20 11 89 A4 04 00 04", L)] {
            let a = ad(hex);
            assert_eq!(Pair { left: a.left.charging, right: a.right.charging }, side, "{hex}");
            assert_eq!(a.cased, side, "{hex}");
        }
        let a = ad("0E 20 55 88 B4 59 00 05");
        assert!(a.left.charging && a.right.charging && !a.case.charging);
        let a = ad("0E 20 00 F8 8F 03 00 05");
        assert!(!a.left.charging && !a.right.charging);
    }

    #[test]
    fn headsets() {
        let a = ad("0A 20 02 05 80 04 0F 44");
        assert_eq!((a.one, a.worn, a.left, a.case), (pc(50), NONE, Cell::default(), Cell::default()));
        let a = ad("0A 20 23 07 80 03 03 65");
        assert_eq!((a.one, a.worn, a.colour), (pc(70), BOTH, 3));
        assert_eq!(ad("0A 20 03 07 80 03 03 65").worn, NONE);
        // the third AirPods Max has bit 5 set all the time and a sensor in each cup
        assert_eq!(ad("2D 20 23 07 80 03 03 05").worn, BOTH);
        assert_eq!(ad("2D 20 21 07 80 03 03 05").worn, NONE);
        // Beats without a wear sensor never say "worn"
        assert_eq!(ad("09 20 23 07 80 03 03 05").worn, NONE);
    }

    #[test]
    fn broken_input() {
        let good = raw("0E 20 54 AA B5 31 00 00");
        assert!(parse(&good).is_some());
        // every cut, every wrong length
        for n in 0..good.len() {
            assert_eq!(parse(&good[..n]), None, "{n} bytes");
        }
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[7]), None);
        assert_eq!(parse(&[7, 255, 1]), None);
        // a copy sends 19 bytes, a pair that waits for pairing starts with 0
        let mut copy = good.clone();
        copy[1] = 0x13;
        assert_eq!(parse(&copy), None);
        let mut waiting = good.clone();
        waiting[2] = 0;
        assert_eq!(parse(&waiting), None);
        // behind another message in the same section
        let mut two = vec![0x10, 0x05, 1, 2, 3, 4, 5];
        two.extend(&good);
        assert_eq!(parse(&two), parse(&good));
        // noise never panics
        let mut r = crate::util::Rng::seeded(7);
        for _ in 0..20000 {
            let n = r.pick(40);
            let d: Vec<u8> = (0..n).map(|_| r.next_u64() as u8).collect();
            let _ = parse(&d);
            let mut d = good.clone();
            let i = r.pick(d.len());
            d[i] = r.next_u64() as u8;
            if let Some(a) = parse(&d) {
                assert!([a.left, a.right, a.case, a.one].iter().all(|c| c.pct.is_none_or(|p| p <= 100)));
            }
        }
    }

    #[test]
    fn models() {
        assert_eq!(model(0x200e).map(|m| (m.name, m.shape)), Some(("AirPods Pro", Shape::Tips)));
        assert!(model(0x200a).unwrap().one && !model(0x2014).unwrap().one);
        for (i, a) in MODELS.iter().enumerate() {
            assert!(MODELS[..i].iter().all(|b| b.id != a.id), "{:04x} twice", a.id);
        }
        assert_eq!(shape_of("Redmi Buds 6 Active", 1), Shape::Buds);
        assert_eq!(shape_of("WH-1000XM5", 1), Shape::Headphones);
        assert_eq!(shape_of("JBL Flip 6", 5), Shape::Speaker);
        assert_eq!(shape_of("Something", 6), Shape::Buds);
    }

    /// Recorded next to this PC (AirPods Pro): the left bud leaves the ear and goes into the
    /// case, where the right one is. Neither knows the other's battery, and the right one
    /// knows nothing at all about the left one until both lie in the case.
    #[test]
    fn a_real_evening() {
        let mut f = Follow::default();
        let near = |s: &[Step]| s.contains(&Step::Near);
        let (l, r) = (0x11, 0x22);
        // the right one speaks from the closed case, the left one from the ear, in turns
        let shut = ad("0E 20 40 FA 99 38 00 00");
        assert_eq!((shut.right, shut.case, shut.lid, shut.cased, shut.knows), (ch(100), pc(90), Some(false), R, R));
        let ear = ad("0E 20 22 F9 8F 02 00 04");
        assert_eq!((ear.left, ear.right, ear.case, ear.worn, ear.knows, ear.lid), (pc(90), pc(255), pc(255), L, L, None));
        let mut ears = 0;
        for i in 0..20 {
            let t = i as f64 * 0.7;
            let s = if i % 3 == 0 { f.hear(l, -67, &ear, true, t) } else { f.hear(r, -64, &shut, true, t) };
            assert!(!near(&s), "{i}: nothing was opened");
            ears += s.iter().filter(|s| matches!(s, Step::Ear(..))).count();
            assert!(i < 2 || s.is_empty(), "{i}: {s:?}, but nothing is new");
        }
        assert_eq!(ears, 0, "the bud in the case does not take the other one out of the ear");
        assert_eq!(f.view(), (pc(90), ch(100), pc(90), Cell::default(), Some(false), R, L));
        // out of the ear: believed the second time
        let out = ad("0E 20 20 F9 8F 02 00 04");
        assert!(f.hear(l, -65, &out, true, 15.4).is_empty());
        assert_eq!(f.hear(l, -64, &out, true, 16.0), vec![Step::Update, Step::Ear(L, NONE)]);
        // the case is open and both are in it, as the right one says first...
        let s = f.hear(r, -62, &ad("0E 20 04 FA 99 31 00 00"), true, 17.6);
        assert_eq!(s, vec![Step::Near]);
        // ...and the left one after it
        assert_eq!(f.hear(l, -65, &ad("0E 20 24 F9 9F 42 00 04"), true, 18.4), vec![Step::Update]);
        assert_eq!(f.view(), (ch(90), ch(100), pc(90), Cell::default(), Some(true), BOTH, NONE));
    }

    #[test]
    fn a_missed_closing() {
        let mut f = Follow::default();
        let near = |s: Vec<Step>| s.contains(&Step::Near);
        let (open1, open3) = (ad("0E 20 54 AA B5 31 00 00"), ad("0E 20 54 AA B5 33 00 00"));
        assert!(near(f.hear(1, -50, &open1, false, 0.0)));
        // the other bud counts for itself, and tells of the same opening
        let other = ad("0E 20 74 AA B5 45 00 00");
        assert!(!near(f.hear(2, -50, &other, false, 1.0)) && !near(f.hear(2, -50, &ad("0E 20 74 AA B5 47 00 00"), false, 9.0)));
        assert!(!near(f.hear(1, -50, &open1, false, 30.0)));
        assert!(near(f.hear(1, -50, &open3, false, 31.0)), "closed and opened again unheard");
        assert!(!near(f.hear(2, -50, &ad("0E 20 74 AA B5 41 00 00"), false, 32.0)), "the same opening again");
    }

    const OPEN: &str = "0E 20 54 AA B5 31 00 00";
    const CLOSED: &str = "0E 20 54 AA B5 39 00 00";
    const WORN: &str = "0E 20 2B AA 8F 01 00 05";
    const LEFT_OUT: &str = "0E 20 03 AA 8F 01 00 05";

    #[test]
    fn near_once_per_opening() {
        let mut f = Follow::default();
        let near = |s: Vec<Step>| s.contains(&Step::Near);
        assert!(near(f.hear(1, -50, &ad(OPEN), false, 0.0)));
        for i in 1..50 {
            assert!(!near(f.hear(1 + i % 2, -50, &ad(OPEN), false, i as f64 * 0.3)), "still open");
        }
        // shut and opened again
        assert!(!near(f.hear(1, -50, &ad(CLOSED), false, 16.0)));
        assert!(near(f.hear(1, -50, &ad(OPEN), false, 17.0)));
        // quiet for a while in the open case: no news either
        assert_eq!(f.due(), Some(17.0 + GONE));
        assert!(f.quiet(20.0).is_empty());
        assert!(!near(f.hear(1, -50, &ad(OPEN), false, 45.0)));
        // taken out, worn, and put back into the open case: no news
        assert!(!near(f.hear(1, -50, &ad(WORN), false, 48.0)));
        assert_eq!(f.lid, None, "both are out: nobody knows");
        assert!(!near(f.hear(1, -50, &ad("0E 20 53 AA 95 33 00 05"), false, 49.0)));
        assert!(!near(f.hear(1, -50, &ad(OPEN), false, 50.0)));
        // gone, and back in a pocket that opens far away: only close by counts
        assert_eq!(f.quiet(100.0), vec![Step::Gone]);
        assert_eq!((f.due(), f.lid, f.worn()), (None, None, NONE));
        assert!(!near(f.hear(3, -80, &ad(OPEN), false, 110.0)));
        assert!(near(f.hear(3, -55, &ad(OPEN), false, 113.0)));
        // opened far away and carried here half a minute later: too late
        f.hear(3, -80, &ad(CLOSED), false, 120.0);
        assert!(!near(f.hear(3, -80, &ad(OPEN), false, 121.0)));
        assert!(!near(f.hear(3, -80, &ad(OPEN), false, 131.0)));
        assert!(!near(f.hear(3, -50, &ad(OPEN), false, 132.0)));
        // a headset has no lid: it is news when it was away for real
        let mut f = Follow::default();
        let max = ad("0A 20 02 05 80 04 0F 44");
        assert!(near(f.hear(1, -50, &max, false, 0.0)) && !near(f.hear(1, -50, &max, false, 1.0)));
        f.quiet(60.0);
        assert!(!near(f.hear(1, -50, &max, false, 100.0)), "it only lay still");
        assert!(near(f.hear(1, -50, &max, false, 500.0)));
    }

    #[test]
    fn other_peoples_pairs() {
        let mut f = Follow::default();
        // far away: not even followed
        assert!(f.hear(9, -85, &ad(OPEN), false, 0.0).is_empty() && !f.here);
        assert!(f.hear(9, NO_SIGNAL, &ad(OPEN), false, 0.1).is_empty());
        f.hear(1, -50, &ad(WORN), false, 1.0);
        // the same model with other batteries, stronger, while ours still speaks
        let other = ad("0E 20 2B 33 8F 01 00 05");
        assert!(f.hear(2, -40, &other, false, 2.0).is_empty());
        assert_eq!(f.bud[0].bat.cell.pct, Some(100));
        // our own other bud, and ours after its address changed, one step emptier
        assert!(f.ours(3, -58, &ad(WORN), false, 3.0));
        assert!(f.ours(4, -58, &ad("0E 20 2B A9 8F 01 00 05"), false, 4.0));
        // a known address is believed even when it gets weak
        assert!(f.ours(4, -95, &ad(WORN), false, 5.0));
        // ours has been quiet for a while, a much stronger other pair takes over...
        assert!(!f.ours(2, -60, &other, false, 20.0), "not much stronger");
        assert!(f.ours(2, -30, &other, false, 21.0));
        assert_eq!(f.bud[0].bat.cell.pct, None, "nothing of the old pair is left");
        // ...but never over a pair that plays for this PC
        let mut f = Follow::default();
        f.hear(1, -50, &ad(WORN), true, 1.0);
        assert!(!f.ours(2, -30, &other, true, 30.0));
        assert!(f.ours(5, -88, &ad(WORN), true, 31.0), "its owner went to the kitchen");
        // another colour is another pair
        assert!(!f.ours(6, -40, &ad("0E 20 2B AA 8F 01 01 05"), true, 32.0));
        // ours again after hours of silence, with other batteries: believed from close by,
        // and from the whole flat while it is in use
        assert!(!f.ours(7, -85, &other, true, 700.0) && f.ours(7, -80, &other, true, 701.0));
        assert!(f.ours(8, -90, &ad(WORN), true, 9000.0));
        let mut f = Follow::default();
        f.hear(1, -50, &ad(WORN), false, 1.0);
        assert!(!f.ours(7, -80, &other, false, 700.0) && f.ours(7, -70, &other, false, 701.0));
        assert!(!f.ours(8, -80, &ad(WORN), false, 9000.0) && f.ours(8, -70, &ad(WORN), false, 9001.0));
        // charged for ten minutes in between: still the same story, also from further away
        let mut f = Follow::default();
        f.hear(1, -50, &other, false, 1.0);
        assert!(f.ours(8, -80, &ad("0E 20 2B 55 8F 01 00 05"), false, 640.0));
    }

    #[test]
    fn says_what_a_pair_can_do() {
        let of = |model: u16, name: &str| about(&Pods { model, name: name.into(), ..Default::default() });
        let pro = of(0x200e, "someone's AirPods");
        assert_eq!((pro.model, pro.cancels, pro.voices, pro.adapts), ("AirPods Pro, 1st generation", Some(true), Some(true), false));
        assert!(pro.switch.contains("stem") && of(0x2014, "").adapts);
        assert_eq!((of(0x2013, "").cancels, of(0x2013, "").voices, of(0x2013, "").switch), (Some(false), Some(false), ""));
        assert!(of(0x202d, "").switch.contains("button") && of(0x202d, "").model.ends_with("2nd generation"));
        // headphones that only play: nothing to switch; not known: nothing is said
        assert_eq!((of(0x2009, "").cancels, of(0x2009, "").voices), (Some(true), Some(false)));
        assert_eq!(of(0x2038, "").cancels, None);
        assert_eq!(of(0, "Redmi Buds 6 Active").cancels, Some(false));
        assert_eq!(of(0, "WH-1000XM5").voices, Some(true));
        assert_eq!(of(0, "Something else"), About::default());
        for m in &MODELS {
            assert!(!m.full.is_empty() && m.full.len() < 44, "{}", m.full);
        }
    }

    #[test]
    fn batteries_are_kept() {
        let mut f = Follow::default();
        f.hear(1, -50, &ad(OPEN), false, 0.0);
        assert_eq!((f.case.cell, f.bud[0].bat.cell), (pc(50), ch(100)));
        // out of the case nobody knows its battery: the last word stands, and the buds lose
        // their bolts
        assert!(f.hear(1, -50, &ad(WORN), false, 5.0).contains(&Step::Update));
        assert_eq!((f.case.cell, f.bud[0].bat.cell), (pc(50), pc(100)));
        // the left one fell silent: its last word stands, for half an hour
        let r = ad("0E 20 00 FA 8F 02 00 04");
        f.hear(1, -50, &r, false, 10.0);
        f.fade(1500.0);
        assert_eq!(f.bud[0].bat.cell, pc(100));
        f.hear(1, -50, &r, false, 1800.0);
        f.fade(1810.0);
        assert_eq!((f.bud[0].bat.cell, f.bud[1].bat.cell, f.case.cell), (Cell::default(), pc(100), pc(50)));
        // nothing new: nothing said
        assert!(f.hear(1, -50, &r, false, 1811.0).is_empty());
    }

    #[test]
    fn ears_need_two_messages() {
        let mut f = Follow::default();
        f.hear(1, -50, &ad(WORN), true, 0.0);
        // the right bud says that the left one is out
        assert!(f.hear(2, -50, &ad(LEFT_OUT), true, 4.0).is_empty(), "one message is not enough");
        assert!(f.hear(1, -50, &ad(WORN), true, 4.1).is_empty(), "the left one says it is not");
        assert!(f.hear(2, -50, &ad(LEFT_OUT), true, 4.2).is_empty(), "and it should know");
        assert!(f.hear(2, -50, &ad(LEFT_OUT), true, 4.3).is_empty());
        // the left one fell silent: now the right one's word counts, said twice
        assert!(f.hear(2, -50, &ad(LEFT_OUT), true, 7.0).is_empty());
        assert_eq!(f.hear(2, -50, &ad(LEFT_OUT), true, 7.1), vec![Step::Update, Step::Ear(BOTH, R)]);
        assert!(f.hear(2, -50, &ad(LEFT_OUT), true, 7.2).is_empty());
        // back in, by its own words
        f.hear(1, -50, &ad(WORN), true, 8.0);
        assert_eq!(f.hear(1, -50, &ad(WORN), true, 8.1), vec![Step::Update, Step::Ear(R, BOTH)]);
    }

    #[test]
    fn low_battery_once_each() {
        let mut l = LowMark::default();
        let say: Vec<Option<u8>> = [50, 30, 20, 20, 20, 10, 10, 20, 10, 0].iter().map(|&p| l.check(pc(p))).collect();
        assert_eq!(say, vec![None, None, Some(20), None, None, Some(10), None, None, None, None]);
        assert_eq!(l.check(ch(10)), None);
        assert_eq!(l.check(pc(20)), Some(20), "after a charge it speaks again");
        // found almost empty: only the lower mark
        let mut l = LowMark::default();
        assert_eq!((l.check(pc(10)), l.check(pc(20)), l.check(pc(10))), (Some(10), None, None));
        // other brands count in single percents
        let mut l = LowMark::default();
        assert_eq!((l.check(pc(21)), l.check(pc(19)), l.check(pc(18)), l.check(pc(9))), (None, Some(19), None, Some(9)));
        assert_eq!(l.check(pc(255)), None);
    }

    #[test]
    fn ear_pause() {
        let mut e = EarPause::default();
        // out: pause; back: go on
        assert_eq!(e.ear(BOTH, R, true, true, 0.0), Some(Press::Pause));
        assert_eq!(e.ear(R, BOTH, false, true, 5.0), Some(Press::Resume));
        // only once
        assert_eq!(e.ear(R, BOTH, false, true, 6.0), None);
        // both out: goes on when both are back
        assert_eq!(e.ear(BOTH, R, true, true, 10.0), Some(Press::Pause));
        assert_eq!(e.ear(R, NONE, false, true, 11.0), None);
        assert_eq!(e.ear(NONE, L, false, true, 12.0), None);
        assert_eq!(e.ear(L, BOTH, false, true, 13.0), Some(Press::Resume));
        // listening with one bud
        assert_eq!(e.ear(L, NONE, true, true, 20.0), Some(Press::Pause));
        assert_eq!(e.ear(NONE, L, false, true, 21.0), Some(Press::Resume));
        // nothing played, or the sound goes elsewhere: leave it alone
        assert_eq!(e.ear(BOTH, R, false, true, 30.0), None);
        assert_eq!(e.ear(R, BOTH, false, true, 31.0), None);
        assert_eq!(e.ear(BOTH, R, true, false, 32.0), None);
        assert_eq!(e.ear(R, BOTH, true, false, 33.0), None);
        // resumed by hand in between
        assert_eq!(e.ear(BOTH, R, true, true, 40.0), Some(Press::Pause));
        assert_eq!(e.ear(R, BOTH, true, true, 45.0), None);
        // too late
        assert_eq!(e.ear(BOTH, R, true, true, 50.0), Some(Press::Pause));
        assert_eq!(e.ear(R, BOTH, false, true, 651.0), None);
        assert_eq!(e.ear(BOTH, R, true, true, 700.0), Some(Press::Pause));
        // disconnected, or another output now
        e.forget();
        assert_eq!(e.ear(R, BOTH, false, true, 701.0), None);
        assert_eq!(e.ear(BOTH, R, true, true, 710.0), Some(Press::Pause));
        assert_eq!(e.ear(R, BOTH, false, false, 711.0), None);
    }

    fn head(n: u128, apple: bool, product: u16, connected: bool, last: u64) -> Head {
        Head { id: GUID::from_u128(n), name: format!("Test {n}"), apple, product, shape: Shape::Tips, connected, last, battery: None }
    }
    fn core(o: Opts, h: Vec<Head>) -> Core {
        let mut c = Core { o, since: -100.0, ..Default::default() };
        assert!(c.heads(h, 0.0).is_empty(), "the first look tells nothing");
        c
    }
    const ALL: Opts = Opts { card: true, ear_pause: true, low_battery: true };
    fn names(v: &[PodsEvent]) -> Vec<String> {
        v.iter().map(|e| format!("{e:?}").split('(').next().unwrap().to_string()).collect()
    }

    #[test]
    fn only_paired_models() {
        let mut c = core(ALL, vec![head(1, false, 0x000a, false, 1), head(2, true, 0x200e, false, 2)]);
        assert!(c.wants_scan());
        // somebody's AirPods Max next to the PC
        assert!(c.advert(5, -40, &ad("0A 20 23 07 80 03 03 65"), 1.0).is_empty());
        let ev = c.advert(1, -50, &ad(OPEN), 2.0);
        assert_eq!(names(&ev), ["Near"]);
        let PodsEvent::Near(p) = &ev[0] else { unreachable!() };
        assert_eq!((p.left, p.case, p.lid, p.near, p.connected, p.model), (ch(100), pc(50), Some(true), true, false, 0x200e));
        // it stood open before the shell started to listen
        let mut c = Core { since: 1.0, ..core(ALL, vec![head(2, true, 0x200e, false, 2)]) };
        assert_eq!(names(&c.advert(1, -50, &ad(OPEN), 2.0)), ["Update"]);
        assert!(!names(&c.advert(1, -50, &ad(OPEN), 9.0)).contains(&"Near".into()));
        // the card is off: nobody has to know, and without a connected pair nobody listens
        let mut c = core(Opts { card: false, ..ALL }, vec![head(2, true, 0x200e, false, 2)]);
        assert!(!c.wants_scan());
        assert_eq!(names(&c.advert(1, -50, &ad(OPEN), 2.0)), ["Update"]);
        c.heads(vec![head(2, true, 0x200e, true, 2)], 3.0);
        assert!(c.wants_scan());
        // no pair of Apple's at all
        assert!(!core(ALL, vec![head(1, false, 0x200e, true, 1)]).wants_scan());
        assert!(!core(Opts::default(), vec![head(2, true, 0x200e, true, 2)]).wants_scan());
    }

    #[test]
    fn connections() {
        let mut c = core(ALL, vec![head(1, false, 10, false, 5), head(2, true, 0x200e, false, 9)]);
        assert_eq!(c.units[0].head.id, GUID::from_u128(2), "the one used last comes first");
        assert_eq!(names(&c.heads(vec![head(1, false, 10, true, 5), head(2, true, 0x200e, false, 9)], 1.0)), ["Connected"]);
        assert_eq!(c.units[0].head.id, GUID::from_u128(1), "the one in use comes first");
        // a profile change drops it for a moment: not worth a word
        assert!(c.heads(vec![head(1, false, 10, false, 5), head(2, true, 0x200e, false, 9)], 2.0).is_empty());
        assert_eq!(c.due(), Some(3.5));
        assert!(c.tick(3.0).is_empty());
        assert!(c.heads(vec![head(1, false, 10, true, 5), head(2, true, 0x200e, false, 9)], 3.2).is_empty());
        assert!(c.tick(5.0).is_empty() && c.due().is_none());
        // really gone
        c.heads(vec![head(1, false, 10, false, 5), head(2, true, 0x200e, false, 9)], 6.0);
        assert_eq!(names(&c.tick(7.6)), ["Disconnected"]);
        // unpaired: forgotten
        c.heads(vec![head(2, true, 0x200e, false, 9)], 8.0);
        assert_eq!(c.units.len(), 1);
        // a click, and the pair comes up: the sound goes there
        let id = GUID::from_u128(2);
        c.asked = Some((id, true, 10.0 + PATIENCE));
        assert_eq!(names(&c.heads(vec![head(2, true, 0x200e, true, 9)], 12.0)), ["Connected"]);
        assert_eq!((c.make_default.take(), c.asked), (Some(id), None));
        // a click that leads nowhere
        c.asked = Some((id, false, 30.0));
        assert_eq!(c.due(), Some(30.0));
        assert_eq!(names(&c.tick(30.0)), ["ConnectFailed"]);
        assert!(c.tick(31.0).is_empty());
        assert_eq!(names(&c.refused(id)), ["ConnectFailed"]);
    }

    #[test]
    fn low_and_ears_only_in_use() {
        let twenty = "0E 20 2B 22 8F 01 00 05";
        let mut c = core(ALL, vec![head(2, true, 0x200e, false, 9)]);
        assert_eq!(names(&c.advert(1, -50, &ad(twenty), 1.0)), ["Update"]);
        for i in 0..4 {
            assert!(!names(&c.advert(1, -50, &ad("0E 20 03 22 8F 01 00 05"), 2.0 + i as f64)).iter().any(|n| n.starts_with("Ear")), "not connected to this PC");
        }
        let ev = c.heads(vec![head(2, true, 0x200e, true, 9)], 8.0);
        assert_eq!(names(&ev), ["Connected", "Low"]);
        assert!(matches!(ev[1], PodsEvent::Low(_, 20)));
        c.advert(1, -50, &ad(twenty), 9.0);
        assert_eq!(names(&c.advert(1, -50, &ad(twenty), 9.1)), ["Update", "EarIn"]);
        // ten percent; the bud that charges in the case does not count
        assert_eq!(names(&c.advert(1, -50, &ad("0E 20 2B 12 8F 01 00 05"), 10.0)), ["Update", "Low"]);
        // another brand: the number comes from Windows
        let mut h = head(1, false, 10, true, 5);
        h.battery = Some(15);
        let mut c = core(ALL, vec![head(1, false, 10, false, 5)]);
        assert_eq!(names(&c.heads(vec![h.clone()], 1.0)), ["Connected", "Low"]);
        assert!(c.wants_battery());
        h.battery = Some(80);
        assert!(c.heads(vec![h], 2.0).is_empty());
        assert_eq!(c.units[0].pods().level(), Some(80));
    }

    #[test]
    fn which_pair_to_connect() {
        let l = [head(1, false, 10, false, 5), head(2, true, 0x200e, false, 9), head(3, false, 11, true, 20), Head { shape: Shape::Speaker, ..head(4, false, 12, false, 99) }];
        let id = |h: Option<&Head>| h.map(|h| h.id.to_u128());
        assert_eq!(id(choose(&l, true, None)), Some(2), "used last, not connected, no speaker");
        assert_eq!(id(choose(&l, true, Some(GUID::from_u128(1)))), Some(1), "its case was just opened");
        assert_eq!(id(choose(&l, false, None)), Some(3));
        assert_eq!(id(choose(&l[..2], false, None)), None);
    }

    #[test]
    fn names_stay_out_of_the_log() {
        let p = Pods { name: "Somebody's AirPods".into(), ..Default::default() };
        assert!(!format!("{p:?} {:?}", PodsEvent::Near(p.clone())).contains("Somebody"));
    }

    /// The thread itself: starts, answers, stops, with every option off as well.
    #[test]
    fn thread_starts_and_stops() {
        let a = Airpods::start(HWND::default(), 0, Opts::default());
        let weak = Arc::downgrade(&a.out);
        std::thread::sleep(Duration::from_millis(150));
        assert!(a.events().is_empty());
        drop(a);
        for _ in 0..100 {
            if weak.strong_count() == 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the thread is still there");
    }
}
