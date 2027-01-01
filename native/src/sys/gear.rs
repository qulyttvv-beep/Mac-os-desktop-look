// Everything else with a battery: game controllers, headsets on an adapter of their own, mice
// and keyboards. Windows knows the level of most Bluetooth devices (`info::device_batteries`);
// what it does not know is read here, from the reports the devices send anyway.
//
// Nothing is ever sent to a device. A PlayStation controller on Bluetooth is not even asked for
// a feature report: that would switch it to its full mode, and older games would lose it.

use super::airpods::{Cell, Pods, Shape};
use super::info;
use std::sync::{Mutex, OnceLock};
use windows::core::{w, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    Headphones,
    Controller,
    Mouse,
    Keyboard,
    Phone,
    #[default]
    Other,
}
impl Kind {
    /// its picture among the glyphs
    pub fn glyph(self) -> &'static str {
        match self {
            Kind::Headphones => "headphones",
            Kind::Controller => "game",
            Kind::Mouse => "mouse",
            Kind::Keyboard => "keyboard",
            Kind::Phone => "phone",
            Kind::Other => "bluetooth",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gear {
    pub name: String,
    pub kind: Kind,
    /// percent, when it is known
    pub pct: Option<u8>,
    /// what an Xbox controller says instead of a percentage: "Full", "Medium", "Low", "Empty"
    pub step: Option<&'static str>,
    pub charging: bool,
    /// the second line: the parts of a pair of buds, or why there is no percentage
    pub more: String,
}
impl Gear {
    /// What stands at the end of its row.
    pub fn level(&self) -> String {
        match (self.pct, self.step) {
            (Some(p), _) => format!("{p}%"),
            (None, Some(s)) => s.into(),
            _ => String::new(),
        }
    }
    pub fn low(&self) -> bool {
        !self.charging && (self.pct.is_some_and(|p| p <= 20) || matches!(self.step, Some("Low" | "Empty")))
    }
}

// ------------------------------------------------------------------ what it is
/// From the name Windows has for it.
pub fn kind_of(name: &str) -> Kind {
    let n = name.to_lowercase();
    let has = |l: &[&str]| l.iter().any(|w| n.contains(w));
    if has(&["controller", "gamepad", "dualsense", "dualshock", "xbox", "joy-con", "8bitdo", "joystick"]) {
        Kind::Controller
    } else if has(&["keyboard", "keys", "tipkovnica", "k380", "keychron"]) {
        Kind::Keyboard
    } else if has(&["mouse", "miš", "mx master", "mx anywhere", "trackball", "trackpad"]) {
        Kind::Mouse
    } else if has(&["pods", "bud", "head", "earphone", "beats", "wh-", "wf-", "jbl", "soundcore", "speaker", "airdots", "freeclip", "pulse"]) {
        Kind::Headphones
    } else if has(&["phone", "galaxy", "pixel", "redmi note", "poco"]) {
        Kind::Phone
    } else {
        Kind::Other
    }
}

// ------------------------------------------------------------------ the reports
/// Percent and "on the cable", from a DualSense's input report. By cable it is report 1, over
/// Bluetooth report 31h; the short report 1 over Bluetooth says nothing about the battery.
fn dualsense(r: &[u8], usb: bool) -> Option<(u8, bool)> {
    let s = match *r.first()? {
        0x31 if !usb => *r.get(54)?,
        0x01 if usb => *r.get(53)?,
        _ => return None,
    };
    let pct = ((s & 15) * 10 + 5).min(100);
    match s >> 4 {
        0 => Some((pct, false)),
        1 => Some((pct, true)),
        2 => Some((100, true)),
        _ => None, // too hot, too cold, or a fault
    }
}
/// The same from a DualShock 4: report 1 by cable, 11h over Bluetooth.
fn dualshock(r: &[u8], usb: bool) -> Option<(u8, bool)> {
    let s = match *r.first()? {
        0x11..=0x19 if !usb => *r.get(32)?,
        0x01 if usb => *r.get(30)?,
        _ => return None,
    };
    match (s & 0x10 != 0, s & 15) {
        (false, n) => Some(((n * 10 + 5).min(100), false)),
        (true, n @ 0..=9) => Some((n * 10 + 5, true)),
        (true, 10 | 11) => Some((100, true)),
        _ => None,
    }
}
/// A device's own scale to percent.
fn scaled(v: i64, min: i64, max: i64) -> Option<u8> {
    (max > min && (min..=max).contains(&v)).then(|| (((v - min) * 100 + (max - min) / 2) / (max - min)) as u8)
}

// ------------------------------------------------------------------ the devices
struct Hid {
    h: HANDLE,
    vid: u16,
    pid: u16,
    page: u16,
    usage: u16,
    input: usize,
    feature: usize,
    data: PHIDP_PREPARSED_DATA,
}
unsafe impl Send for Hid {}
impl Drop for Hid {
    fn drop(&mut self) {
        unsafe {
            if self.data.0 != 0 {
                let _ = HidD_FreePreparsedData(self.data);
            }
            let _ = CloseHandle(self.h);
        }
    }
}
impl Hid {
    fn open(path: &[u16], read: bool) -> Option<Hid> {
        unsafe {
            let access = if read { GENERIC_READ.0 } else { 0 };
            let flags = if read { FILE_FLAG_OVERLAPPED } else { FILE_ATTRIBUTE_NORMAL };
            let h = CreateFileW(PCWSTR(path.as_ptr()), access, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, flags, None).ok()?;
            let mut d = Hid { h, vid: 0, pid: 0, page: 0, usage: 0, input: 0, feature: 0, data: PHIDP_PREPARSED_DATA::default() };
            let mut a = HIDD_ATTRIBUTES { Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32, ..Default::default() };
            let mut c = HIDP_CAPS::default();
            if !HidD_GetAttributes(h, &mut a) || !HidD_GetPreparsedData(h, &mut d.data) || HidP_GetCaps(d.data, &mut c) != HIDP_STATUS_SUCCESS {
                return None;
            }
            (d.vid, d.pid, d.page, d.usage) = (a.VendorID, a.ProductID, c.UsagePage, c.Usage);
            (d.input, d.feature) = (c.InputReportByteLength as usize, c.FeatureReportByteLength as usize);
            Some(d)
        }
    }
    /// The next input report, if one comes within `ms`.
    fn next(&self, ms: u32) -> Option<Vec<u8>> {
        let mut b = vec![0u8; self.input];
        let mut o = OVERLAPPED::default();
        let mut n = 0u32;
        unsafe {
            if let Err(e) = ReadFile(self.h, Some(&mut b), None, Some(&mut o)) {
                if e.code() != ERROR_IO_PENDING.to_hresult() {
                    return None;
                }
            }
            if GetOverlappedResultEx(self.h, &o, &mut n, ms, false).is_err() {
                // the buffer must outlive the request
                let _ = CancelIoEx(self.h, Some(&o));
                let _ = GetOverlappedResult(self.h, &o, &mut n, true);
                return None;
            }
        }
        b.truncate(n as usize);
        (!b.is_empty()).then_some(b)
    }
    fn product(&self) -> String {
        let mut b = [0u16; 127];
        unsafe {
            if !HidD_GetProductString(self.h, b.as_mut_ptr() as *mut _, std::mem::size_of_val(&b) as u32) {
                return String::new();
            }
        }
        crate::util::from_wide(&b).trim().to_string()
    }
    /// The level a device declares in the standard way (HID "battery strength", or the charge
    /// of the battery page). It is only asked for when the device says that it has it.
    fn battery(&self) -> Option<u8> {
        for (ty, len) in [(HidP_Input, self.input), (HidP_Feature, self.feature)] {
            let mut n = 64u16;
            let mut v = vec![HIDP_VALUE_CAPS::default(); n as usize];
            if len == 0 || unsafe { HidP_GetValueCaps(ty, v.as_mut_ptr(), &mut n, self.data) } != HIDP_STATUS_SUCCESS {
                continue;
            }
            for c in &v[..n as usize] {
                let (lo, hi) = unsafe { if c.IsRange { (c.Anonymous.Range.UsageMin, c.Anonymous.Range.UsageMax) } else { (c.Anonymous.NotRange.Usage, c.Anonymous.NotRange.Usage) } };
                let Some(u) = [(0x06u16, 0x20u16), (0x85, 0x65), (0x85, 0x64)].iter().find(|u| u.0 == c.UsagePage && (lo..=hi).contains(&u.1)).map(|u| u.1) else { continue };
                let mut r = vec![0u8; len];
                r[0] = c.ReportID;
                let mut x = 0u32;
                unsafe {
                    let ok = if ty == HidP_Input { HidD_GetInputReport(self.h, r.as_mut_ptr() as *mut _, len as u32) } else { HidD_GetFeature(self.h, r.as_mut_ptr() as *mut _, len as u32) };
                    if !ok || HidP_GetUsageValue(ty, c.UsagePage, Some(c.LinkCollection), u, &mut x, self.data, &r) != HIDP_STATUS_SUCCESS {
                        continue;
                    }
                }
                // an unsigned scale written as 0 to -1 is 0 to 255
                let max = if c.LogicalMax < c.LogicalMin { (1i64 << c.BitSize.min(32)) - 1 } else { c.LogicalMax as i64 };
                if let Some(p) = scaled(x as i64, c.LogicalMin as i64, max) {
                    return Some(p);
                }
            }
        }
        None
    }
}

/// The paths of all HID devices that are there, each ending in a zero.
fn paths() -> Vec<Vec<u16>> {
    unsafe {
        let mut n = 0u32;
        if CM_Get_Device_Interface_List_SizeW(&mut n, &GUID_DEVINTERFACE_HID, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS || n < 2 {
            return vec![];
        }
        let mut b = vec![0u16; n as usize + 512];
        if CM_Get_Device_Interface_ListW(&GUID_DEVINTERFACE_HID, PCWSTR::null(), &mut b, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
            return vec![];
        }
        b.split(|&c| c == 0).filter(|s| !s.is_empty()).map(|s| s.iter().copied().chain([0]).collect()).collect()
    }
}

/// Sony's controllers by their number: name, and whether they speak like a DualSense.
fn playstation(pid: u16) -> Option<(&'static str, bool)> {
    Some(match pid {
        0x0ce6 => ("DualSense", true),
        0x0df2 => ("DualSense Edge", true),
        0x05c4 | 0x09cc | 0x0ba0 => ("DualShock 4", false),
        _ => return None,
    })
}
const SONY: u16 = 0x054c;
/// Sony's adapter of the PULSE 3D headset.
const PULSE: u16 = 0x0d5e;
pub const PULSE_3D: &str = "PULSE 3D";

fn controller(path: &[u16], pid: u16) -> Option<Gear> {
    let (name, sense) = playstation(pid)?;
    let d = Hid::open(path, true).filter(|d| d.page == 1 && matches!(d.usage, 4 | 5))?;
    // by cable every report has 64 bytes, over Bluetooth the longest one has more
    let usb = d.input == 64;
    let mut heard = false;
    for _ in 0..4 {
        let Some(r) = d.next(150) else { break };
        if pid == 0x0ba0 && r.get(31).is_some_and(|s| s & 4 != 0) {
            return None; // the adapter alone, its controller is off
        }
        heard = true;
        if let Some((pct, charging)) = if sense { dualsense(&r, usb) } else { dualshock(&r, usb) } {
            return Some(Gear { name: name.into(), kind: Kind::Controller, pct: Some(pct), charging, ..Default::default() });
        }
    }
    (heard || !usb).then(|| Gear { name: name.into(), kind: Kind::Controller, more: "Its battery shows by cable, or while Steam runs".into(), ..Default::default() })
}

/// Xbox controllers say one of four steps. XInput is loaded only once there is one.
fn xbox() -> Vec<Gear> {
    use windows::Win32::System::LibraryLoader::*;
    type Ask = unsafe extern "system" fn(u32, u8, *mut [u8; 2]) -> u32;
    static ASK: OnceLock<Option<Ask>> = OnceLock::new();
    let ask = ASK.get_or_init(|| unsafe {
        let m = LoadLibraryExW(w!("xinput1_4.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        GetProcAddress(m, windows::core::s!("XInputGetBatteryInformation")).map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, Ask>(f))
    });
    let Some(ask) = ask else { return vec![] };
    (0..4)
        .filter_map(|i| {
            let mut b = [0u8; 2];
            (unsafe { ask(i, 0, &mut b) } == 0).then_some(b)
        })
        .filter_map(step)
        .map(|s| Gear { name: "Xbox controller".into(), kind: Kind::Controller, step: Some(s), ..Default::default() })
        .collect()
}
/// XInput's battery: type (2 alkaline, 3 rechargeable; 1 is a cable) and level.
fn step(b: [u8; 2]) -> Option<&'static str> {
    matches!(b[0], 2 | 3).then(|| ["Empty", "Low", "Medium", "Full"][b[1].min(3) as usize])
}

// ------------------------------------------------------------------ not described anywhere yet
/// What the PULSE 3D adapter and a 2.4 GHz mouse receiver send on their own pages. Nobody has
/// written down which number is the battery, so what comes is kept in the log (numbers only).
struct Ear {
    path: Vec<u16>,
    d: Hid,
    seen: Vec<Vec<u8>>,
}
static EARS: Mutex<Vec<Ear>> = Mutex::new(vec![]);
const STUDIED: [(u16, u16); 2] = [(SONY, PULSE), (0x1ea7, 0x0169)];
fn study(all: &[(Vec<u16>, String)]) {
    let Ok(mut ears) = EARS.lock() else { return };
    ears.retain(|e| all.iter().any(|p| p.0 == e.path));
    for (path, s) in all {
        if STUDIED.iter().any(|(v, p)| s.contains(&format!("vid_{v:04x}&pid_{p:04x}"))) && !ears.iter().any(|e| &e.path == path) {
            if let Some(d) = Hid::open(path, true).filter(|d| d.page >= 0xff00) {
                ears.push(Ear { path: path.clone(), d, seen: vec![] });
            }
        }
    }
    for e in ears.iter_mut() {
        // Windows keeps the last reports of an open device
        let mut got: Vec<Vec<u8>> = std::iter::from_fn(|| if e.d.input > 0 { e.d.next(0) } else { None }).take(32).collect();
        // the adapter's answers can be read at any time
        if e.d.vid == SONY && e.d.feature > 0 {
            let mut r = vec![0u8; e.d.feature];
            r[0] = if e.d.page == 0xff03 { 0xa1 } else { 0xff };
            if unsafe { HidD_GetFeature(e.d.h, r.as_mut_ptr() as *mut _, r.len() as u32) } {
                got.push(r);
            }
        }
        for mut r in got {
            while r.len() > 2 && r.last() == Some(&0) {
                r.pop();
            }
            if e.seen.len() < 40 && !e.seen.contains(&r) {
                crate::log!("gear: {:04x}:{:04x} page {:04x}: {}", e.d.vid, e.d.pid, e.d.page, r.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "));
                e.seen.push(r);
            }
        }
    }
}

// ------------------------------------------------------------------ all of them
/// --gear: what was read, without anybody's names for the devices.
pub fn cli(args: &[String]) -> bool {
    if !args.iter().any(|a| a == "--gear") {
        return false;
    }
    let t = std::time::Instant::now();
    let l = read();
    for g in &l {
        println!("{:?} {} {}{}", g.kind, g.level(), g.more, if g.charging { " (charging)" } else { "" });
    }
    println!("{} devices in {:?}", l.len(), t.elapsed());
    true
}

/// Everything that says how full it is, and the few that are there and do not. Takes some
/// milliseconds, more with a controller that sleeps: for a worker thread.
pub fn read() -> Vec<Gear> {
    let mut out: Vec<Gear> = info::device_batteries().into_iter().map(|(name, pct)| Gear { kind: kind_of(&name), name, pct: Some(pct), ..Default::default() }).collect();
    let all: Vec<(Vec<u16>, String)> = paths().into_iter().map(|p| { let s = String::from_utf16_lossy(&p).to_lowercase(); (p, s) }).collect();
    for (path, _) in &all {
        let Some(d) = Hid::open(path, false) else { continue };
        if d.vid == SONY {
            if let Some(g) = controller(path, d.pid) {
                // the full report knows more than what Windows kept from an earlier one
                out.retain(|o| !(o.kind == Kind::Controller && o.name.contains(&g.name) && g.pct.is_some()));
                if !out.iter().any(|o| o.name.contains(&g.name)) {
                    out.push(g);
                }
            }
            continue;
        }
        let Some(pct) = d.battery() else { continue };
        let name = Some(d.product()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Wireless device".into());
        let kind = match (d.page, d.usage) {
            (1, 2) => Kind::Mouse,
            (1, 6) => Kind::Keyboard,
            (1, 4 | 5) => Kind::Controller,
            (0x0b, 5) => Kind::Headphones,
            (0x84, _) => continue, // a power supply
            _ => kind_of(&name),
        };
        if !out.iter().any(|o| same(&o.name, &name)) {
            out.push(Gear { name, kind, pct: Some(pct), ..Default::default() });
        }
    }
    if all.iter().any(|p| p.1.contains("&ig_")) && !out.iter().any(|o| o.name.to_lowercase().contains("xbox")) {
        out.extend(xbox());
    }
    if all.iter().any(|p| p.1.contains("vid_054c&pid_0d5e")) {
        out.push(Gear { name: PULSE_3D.into(), kind: Kind::Headphones, more: "Its adapter does not say how full it is".into(), ..Default::default() });
    }
    study(&all);
    out.sort_by_key(|g| (g.kind as u8, g.name.clone()));
    out
}
/// Two names for one device?
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    a.contains(&b) || b.contains(&a)
}

/// "Left 80% · Right 90% · Case 40%", as far as it is known.
pub fn parts(p: &Pods) -> String {
    let one = |n: &str, c: Cell| c.pct.map(|v| if n.is_empty() { format!("{v}%") } else { format!("{n} {v}%") });
    if p.one.pct.is_some() {
        return one("", p.one).unwrap_or_default();
    }
    [("Left", p.left), ("Right", p.right), ("Case", p.case)].into_iter().filter_map(|(n, c)| one(n, c)).collect::<Vec<_>>().join(" · ")
}

/// What the panels show: the headphones in use first, then everything else.
pub fn list(pods: &[Pods], read: &[Gear]) -> Vec<Gear> {
    let mut out: Vec<Gear> = pods
        .iter()
        .filter(|p| (p.connected || p.near) && p.shape != Shape::Speaker && !parts(p).is_empty())
        .map(|p| {
            // the bud in use counts; with both in the case, how far they have been charged
            let (level, charging) = match p.level() {
                Some(v) => (Some(v), p.one.charging),
                None => (p.left.pct.into_iter().chain(p.right.pct).min().or(p.case.pct), true),
            };
            let more = if p.one.pct.is_some() { String::new() } else { parts(p) };
            Gear { name: info::clean_device_name(&p.name), kind: Kind::Headphones, pct: level, charging, more, step: None }
        })
        .collect();
    let rest: Vec<Gear> = read.iter().filter(|g| !out.iter().any(|o| same(&o.name, &g.name))).cloned().collect();
    out.extend(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(id: u8, len: usize, at: usize, status: u8) -> Vec<u8> {
        let mut r = vec![0u8; len];
        (r[0], r[at]) = (id, status);
        r
    }

    #[test]
    fn a_dualsense_says_its_battery() {
        assert_eq!(dualsense(&report(1, 64, 53, 0x08), true), Some((85, false)));
        assert_eq!(dualsense(&report(1, 64, 53, 0x13), true), Some((35, true)));
        assert_eq!(dualsense(&report(1, 64, 53, 0x2a), true), Some((100, true)));
        assert_eq!(dualsense(&report(0x31, 78, 54, 0x0a), false), Some((100, false)));
        assert_eq!(dualsense(&report(0x31, 78, 54, 0x00), false), Some((5, false)));
        // a fault, and the short report over Bluetooth
        assert_eq!(dualsense(&report(1, 64, 53, 0xb3), true), None);
        assert_eq!(dualsense(&report(1, 78, 53, 0x08), false), None);
        assert_eq!(dualsense(&[1, 0, 0], true), None);
        assert_eq!(dualsense(&[], true), None);
    }

    #[test]
    fn a_dualshock_says_its_battery() {
        assert_eq!(dualshock(&report(1, 64, 30, 0x07), true), Some((75, false)));
        assert_eq!(dualshock(&report(1, 64, 30, 0x15), true), Some((55, true)));
        assert_eq!(dualshock(&report(1, 64, 30, 0x1b), true), Some((100, true)));
        assert_eq!(dualshock(&report(1, 64, 30, 0x1e), true), None);
        assert_eq!(dualshock(&report(0x11, 547, 32, 0x0b), false), Some((100, false)));
        assert_eq!(dualshock(&report(1, 547, 30, 0x07), false), None);
    }

    #[test]
    fn steps_and_scales() {
        assert_eq!(step([2, 3]), Some("Full"));
        assert_eq!(step([3, 1]), Some("Low"));
        assert_eq!(step([1, 3]), None);
        assert_eq!(step([0xff, 3]), None);
        assert_eq!(scaled(50, 0, 100), Some(50));
        assert_eq!(scaled(255, 0, 255), Some(100));
        assert_eq!(scaled(2, 1, 4), Some(33));
        assert_eq!(scaled(300, 0, 255), None);
        assert_eq!(scaled(0, 0, 0), None);
    }

    #[test]
    fn names_tell_what_it_is() {
        for (n, k) in [
            ("AirPods Pro", Kind::Headphones),
            ("Redmi Buds 6 Active", Kind::Headphones),
            ("WH-1000XM5", Kind::Headphones),
            ("Wireless Headphones", Kind::Headphones),
            ("DualSense Wireless Controller", Kind::Controller),
            ("Xbox Wireless Controller", Kind::Controller),
            ("MX Master 3S", Kind::Mouse),
            ("MX Keys Mini", Kind::Keyboard),
            ("Keyboard K380", Kind::Keyboard),
            ("iPhone", Kind::Phone),
            ("Thing", Kind::Other),
        ] {
            assert_eq!(kind_of(n), k, "{n}");
        }
    }

    #[test]
    fn one_row_for_each() {
        let cell = |v: u8, charging: bool| Cell { pct: Some(v), charging };
        let pro = Pods { name: "Ana's AirPods Pro - Find My".into(), model: 0x200e, shape: Shape::Tips, left: cell(80, false), right: cell(70, false), case: cell(40, true), connected: true, ..Default::default() };
        let gear = [Gear { name: "Ana's AirPods Pro".into(), kind: Kind::Headphones, pct: Some(100), ..Default::default() }, Gear { name: "DualSense".into(), kind: Kind::Controller, pct: Some(15), ..Default::default() }];
        let l = list(&[pro.clone()], &gear);
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].name.as_str(), l[0].pct, l[0].more.as_str()), ("Ana's AirPods Pro", Some(70), "Left 80% · Right 70% · Case 40%"));
        assert!(!l[0].low() && l[1].low() && l[1].level() == "15%");
        // one in the case, one in use: that one counts, and it does not charge
        let l = list(&[Pods { left: cell(90, true), right: cell(20, false), ..pro.clone() }], &[]);
        assert!(l[0].pct == Some(20) && !l[0].charging && l[0].low());
        // both buds in the case: they charge, and the row still says how full they are
        let l = list(&[Pods { left: cell(90, true), right: cell(60, true), ..pro.clone() }], &[]);
        assert_eq!((l[0].pct, l[0].charging), (Some(60), true));
        // away: only what Windows remembers
        let l = list(&[Pods { connected: false, near: false, ..pro }], &gear);
        assert_eq!((l.len(), l[0].pct), (2, Some(100)));
    }

    /// Looks at the real devices: nothing may hang or fail, whatever is plugged in.
    #[test]
    fn reads_what_is_there() {
        let t = std::time::Instant::now();
        let n = read().len();
        assert!(n < 64 && t.elapsed().as_secs() < 10, "{n} in {:?}", t.elapsed());
    }
}
