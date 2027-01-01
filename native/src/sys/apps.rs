// The app index (what the Start menu lists), names, running apps grouped per app, the
// Dock's model and pins. Icons are in sys::icons.
use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

use super::ident;
use super::tray::Task;
use super::win::{self, AppWin};
use crate::util::{from_pwstr, WStr};

#[derive(Clone, Debug)]
pub struct IndexApp {
    pub id: String,
    pub name: String,
    pub lnk: Option<String>,
    pub exe: Option<String>,
    pub base: String,
    pub icon_src: String,
    pub admin: bool,
}

#[derive(Clone, Debug)]
pub struct Running {
    pub key: String,
    pub exe: String,
    pub base: String,
    pub aumid: String,
    pub name: String,
    pub icon_src: String,
    /// an app of its own inside another program (a web app in Chrome, a game in Java):
    /// never counted as the program it runs in
    pub own: bool,
    /// what it counts in its title ("(3) WhatsApp"), 0 = nothing
    pub count: u32,
    pub windows: Vec<AppWin>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DockItem {
    pub id: String,
    pub name: String,
    pub svg: Option<String>,
    pub icon_src: Option<String>,
    pub running: bool,
    pub pinned: bool,
    /// new messages and the like
    pub badge: String,
    /// the small picture a program puts over its taskbar button: w, h, straight-alpha BGRA
    pub mark: Option<std::sync::Arc<(u32, u32, Vec<u8>)>>,
    /// how far something is (0..1, below 0 = busy), and 4 = it failed, 8 = it is paused
    pub progress: Option<(f32, u32)>,
    /// it wants to be looked at
    pub calls: bool,
    /// the program behind a pin is gone
    pub missing: bool,
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}
fn base_of(p: &str) -> String {
    p.rsplit('\\').next().unwrap_or("").to_lowercase()
}
fn stem(p: &str) -> String {
    let b = p.rsplit('\\').next().unwrap_or("");
    b.rsplit_once('.').map(|x| x.0).unwrap_or(b).to_string()
}

pub fn clean_name(n: &str) -> String {
    let l = n.to_lowercase();
    for noise in ["(compatibility mode)", "(x64)", "(x86)", "(64-bit)", "(32-bit)"] {
        if l.trim_end().ends_with(noise) {
            let cut = n.len() - (l.len() - l.trim_end().len()) - noise.len();
            let r = n[..cut].trim().to_string();
            if !r.is_empty() {
                return r;
            }
        }
    }
    n.trim().to_string()
}

fn junk_name(n: &str) -> bool {
    let l = n.to_lowercase();
    let words = ["uninstall", "uninstaller", "readme", "read me", "release notes", "license", "website", "documentation", "changelog", "manual", "manuals"];
    let is_word = |w: &str| {
        l.match_indices(w).any(|(i, _)| {
            let before = l[..i].chars().last().map(|c| !c.is_alphanumeric()).unwrap_or(true);
            let after = l[i + w.len()..].chars().next().map(|c| !c.is_alphanumeric()).unwrap_or(true);
            before && after
        })
    };
    words.iter().any(|w| is_word(w)) || (l.ends_with(" help") && l != "get help")
}
fn junk_file(p: &str) -> bool {
    let l = p.to_lowercase();
    [".url", ".chm", ".txt", ".pdf", ".htm", ".html", ".rtf", ".md", ".ini", ".log", ".xml", ".json", ".hlp", ".msc"].iter().any(|e| l.ends_with(e))
}
fn junk_admin(lnk: &str, target: &str) -> bool {
    let l = lnk.to_lowercase();
    let t = target.to_lowercase();
    ["\\administrative tools\\", "\\windows tools\\", "\\system tools\\", "\\windows kits\\", "\\accessibility\\"].iter().any(|d| l.contains(d))
        || ["mmc", "odbcad32", "perfmon", "recoverydrive", "msinfo32", "iscsicpl", "dfrgui", "cleanmgr", "regedt32", "wf", "dcomcnfg", "eventvwr", "compmgmtlauncher"].iter().any(|x| t.ends_with(&format!("\\{x}.exe")))
}

fn known_folder(guid: &str) -> Option<String> {
    let env = |k: &str| std::env::var(k).ok();
    let windir = env("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    match guid.to_uppercase().as_str() {
        "{6D809377-6AF0-444B-8957-A3773F02200E}" => env("ProgramW6432").or_else(|| env("ProgramFiles")),
        "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}" => env("ProgramFiles(x86)"),
        "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}" => Some(format!("{windir}\\System32")),
        "{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}" => Some(format!("{windir}\\SysWOW64")),
        "{F38BF404-1D43-42F2-9305-67DE0B28FC23}" => Some(windir),
        "{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}" => env("LOCALAPPDATA"),
        "{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}" => env("APPDATA"),
        "{5E6C858F-0E22-4760-9AFE-EA3317B67173}" => env("USERPROFILE"),
        _ => None,
    }
}
fn resolve_appid_path(id: &str) -> Option<String> {
    if id.starts_with('{') {
        let (g, rest) = id.split_once("}\\")?;
        return known_folder(&format!("{g}}}")).map(|b| format!("{b}\\{rest}"));
    }
    let b = id.as_bytes();
    if b.len() > 3 && b[1] == b':' && b[2] == b'\\' {
        return Some(id.to_string());
    }
    None
}

/// The target of a .lnk file.
pub fn lnk_target(lnk: &str) -> Option<String> {
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = sl.cast().ok()?;
        let p = WStr::new(lnk);
        pf.Load(p.pcwstr(), STGM_READ).ok()?;
        let mut buf = [0u16; 520];
        sl.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let s = crate::util::from_wide(&buf);
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

fn walk_lnks(dir: &std::path::Path, out: &mut HashMap<String, (String, String)>, depth: u32) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk_lnks(&p, out, depth + 1);
        } else if p.extension().map(|x| x.eq_ignore_ascii_case("lnk")).unwrap_or(false) {
            let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            if !out.contains_key(&name) {
                let lnk = p.to_string_lossy().to_string();
                let target = lnk_target(&lnk).unwrap_or_default();
                out.insert(name, (lnk, target));
            }
        }
    }
}

/// Everything in shell:AppsFolder (Get-StartApps), joined with Start-menu shortcuts.
pub fn read_index() -> Vec<IndexApp> {
    let mut lnks = HashMap::new();
    for root in [std::env::var("ProgramData").map(|p| format!("{p}\\Microsoft\\Windows\\Start Menu\\Programs")), std::env::var("APPDATA").map(|p| format!("{p}\\Microsoft\\Windows\\Start Menu\\Programs"))].into_iter().flatten() {
        walk_lnks(std::path::Path::new(&root), &mut lnks, 0);
    }
    let mut raw: Vec<(String, String)> = vec![];
    unsafe {
        if let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) {
            if let Ok(en) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) {
                loop {
                    let mut items = [None];
                    let mut n = 0u32;
                    if en.Next(&mut items, Some(&mut n)).is_err() || n == 0 {
                        break;
                    }
                    if let Some(it) = items[0].take() {
                        let name = it.GetDisplayName(SIGDN_NORMALDISPLAY).map(|p| from_pwstr(p)).unwrap_or_default();
                        let id = it.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).map(|p| from_pwstr(p)).unwrap_or_default();
                        if !name.is_empty() && !id.is_empty() {
                            raw.push((name, id));
                        }
                    }
                }
            }
        }
    }
    let mut seen = HashSet::new();
    let mut out = vec![];
    for (name0, id) in raw {
        if junk_name(&name0) || junk_file(&id) || id.starts_with("http:") || id.starts_with("https:") {
            continue;
        }
        let (lnk, target) = lnks.get(&name0).cloned().map(|(a, b)| (Some(a), b)).unwrap_or((None, String::new()));
        if !target.is_empty() && junk_file(&target) {
            continue;
        }
        let admin = junk_admin(lnk.as_deref().unwrap_or(""), &target);
        let name = clean_name(&name0);
        if !seen.insert(lower(&name)) {
            continue;
        }
        let exe = if target.to_lowercase().ends_with(".exe") { Some(target.clone()) } else { resolve_appid_path(&id) };
        let base = exe.as_deref().map(base_of).unwrap_or_default();
        let icon_src = lnk.clone().or_else(|| exe.clone()).unwrap_or_else(|| format!("shell:AppsFolder\\{id}"));
        out.push(IndexApp { id, name, lnk, exe, base, icon_src, admin });
    }
    out.sort_by_key(|a| lower(&a.name));
    out
}

/// FileDescription (or ProductName) from an exe's version resource.
pub fn file_description(path: &str) -> Option<String> {
    unsafe {
        let p = WStr::new(path);
        let size = GetFileVersionInfoSizeW(p.pcwstr(), None);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        GetFileVersionInfoW(p.pcwstr(), None, size, buf.as_mut_ptr() as _).ok()?;
        let mut tr: *mut u16 = std::ptr::null_mut();
        let mut len = 0u32;
        let q = WStr::new("\\VarFileInfo\\Translation");
        let mut langs = vec![];
        if VerQueryValueW(buf.as_ptr() as _, q.pcwstr(), &mut tr as *mut _ as _, &mut len).as_bool() && len >= 4 {
            let n = len as usize / 4;
            for i in 0..n {
                langs.push((*tr.add(i * 2), *tr.add(i * 2 + 1)));
            }
        }
        langs.push((0x0409, 0x04b0));
        langs.push((0x0409, 0x04e4));
        for key in ["FileDescription", "ProductName"] {
            for (l, c) in &langs {
                let q = WStr::new(&format!("\\StringFileInfo\\{l:04x}{c:04x}\\{key}"));
                let mut v: *mut u16 = std::ptr::null_mut();
                let mut vl = 0u32;
                if VerQueryValueW(buf.as_ptr() as _, q.pcwstr(), &mut v as *mut _ as _, &mut vl).as_bool() && vl > 0 && !v.is_null() {
                    let s = String::from_utf16_lossy(std::slice::from_raw_parts(v, vl as usize)).trim_end_matches('\0').trim().to_string();
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        }
        None
    }
}

/// A path that is there. (The Store's aliases, like wt.exe, cannot be opened as files.)
fn there(p: &str) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

/// "app-1.0.9157", "124.0.6367.91": a folder named after a version, as its numbers.
fn version_dir(d: &str) -> Option<(&str, Vec<u64>)> {
    let at = d.find(|c: char| c.is_ascii_digit())?;
    let (pre, v) = d.split_at(at);
    if !matches!(pre, "" | "app-" | "v" | "version-") || !v.contains('.') {
        return None;
    }
    let n: Option<Vec<u64>> = v.split('.').map(|x| x.split('-').next().unwrap_or("").parse().ok()).collect();
    n.map(|n| (pre, n))
}

/// The same program in the newest of its version folders: updates of many programs leave the
/// old folder behind, or take it away.
fn newest_version(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('\\').collect();
    for (i, part) in parts.iter().enumerate().rev().skip(1) {
        let Some((pre, _)) = version_dir(part) else { continue };
        let root = parts[..i].join("\\");
        let rest = parts[i + 1..].join("\\");
        return std::fs::read_dir(&root)
            .ok()?
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                let v = version_dir(&n).filter(|v| v.0 == pre)?.1;
                let p = format!("{root}\\{n}\\{rest}");
                there(&p).then_some((v, p))
            })
            .max()
            .map(|x| x.1);
    }
    None
}

/// What became of the program behind a pin.
#[derive(Clone, Debug, PartialEq)]
pub enum Mend {
    Fine,
    Fixed(Value),
    Missing,
}

fn index_launch(a: &IndexApp) -> Value {
    match &a.lnk {
        Some(l) => json!({"type": "path", "value": l}),
        None => json!({"type": "appid", "value": a.id}),
    }
}

/// Programs move with an update, are installed again somewhere else, or go. Looks at the
/// disk, so not for the UI thread. `known_id`: whether Windows knows an app by this id.
pub fn mend(p: &Value, index: &[IndexApp], known_id: &dyn Fn(&str) -> bool) -> Mend {
    let l = &p["launch"];
    let v = l["value"].as_str().unwrap_or("");
    let with = |launch: Value, icon: Option<&str>| {
        let mut n = p.clone();
        n["launch"] = launch;
        if let (Some(i), true) = (icon, p["iconSrc"].is_string()) {
            n["iconSrc"] = json!(i);
        }
        Mend::Fixed(n)
    };
    let full = v.as_bytes().get(1) == Some(&b':') && v.as_bytes().get(2) == Some(&b'\\');
    match l["type"].as_str().unwrap_or("") {
        "path" | "cmd" => {
            if !full || there(v) {
                return Mend::Fine;
            }
            // a drive that is not there now says nothing about the program
            if !there(&v[..3]) {
                return Mend::Fine;
            }
            if let Some(new) = newest_version(v) {
                let mut n = l.clone();
                n["value"] = json!(new);
                return with(n, Some(&new));
            }
        }
        "appid" => {
            if known_id(v) {
                return Mend::Fine;
            }
        }
        _ => return Mend::Fine,
    }
    if index.is_empty() {
        return Mend::Fine; // not read yet
    }
    // the Start menu: the same app, the same program, or the same name
    let id = lower(p["id"].as_str().and_then(|i| i.strip_prefix("app:")).unwrap_or(v));
    let base = base_of(v);
    let name = lower(p["name"].as_str().unwrap_or(""));
    let found = index
        .iter()
        .find(|a| lower(&a.id) == id)
        // (many programs are called launcher.exe: the name or the folders must fit as well)
        .or_else(|| index.iter().find(|a| base.ends_with(".exe") && base != "update.exe" && a.base == base && (lower(&a.name) == name || a.exe.as_deref().is_some_and(|e| folders(e) == folders(v)))))
        .or_else(|| index.iter().find(|a| !name.is_empty() && lower(&a.name) == name))
        .filter(|a| a.lnk.as_deref().map(there).unwrap_or(true) && a.exe.as_deref().map(there).unwrap_or(true));
    match found {
        Some(a) => with(index_launch(a), Some(&a.icon_src)),
        None => Mend::Missing,
    }
}

/// The id of a Store app, when an item of the Dock is one.
fn store_id(item: &Option<Value>, rs: &[Running]) -> Option<String> {
    let pin = item.iter().filter(|p| p["launch"]["type"] == "appid").filter_map(|p| p["launch"]["value"].as_str().map(|s| s.to_string()));
    rs.iter().map(|r| r.aumid.clone()).chain(pin).find(|a| a.contains('!'))
}

/// The last two folders a file is in.
fn folders(path: &str) -> Vec<String> {
    lower(path).rsplit('\\').skip(1).take(2).map(|s| s.to_string()).collect()
}

/// Whether Windows can start an app by this id.
pub fn known_id(id: &str) -> bool {
    let p = WStr::new(&format!("shell:AppsFolder\\{id}"));
    unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(p.pcwstr(), None).is_ok() }
}

/// "(3) WhatsApp", "Telegram (53)": what a program counts in its title.
fn count_in(title: &str, name: &str) -> u32 {
    let num = |s: &str| -> u32 {
        let s = s.trim_end_matches('+');
        if s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit()) { s.parse().unwrap_or(0) } else { 0 }
    };
    let t = title.trim();
    if let Some((n, rest)) = t.strip_prefix('(').and_then(|r| r.split_once(')')) {
        return if rest.starts_with(' ') { num(n) } else { 0 };
    }
    match t.strip_suffix(')').and_then(|r| r.rsplit_once('(')) {
        Some((a, n)) if !name.is_empty() && a.trim().eq_ignore_ascii_case(name) => num(n),
        _ => 0,
    }
}

/// A title as the name of an app that has no other: without the count, up to the first dash.
fn name_from(title: &str) -> String {
    let t = title.trim();
    let t = match t.strip_prefix('(').and_then(|r| r.split_once(") ")) {
        Some((n, rest)) if !n.is_empty() && n.trim_end_matches('+').bytes().all(|b| b.is_ascii_digit()) => rest.trim(),
        _ => t,
    };
    let first = t.split(" - ").next().unwrap_or(t).split(" | ").next().unwrap_or(t).trim();
    let s = if first.is_empty() { t } else { first };
    s.chars().take(40).collect()
}

pub struct Apps {
    pub index: Vec<IndexApp>,
    by_appid: HashMap<String, usize>,
    by_exe: HashMap<String, usize>,
    pub running: Vec<Running>,
    pub running_sig: String,
    names: HashMap<String, String>,
    names_dirty: bool,
    alias: HashMap<String, Option<String>>,
    pub trash_full: bool,
    /// progress and pictures on taskbar buttons, by window (from the tray)
    pub tasks: HashMap<isize, Task>,
    /// windows that flash for attention
    pub calls: HashSet<isize>,
    /// pins whose program is gone
    pub missing: HashSet<String>,
    /// apps without an icon file: (icon source, a window to take it from), for the app to fetch
    pub want_icons: Vec<(String, isize)>,
    had_icons: HashSet<String>,
}

impl Apps {
    pub fn new() -> Apps {
        let names: HashMap<String, String> = std::fs::read_to_string(crate::util::data_dir().join("names.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Apps { index: vec![], by_appid: HashMap::new(), by_exe: HashMap::new(), running: vec![], running_sig: String::new(), names, names_dirty: false, alias: HashMap::new(), trash_full: false, tasks: HashMap::new(), calls: HashSet::new(), missing: HashSet::new(), want_icons: vec![], had_icons: HashSet::new() }
    }

    pub fn set_index(&mut self, idx: Vec<IndexApp>) {
        self.by_appid = idx.iter().enumerate().map(|(i, a)| (lower(&a.id), i)).collect();
        self.by_exe = idx.iter().enumerate().filter_map(|(i, a)| a.exe.as_ref().map(|e| (lower(e), i))).collect();
        self.index = idx;
        self.running_sig.clear();
    }

    pub fn find_index(&self, id: &str) -> Option<&IndexApp> {
        self.by_appid.get(&lower(id)).map(|&i| &self.index[i])
    }

    fn alias_exe(&mut self, exe: &str, base: &str) -> Option<String> {
        if base != "steamwebhelper.exe" {
            return None;
        }
        if let Some(a) = self.alias.get(exe) {
            return a.clone();
        }
        let mut dir = std::path::Path::new(exe).parent().map(|p| p.to_path_buf());
        let mut found = None;
        for _ in 0..5 {
            let Some(d) = dir else { break };
            let p = d.join("steam.exe");
            if p.exists() {
                found = Some(p.to_string_lossy().to_string());
                break;
            }
            dir = d.parent().map(|p| p.to_path_buf());
        }
        self.alias.insert(exe.to_string(), found.clone());
        found
    }

    pub fn name_for_exe(&mut self, exe: &str) -> String {
        let b = base_of(exe);
        let friendly = match b.as_str() {
            "explorer.exe" => Some("Finder"),
            "applicationframehost.exe" => Some("App"),
            "windowsterminal.exe" => Some("Terminal"),
            "msedge.exe" => Some("Microsoft Edge"),
            "chrome.exe" => Some("Google Chrome"),
            "firefox.exe" => Some("Firefox"),
            "systemsettings.exe" => Some("Settings"),
            "calculatorapp.exe" => Some("Calculator"),
            "notepad.exe" => Some("Notepad"),
            _ => None,
        };
        if let Some(f) = friendly {
            return f.into();
        }
        if let Some(&i) = self.by_exe.get(&lower(exe)) {
            return self.index[i].name.clone();
        }
        if let Some(n) = self.names.get(&lower(exe)) {
            return n.clone();
        }
        let n = match file_description(exe) {
            Some(d) if d.chars().count() <= 40 => clean_name(&d),
            _ => stem(exe),
        };
        self.names.insert(lower(exe), n.clone());
        self.names_dirty = true;
        let mut c = n.chars();
        match c.next() {
            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            None => n,
        }
    }

    pub fn save_names(&mut self) {
        if self.names_dirty {
            self.names_dirty = false;
            if let Ok(t) = serde_json::to_string(&self.names) {
                let _ = std::fs::write(crate::util::data_dir().join("names.json"), t);
            }
        }
    }

    /// The Start menu's entry for a window: by the package, by the window's own id, by the exe.
    fn index_of(&self, w: &AppWin, own: bool) -> Option<usize> {
        let id = |s: &str| if s.is_empty() { None } else { self.by_appid.get(&lower(s)).copied() };
        if own {
            return id(&w.wid);
        }
        id(&w.aumid).or_else(|| id(&w.wid)).or_else(|| self.by_exe.get(&lower(&w.exe)).copied())
    }

    /// The app a window belongs to, as the menu bar names it.
    pub fn name_of(&mut self, w: &AppWin) -> String {
        let g = self.running.iter().find(|r| r.windows.iter().any(|x| x.hwnd == w.hwnd));
        match g {
            Some(r) => r.name.clone(),
            None => self.app_name(w),
        }
    }

    fn own(w: &AppWin) -> bool {
        ident::is_web_app(&w.base, &w.wid) || ident::is_host(&w.base)
    }

    pub fn app_name(&mut self, w: &AppWin) -> String {
        if Apps::own(w) {
            if let Some(i) = self.index_of(w, true) {
                return self.index[i].name.clone();
            }
            let n = ident::relaunch(w.hwnd).name;
            if !n.is_empty() && !n.starts_with('@') {
                return n;
            }
            let t = if w.title.is_empty() { win::title(w.hwnd) } else { w.title.clone() };
            let t = name_from(&t);
            return if t.is_empty() { self.name_for_exe(&w.exe) } else { t };
        }
        if !w.wid.is_empty() && w.base != "explorer.exe" {
            if let Some(&i) = self.by_appid.get(&lower(&w.wid)) {
                return self.index[i].name.clone();
            }
        }
        if !w.aumid.is_empty() {
            if let Some(&i) = self.by_appid.get(&lower(&w.aumid)) {
                return self.index[i].name.clone();
            }
            if !w.title.is_empty() && w.title.chars().count() < 40 {
                return w.title.rsplit(" - ").next().unwrap_or(&w.title).to_string();
            }
        }
        self.name_for_exe(&w.exe)
    }

    /// Returns true when the set of running apps changed.
    pub fn poll_running(&mut self) -> bool {
        let wins = win::list_app_windows();
        let mut groups: Vec<Running> = vec![];
        for mut w in wins {
            let own = Apps::own(&w);
            if !own && w.aumid.is_empty() {
                if let Some(a) = self.alias_exe(&w.exe.clone(), &w.base.clone()).or_else(|| self.alias_id(&w)) {
                    w.base = base_of(&a);
                    w.exe = a;
                }
            }
            let key = if own {
                if w.wid.is_empty() { format!("host:{}", w.pid) } else { format!("aumid:{}", lower(&w.wid)) }
            } else if !w.aumid.is_empty() {
                format!("aumid:{}", lower(&w.aumid))
            } else {
                format!("exe:{}", lower(&w.exe))
            };
            if let Some(g) = groups.iter_mut().find(|g| g.key == key) {
                g.windows.push(w);
                continue;
            }
            let name = self.app_name(&w);
            let icon_src = match self.index_of(&w, own) {
                Some(i) => self.index[i].icon_src.clone(),
                None if own => self.own_icon(&w, &key),
                None if !w.aumid.is_empty() => format!("shell:AppsFolder\\{}", w.aumid),
                None => w.exe.clone(),
            };
            let aumid = if own { w.wid.clone() } else { w.aumid.clone() };
            groups.push(Running { key, exe: w.exe.clone(), base: w.base.clone(), aumid, name, icon_src, own, count: 0, windows: vec![w] });
        }
        for g in &mut groups {
            // (a browser's own titles are its pages')
            if g.own || !ident::is_browser(&g.base) {
                g.count = g.windows.iter().map(|w| count_in(&w.title, &g.name)).max().unwrap_or(0);
            }
        }
        self.save_names();
        self.calls.retain(|&h| groups.iter().any(|g| g.windows.iter().any(|w| w.hwnd.0 as isize == h)));
        let sig: String = groups.iter().map(|g| format!("{}|{}|{}|{};", g.key, g.name, g.windows.len(), g.count)).collect();
        self.running = groups;
        if sig != self.running_sig {
            self.running_sig = sig;
            return true;
        }
        false
    }

    /// Some programs show their windows from a helper with another name; the window's id says
    /// whose it is.
    fn alias_id(&self, w: &AppWin) -> Option<String> {
        if w.wid.is_empty() {
            return None;
        }
        let a = &self.index[*self.by_appid.get(&lower(&w.wid))?];
        let exe = a.exe.as_ref()?;
        // (a launcher that updates or picks a profile is not the program)
        (a.base != w.base && !matches!(a.base.as_str(), "update.exe" | "chrome_proxy.exe" | "msedge_proxy.exe") && w.base != "explorer.exe").then(|| exe.clone())
    }

    /// The icon of a web app or a program inside another one: from its shortcut, or the
    /// picture on its window.
    fn own_icon(&mut self, w: &AppWin, key: &str) -> String {
        if w.wid.contains('!') {
            return format!("shell:AppsFolder\\{}", w.wid);
        }
        let i = ident::relaunch(w.hwnd).icon;
        let p = i.rsplit_once(',').map(|x| x.0).unwrap_or(&i).trim_matches('"');
        if p.to_lowercase().ends_with(".ico") && there(p) {
            return p.to_string();
        }
        let src = format!("win:{}", if w.wid.is_empty() { format!("{}|{}", w.base, name_from(&w.title)) } else { key.to_string() });
        if self.had_icons.insert(src.clone()) {
            self.want_icons.push((src.clone(), w.hwnd.0 as isize));
        }
        src
    }

    fn match_names(&self, item: &Value) -> (HashSet<String>, Vec<String>) {
        let mut names: HashSet<String> = HashSet::new();
        if let Some(m) = item["match"].as_array() {
            for x in m.iter().filter_map(|v| v.as_str()) {
                names.insert(x.to_string());
                if x.contains('\\') && x.ends_with(".exe") {
                    names.insert(base_of(x));
                }
            }
        }
        let id = item["id"].as_str().unwrap_or("");
        let mut dirs = vec![];
        if let Some(a) = id.strip_prefix("app:").and_then(|x| self.find_index(x)) {
            if a.base == "update.exe" {
                if let Some(e) = &a.exe {
                    if let Some(d) = std::path::Path::new(e).parent() {
                        dirs.push(lower(&d.to_string_lossy()) + "\\");
                    }
                }
            } else if !a.base.is_empty() {
                names.insert(a.base.clone());
            }
        }
        names.remove("update.exe");
        (names, dirs)
    }

    pub fn matches(&self, item: &Value, r: &Running) -> bool {
        let (names, dirs) = self.match_names(item);
        if r.own {
            return !r.aumid.is_empty() && names.contains(&lower(&r.aumid));
        }
        // a pinned web app is not the browser it runs in
        if names.iter().any(|n| n.contains("_crx_")) {
            return false;
        }
        let exe = lower(&r.exe);
        names.contains(&r.base) || (!r.aumid.is_empty() && names.contains(&lower(&r.aumid))) || names.contains(&exe) || (!exe.is_empty() && dirs.iter().any(|d| exe.starts_with(d)))
    }

    pub fn dock_model(&self, pinned: &[Value]) -> Vec<DockItem> {
        let mut used = HashSet::new();
        let mut items = vec![];
        for p in pinned {
            let rs: Vec<&Running> = self.running.iter().filter(|r| self.matches(p, r)).collect();
            for r in &rs {
                used.insert(r.key.clone());
            }
            let svg = p["svg"].as_str().map(|s| s.to_string());
            let id = p["id"].as_str().unwrap_or("");
            let mut it = DockItem {
                id: id.into(),
                name: clean_name(p["name"].as_str().unwrap_or("")),
                icon_src: if svg.is_some() { None } else { p["iconSrc"].as_str().map(|s| s.to_string()) },
                svg,
                running: !rs.is_empty(),
                pinned: true,
                missing: rs.is_empty() && self.missing.contains(id),
                ..Default::default()
            };
            self.show_state(&mut it, &rs);
            items.push(it);
        }
        for r in &self.running {
            if used.contains(&r.key) {
                continue;
            }
            let mut it = DockItem { id: format!("run:{}", r.key), name: r.name.clone(), icon_src: Some(r.icon_src.clone()), running: true, ..Default::default() };
            self.show_state(&mut it, &[r]);
            items.push(it);
        }
        items
    }

    /// What the taskbar would show on an app's button: counts, progress, a call for attention.
    fn show_state(&self, it: &mut DockItem, rs: &[&Running]) {
        let n = rs.iter().map(|r| r.count).max().unwrap_or(0);
        if n > 0 {
            it.badge = if n > 999 { "999+".into() } else { n.to_string() };
        }
        for r in rs {
            for w in &r.windows {
                let h = w.hwnd.0 as isize;
                it.calls |= self.calls.contains(&h);
                let Some(t) = self.tasks.get(&h) else { continue };
                // (browsers put the profile's face there)
                if it.mark.is_none() && (r.own || !ident::is_browser(&r.base)) {
                    it.mark = t.badge.clone();
                }
                if it.progress.is_none() && t.state != 0 {
                    it.progress = match t.value {
                        Some(v) => Some((v, t.state)),
                        None if t.state == 1 => Some((-1.0, 1)),
                        None => None,
                    };
                }
            }
        }
        if it.mark.is_some() {
            it.badge.clear();
        }
    }

    pub fn refresh_trash(&mut self) -> bool {
        let full = win::recycle_bin_items() > 0;
        let changed = full != self.trash_full;
        self.trash_full = full;
        changed
    }

    /// (pinned item, its running groups)
    pub fn find_item(&self, pinned: &[Value], id: &str) -> Option<(Option<Value>, Vec<Running>)> {
        if let Some(p) = pinned.iter().find(|p| p["id"].as_str() == Some(id)) {
            let rs = self.running.iter().filter(|r| self.matches(p, r)).cloned().collect();
            return Some((Some(p.clone()), rs));
        }
        if let Some(k) = id.strip_prefix("run:") {
            if let Some(r) = self.running.iter().find(|r| r.key == k) {
                return Some((None, vec![r.clone()]));
            }
        }
        None
    }

    /// A Dock click: focus or cycle a running app, minimize it if it is in front, or launch.
    /// Returns (launched, internal action).
    pub fn activate(&mut self, pinned: &[Value], id: &str) -> (bool, Option<String>) {
        let Some((item, rs)) = self.find_item(pinned, id) else { return (false, None) };
        let all: Vec<&AppWin> = rs.iter().flat_map(|r| r.windows.iter()).filter(|w| win::alive(w.hwnd)).collect();
        let wins: Vec<HWND> = all.iter().filter(|w| !w.elsewhere).map(|w| w.hwnd).collect();
        if let (true, Some(w)) = (wins.is_empty(), all.first()) {
            // only on another virtual desktop: that takes you there
            win::focus(w.hwnd);
            return (false, None);
        }
        if !wins.is_empty() {
            // The foreground notification may still be queued after Alt+Tab.
            // A stale foreground handle must not minimize the window we are trying to enter.
            let fg = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
            if wins.contains(&fg) && !win::minimized(fg) {
                for &h in &wins {
                    win::window_op(h, "minimize");
                }
                return (false, None);
            }
            // (focus restores the first one itself)
            for &h in wins.iter().skip(1).rev() {
                if win::minimized(h) {
                    win::window_op(h, "restore");
                }
            }
            win::focus(wins[0]);
            return (false, None);
        }
        if let Some(item) = item {
            let l = &item["launch"];
            if l["type"].as_str() == Some("internal") {
                return (false, l["value"].as_str().map(|s| s.to_string()));
            }
            launch(l);
            return (true, None);
        }
        (false, None)
    }

    pub fn launch_index(&self, id: &str) {
        if let Some(a) = self.find_index(id) {
            match &a.lnk {
                Some(l) => win::open_path(l, ""),
                None => win::launch_appid(&a.id),
            }
        }
    }

    pub fn pin_running(&self, key: &str) -> Option<Value> {
        let r = self.running.iter().find(|r| r.key == key)?;
        if r.own {
            return self.pin_own(r);
        }
        let idx = (if r.aumid.is_empty() { None } else { self.by_appid.get(&lower(&r.aumid)) }).or_else(|| self.by_exe.get(&lower(&r.exe))).map(|&i| &self.index[i]);
        let launch = match idx {
            Some(a) => match &a.lnk {
                Some(l) => json!({"type": "path", "value": l}),
                None => json!({"type": "appid", "value": a.id}),
            },
            None if !r.aumid.is_empty() => json!({"type": "appid", "value": r.aumid}),
            None => json!({"type": "path", "value": r.exe}),
        };
        let mut m = vec![json!(r.base)];
        if !r.aumid.is_empty() {
            m.push(json!(lower(&r.aumid)));
        }
        Some(json!({ "id": format!("pin:{}", r.key), "name": r.name, "iconSrc": r.icon_src, "launch": launch, "match": m }))
    }

    /// A web app is kept by its shortcut, its id or the command it names for that. What runs
    /// inside Java or Python without one cannot be kept: its command line is not ours to
    /// store (games keep the owner's sign-in there).
    fn pin_own(&self, r: &Running) -> Option<Value> {
        if r.aumid.is_empty() {
            return None;
        }
        let launch = match self.find_index(&r.aumid) {
            Some(a) => index_launch(a),
            None if r.aumid.contains('!') => json!({"type": "appid", "value": r.aumid}),
            None => {
                let (exe, args) = ident::split_command(&ident::relaunch(r.windows.first()?.hwnd).cmd)?;
                json!({"type": "cmd", "value": exe, "args": args})
            }
        };
        Some(json!({ "id": format!("pin:{}", r.key), "name": r.name, "iconSrc": r.icon_src, "launch": launch, "match": [lower(&r.aumid)] }))
    }

    /// The ids an item's program may go by for Windows, the surest first.
    pub fn app_ids(&self, pinned: &[Value], id: &str) -> Vec<String> {
        let mut v: Vec<String> = vec![];
        let Some((item, rs)) = self.find_item(pinned, id) else { return v };
        for r in &rs {
            v.extend(r.windows.iter().map(|w| w.wid.clone()));
            v.push(r.aumid.clone());
            if !r.own {
                v.extend(self.by_exe.get(&lower(&r.exe)).map(|&i| self.index[i].id.clone()));
            }
        }
        if let Some(p) = &item {
            if p["launch"]["type"] == "appid" {
                v.extend(p["launch"]["value"].as_str().map(|s| s.to_string()));
            }
            let (names, _) = self.match_names(p);
            v.extend(self.index.iter().filter(|a| names.contains(&lower(&a.id)) || (!a.base.is_empty() && !a.base.ends_with("_proxy.exe") && names.contains(&a.base))).map(|a| a.id.clone()));
        }
        let mut seen = HashSet::new();
        v.retain(|s| !s.is_empty() && seen.insert(lower(s)));
        v.truncate(6);
        v
    }

    /// What opens an item's documents: its file, or its id if it is a Store app.
    pub fn opener(&self, pinned: &[Value], id: &str) -> String {
        match self.find_item(pinned, id) {
            Some((item, rs)) => store_id(&item, &rs).unwrap_or_else(|| self.exe_of(pinned, id)),
            None => String::new(),
        }
    }

    /// The program's file behind an item, "" when it has none of its own.
    pub fn exe_of(&self, pinned: &[Value], id: &str) -> String {
        let Some((item, rs)) = self.find_item(pinned, id) else { return String::new() };
        if let Some(r) = rs.first() {
            return if r.own || r.aumid.contains('!') { String::new() } else { r.exe.clone() };
        }
        let Some(p) = item else { return String::new() };
        let v = p["launch"]["value"].as_str().unwrap_or("");
        match p["launch"]["type"].as_str() {
            Some("path" | "cmd") if v.to_lowercase().ends_with(".exe") => v.to_string(),
            Some("appid" | "path") => self.index.iter().find(|a| a.id.eq_ignore_ascii_case(v) || a.lnk.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(v))).and_then(|a| a.exe.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// How to start an item's program once more. None: it is one of our own windows, or runs
    /// inside another program that cannot say how.
    pub fn start_spec(&self, pinned: &[Value], id: &str) -> Option<Value> {
        let (item, _) = self.find_item(pinned, id)?;
        let p = item.or_else(|| self.pin_running(id.strip_prefix("run:")?))?;
        Some(p["launch"].clone()).filter(|l| matches!(l["type"].as_str(), Some("path" | "appid" | "cmd" | "explorer" | "uri")))
    }

    /// The same for an administrator: only for programs with a file of their own.
    pub fn admin_spec(&self, pinned: &[Value], id: &str) -> Option<(String, String)> {
        let l = self.start_spec(pinned, id)?;
        let v = l["value"].as_str().unwrap_or("").to_string();
        let low = v.to_lowercase();
        match l["type"].as_str()? {
            "cmd" => Some((v, l["args"].as_str().unwrap_or("").to_string())),
            "path" if low.ends_with(".exe") || low.ends_with(".lnk") => Some((v, String::new())),
            "appid" => Some((self.exe_of(pinned, id), String::new())).filter(|e| !e.0.is_empty()),
            _ => None,
        }
    }

    /// Open files with an item's app (they were dropped on its icon). False: it takes none.
    pub fn open_with(&self, pinned: &[Value], id: &str, files: &[String]) -> bool {
        let Some((item, rs)) = self.find_item(pinned, id) else { return false };
        // a web app takes files only in its window, Explorer only in a folder
        if rs.iter().any(|r| r.own || r.base == "explorer.exe") {
            return false;
        }
        if let Some(a) = store_id(&item, &rs) {
            win::open_in_store_app(&a, files);
            return true;
        }
        let exe = self.exe_of(pinned, id);
        if exe.is_empty() || base_of(&exe) == "explorer.exe" {
            return false;
        }
        win::open_path(&exe, &files.iter().map(|f| win::quoted(f)).collect::<Vec<_>>().join(" "));
        true
    }

    /// The programs an item's windows belong to (to end them).
    pub fn pids(&self, pinned: &[Value], id: &str) -> Vec<u32> {
        let mut v: Vec<u32> = self.find_item(pinned, id).map(|(_, rs)| rs.iter().flat_map(|r| r.windows.iter().map(|w| w.pid)).collect()).unwrap_or_default();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// The windows of the app that has window `h`.
    pub fn windows_with(&self, h: HWND) -> Vec<AppWin> {
        self.running.iter().find(|r| r.windows.iter().any(|w| w.hwnd == h)).map(|r| r.windows.clone()).unwrap_or_default()
    }

    /// The running app with this AppUserModelID (what a notification says it is from).
    pub fn window_for_id(&self, id: &str) -> Option<HWND> {
        let id = lower(id);
        if id.is_empty() {
            return None;
        }
        let r = self.running.iter().find(|r| lower(&r.aumid) == id || r.windows.iter().any(|w| lower(&w.wid) == id))
            .or_else(|| {
                // a desktop program's notifications carry its Start menu id
                let base = self.find_index(&id).map(|a| a.base.clone()).filter(|b| !b.is_empty())?;
                self.running.iter().find(|r| !r.own && r.base == base)
            })?;
        r.windows.first().map(|w| w.hwnd)
    }

    pub fn pin_index(&self, id: &str) -> Option<Value> {
        let a = self.find_index(id)?;
        let launch = match &a.lnk {
            Some(l) => json!({"type": "path", "value": l}),
            None => json!({"type": "appid", "value": a.id}),
        };
        let mut m = vec![];
        if !a.base.is_empty() {
            m.push(json!(a.base));
        }
        m.push(json!(lower(&a.id)));
        Some(json!({ "id": format!("app:{}", a.id), "name": a.name, "iconSrc": a.icon_src, "launch": launch, "match": m }))
    }
}

pub fn launch(spec: &Value) {
    let v = spec["value"].as_str().unwrap_or("");
    match spec["type"].as_str().unwrap_or("") {
        "uri" | "path" => win::open_path(v, ""),
        "cmd" => win::open_path(v, spec["args"].as_str().unwrap_or("")),
        "appid" => win::launch_appid(v),
        "explorer" => {
            let args: Vec<String> = spec["args"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
            win::explorer(&args.join(" "));
        }
        _ => {}
    }
}

/// The pins in the order of the Dock's row after `moved` was dragged. A running app that was
/// dragged in among them (`new` is the pin for it) stays there.
pub fn order_pins(pins: Vec<Value>, row: &[String], moved: &str, new: Option<Value>) -> Vec<Value> {
    let at = |id: &str| row.iter().position(|i| i == id);
    let mut v: Vec<(usize, Value)> = pins.into_iter().map(|p| (p["id"].as_str().and_then(at).unwrap_or(usize::MAX), p)).collect();
    if let (Some(n), Some(a)) = (new, at(moved)) {
        if v.iter().any(|(i, _)| *i > a && *i != usize::MAX) {
            v.push((a, n));
        }
    }
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

fn first_existing(c: &[String]) -> Option<String> {
    c.iter().find(|p| there(p)).cloned()
}

pub fn default_pinned() -> Value {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let l = env("LOCALAPPDATA");
    let pf = std::env::var("ProgramW6432").or_else(|_| std::env::var("ProgramFiles")).unwrap_or_else(|_| "C:\\Program Files".into());
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into());
    let sys = format!("{}\\System32", std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()));
    let mut items = vec![
        json!({"id": "finder", "name": "Finder", "svg": "finder", "launch": {"type": "explorer"}, "match": ["explorer.exe"]}),
        json!({"id": "launchpad", "name": "Launchpad", "svg": "launchpad", "launch": {"type": "internal", "value": "launchpad"}, "match": []}),
    ];
    let browsers = [
        ("Google Chrome", vec![format!("{pf}\\Google\\Chrome\\Application\\chrome.exe"), format!("{pf86}\\Google\\Chrome\\Application\\chrome.exe"), format!("{l}\\Google\\Chrome\\Application\\chrome.exe")]),
        ("Brave", vec![format!("{pf}\\BraveSoftware\\Brave-Browser\\Application\\brave.exe"), format!("{l}\\BraveSoftware\\Brave-Browser\\Application\\brave.exe")]),
        ("Firefox", vec![format!("{pf}\\Mozilla Firefox\\firefox.exe"), format!("{pf86}\\Mozilla Firefox\\firefox.exe")]),
        ("Opera GX", vec![format!("{l}\\Programs\\Opera GX\\opera.exe")]),
        ("Microsoft Edge", vec![format!("{pf86}\\Microsoft\\Edge\\Application\\msedge.exe"), format!("{pf}\\Microsoft\\Edge\\Application\\msedge.exe")]),
    ];
    for (name, c) in browsers {
        if let Some(exe) = first_existing(&c) {
            items.push(json!({"id": "browser", "name": name, "iconSrc": exe, "launch": {"type": "path", "value": exe}, "match": [base_of(&exe)]}));
            break;
        }
    }
    items.push(json!({"id": "mail", "name": "Mail", "svg": "mail", "launch": {"type": "uri", "value": "mailto:"}, "match": ["olk.exe", "outlook.exe", "hxoutlook.exe", "thunderbird.exe"]}));
    items.push(json!({"id": "notes", "name": "Notes", "svg": "notes", "launch": {"type": "path", "value": format!("{sys}\\notepad.exe")}, "match": ["notepad.exe"]}));
    let wt = first_existing(&[format!("{l}\\Microsoft\\WindowsApps\\wt.exe")]).unwrap_or_else(|| format!("{sys}\\WindowsPowerShell\\v1.0\\powershell.exe"));
    items.push(json!({"id": "terminal", "name": "Terminal", "svg": "terminal", "launch": {"type": "path", "value": wt}, "match": ["windowsterminal.exe", "openconsole.exe", "powershell.exe", "pwsh.exe", "cmd.exe"]}));
    items.push(json!({"id": "calculator", "name": "Calculator", "svg": "calculator", "launch": {"type": "path", "value": format!("{sys}\\calc.exe")}, "match": ["calculatorapp.exe", "calc.exe", "calculator.exe"]}));
    items.push(json!({"id": "photos", "name": "Photos", "svg": "photos", "launch": {"type": "uri", "value": "ms-photos:"}, "match": ["photos.exe", "microsoft.photos.exe"]}));
    let spotify = first_existing(&[format!("{}\\Spotify\\Spotify.exe", env("APPDATA"))]);
    items.push(json!({"id": "music", "name": if spotify.is_some() { "Spotify" } else { "Music" }, "svg": "music", "launch": match &spotify { Some(s) => json!({"type": "path", "value": s}), None => json!({"type": "uri", "value": "mswindowsmusic:"}) }, "match": ["spotify.exe", "microsoft.media.player.exe", "music.ui.exe"]}));
    items.push(json!({"id": "store", "name": "App Store", "svg": "store", "launch": {"type": "uri", "value": "ms-windows-store:"}, "match": ["winstore.app.exe"]}));
    items.push(json!({"id": "settings", "name": "System Settings", "svg": "settings", "launch": {"type": "uri", "value": "ms-settings:"}, "match": ["systemsettings.exe"]}));
    Value::Array(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ix(id: &str, name: &str, exe: Option<&str>) -> IndexApp {
        IndexApp { id: id.into(), name: name.into(), lnk: None, exe: exe.map(|e| e.into()), base: exe.map(base_of).unwrap_or_default(), icon_src: format!("icon of {name}"), admin: false }
    }
    fn w(h: isize, base: &str, wid: &str, title: &str) -> AppWin {
        AppWin { hwnd: HWND(h as *mut _), pid: h as u32, cls: String::new(), exe: format!("C:\\p\\{base}"), base: base.into(), aumid: String::new(), wid: wid.into(), title: title.into(), minimized: false, elsewhere: false }
    }
    fn run(key: &str, base: &str, aumid: &str, own: bool, wins: Vec<AppWin>) -> Running {
        Running { key: key.into(), exe: format!("C:\\p\\{base}"), base: base.into(), aumid: aumid.into(), name: key.into(), icon_src: String::new(), own, count: 0, windows: wins }
    }

    #[test]
    fn titles() {
        assert_eq!(count_in("(3) WhatsApp", "WhatsApp"), 3);
        assert_eq!(count_in("(99+) Slack", ""), 99);
        assert_eq!(count_in("Telegram (53)", "Telegram"), 53);
        for t in ["report (2)", "WhatsApp", "(draft) x", "(3)", "(12345) x", "() x", ""] {
            assert_eq!(count_in(t, "Telegram"), 0, "{t}");
        }
        assert_eq!(name_from("Minecraft 1.21.1 - Singleplayer"), "Minecraft 1.21.1");
        assert_eq!(name_from("(4) Čet | Posao"), "Čet");
        assert_eq!(name_from(" - "), "-");
        assert_eq!(name_from("(beta) Igra"), "(beta) Igra");
    }

    #[test]
    fn a_web_app_is_not_its_browser() {
        let mut a = Apps::new();
        a.set_index(vec![ix("Chrome", "Google Chrome", Some("C:\\p\\chrome.exe")), ix("Chrome._crx_wa", "WhatsApp", Some("C:\\p\\chrome_proxy.exe")), ix("Valve.Steam.Client", "Steam", Some("C:\\p\\steam.exe"))]);
        let chrome = json!({"id": "browser", "name": "Google Chrome", "match": ["chrome.exe"]});
        let wa = a.pin_index("Chrome._crx_wa").unwrap();
        let steam = json!({"id": "s", "name": "Steam", "match": ["steam.exe"]});
        let r1 = run("exe:chrome", "chrome.exe", "", false, vec![w(1, "chrome.exe", "Chrome", "(2) video")]);
        let r2 = run("aumid:chrome._crx_wa", "chrome.exe", "Chrome._crx_wa", true, vec![w(2, "chrome.exe", "Chrome._crx_wa", "WhatsApp")]);
        assert!(a.matches(&chrome, &r1) && !a.matches(&chrome, &r2) && a.matches(&wa, &r2) && !a.matches(&wa, &r1));
        // a game in Java is not "Java", and one without an id matches nothing
        assert!(!a.matches(&json!({"id": "j", "match": ["javaw.exe"]}), &run("host:3", "javaw.exe", "", true, vec![])));
        // Steam's windows come from a helper; their id says whose they are
        assert_eq!(a.alias_id(&w(4, "steamwebhelper.exe", "Valve.Steam.Client", "Steam")).as_deref(), Some("C:\\p\\steam.exe"));
        assert_eq!(a.alias_id(&w(4, "chrome.exe", "Chrome", "x")), None);
        assert_eq!(a.app_name(&w(2, "chrome.exe", "Chrome._crx_wa", "x")), "WhatsApp");
        assert_eq!(a.app_name(&w(5, "javaw.exe", "", "Minecraft 1.21 - Singleplayer")), "Minecraft 1.21");
        assert_eq!(a.app_name(&w(6, "explorer.exe", "Microsoft.Windows.Explorer", "Downloads")), "Finder");
        // the Dock: counts, progress, a call for attention
        a.running = vec![r1, r2];
        a.running[1].count = 1200;
        a.tasks.insert(1, Task { value: Some(0.5), state: 2, badge: Some(std::sync::Arc::new((1, 1, vec![0; 4]))) });
        a.calls.insert(2);
        a.missing.insert("s".into());
        let d = a.dock_model(&[chrome, wa, steam]);
        assert_eq!(d.len(), 3);
        assert!(d[0].running && d[0].progress == Some((0.5, 2)) && d[0].mark.is_none() && !d[0].calls);
        assert!(d[1].running && d[1].badge == "999+" && d[1].calls);
        assert!(!d[2].running && d[2].missing);
        assert_eq!(a.window_for_id("chrome").map(|h| h.0 as isize), Some(1));
        assert_eq!(a.window_for_id("Chrome._crx_wa").map(|h| h.0 as isize), Some(2));
        assert!(a.window_for_id("").is_none() && a.window_for_id("nobody").is_none());
        assert_eq!(a.pin_running("aumid:chrome._crx_wa").unwrap()["launch"]["value"], "Chrome._crx_wa");
    }

    #[test]
    fn dragged_icons_keep_their_place() {
        let pin = |i: &str| json!({ "id": i });
        let row = |s: &str| s.split(' ').map(|x| x.to_string()).collect::<Vec<_>>();
        let ids = |v: Vec<Value>| v.iter().map(|p| p["id"].as_str().unwrap().to_string()).collect::<Vec<_>>().join(" ");
        let pins = || vec![pin("a"), pin("b"), pin("c")];
        assert_eq!(ids(order_pins(pins(), &row("b c a run:x"), "a", None)), "b c a");
        // a running app among the pinned ones is kept, behind them it is not
        assert_eq!(ids(order_pins(pins(), &row("a run:x b c"), "run:x", Some(pin("pin:x")))), "a pin:x b c");
        assert_eq!(ids(order_pins(pins(), &row("a b c run:x run:y"), "run:x", Some(pin("pin:x")))), "a b c");
        // a pin that came in the meantime is not lost
        assert_eq!(ids(order_pins(vec![pin("a"), pin("new"), pin("b")], &row("b a"), "a", None)), "b a new");
    }

    #[test]
    fn an_item_knows_its_program() {
        let mut a = Apps::new();
        a.set_index(vec![ix("Chrome", "Google Chrome", Some("C:\\p\\chrome.exe")), ix("Shop!App", "Shop", None)]);
        let pins = [json!({"id": "browser", "launch": {"type": "path", "value": "C:\\p\\chrome.exe"}, "match": ["chrome.exe"]}), a.pin_index("Shop!App").unwrap()];
        assert_eq!(a.app_ids(&pins, "browser"), ["Chrome"]);
        assert_eq!(a.exe_of(&pins, "browser"), "C:\\p\\chrome.exe");
        let shop = pins[1]["id"].as_str().unwrap();
        assert_eq!(a.app_ids(&pins, shop), ["Shop!App"]);
        assert_eq!(a.exe_of(&pins, shop), "");
        assert!(a.app_ids(&pins, "nobody").is_empty() && a.exe_of(&pins, "nobody").is_empty());
        assert_eq!(a.admin_spec(&pins, "browser"), Some(("C:\\p\\chrome.exe".into(), String::new())));
        assert_eq!(a.start_spec(&pins, shop).unwrap()["type"], "appid");
        assert_eq!(a.admin_spec(&pins, shop), None, "Windows does not start Store apps that way");
        let ours = [json!({"id": "launchpad", "launch": {"type": "internal", "value": "launchpad"}})];
        assert_eq!(a.start_spec(&ours, "launchpad"), None);
        a.running = vec![run("host:7", "javaw.exe", "", true, vec![w(7, "javaw.exe", "", "Game")])];
        assert_eq!(a.exe_of(&pins, "run:host:7"), "", "a game in Java does not open files with java");
        assert!(!a.open_with(&pins, "run:host:7", &["C:\\x.txt".into()]));
    }

    #[test]
    fn pins_follow_their_program() {
        let root = std::env::temp_dir().join(format!("macdesktop-pins-{}", std::process::id()));
        let r = root.to_string_lossy().to_string();
        for d in ["app-1.0.9", "app-1.0.10", "app-1.0.2"] {
            std::fs::create_dir_all(root.join("Chat").join(d)).unwrap();
        }
        std::fs::write(root.join("Chat\\app-1.0.9\\Chat.exe"), b"x").unwrap();
        std::fs::write(root.join("Chat\\app-1.0.10\\Chat.exe"), b"x").unwrap();
        std::fs::write(root.join("Tool.exe"), b"x").unwrap();
        let pin = |v: String| json!({"id": "pin:x", "name": "Chat", "iconSrc": "old", "launch": {"type": "path", "value": v}, "match": ["chat.exe"]});
        let none = |_: &str| false;
        assert_eq!(mend(&pin(format!("{r}\\Tool.exe")), &[], &none), Mend::Fine);
        // the update took the old folder away: the newest one that has the program
        let Mend::Fixed(v) = mend(&pin(format!("{r}\\Chat\\app-1.0.1\\Chat.exe")), &[], &none) else { panic!() };
        assert_eq!(v["launch"]["value"], format!("{r}\\Chat\\app-1.0.10\\Chat.exe"));
        assert_eq!(v["iconSrc"], v["launch"]["value"]);
        // installed again elsewhere: the Start menu has it
        let ix2 = [ix("Other", "Else", Some("C:\\none\\else.exe")), ix("New.Chat", "chat", Some(&format!("{r}\\Tool.exe")))];
        let Mend::Fixed(v) = mend(&pin(format!("{r}\\gone\\Chat.exe")), &ix2, &none) else { panic!() };
        assert_eq!(v["launch"], json!({"type": "appid", "value": "New.Chat"}));
        // gone; and before the Start menu is read nothing is called gone
        assert_eq!(mend(&pin(format!("{r}\\gone\\Chat.exe")), &ix2[..1], &none), Mend::Missing);
        assert_eq!(mend(&pin(format!("{r}\\gone\\Chat.exe")), &[], &none), Mend::Fine);
        // what is not a file of its own is Windows' business; an unplugged drive too
        for l in [json!({"type": "uri", "value": "mailto:"}), json!({"type": "path", "value": "chrome"}), json!({"type": "internal", "value": "launchpad"}), json!({"type": "path", "value": "Q:\\x\\y.exe"})] {
            assert_eq!(mend(&json!({"id": "a", "name": "A", "launch": l}), &ix2, &none), Mend::Fine);
        }
        let store = json!({"id": "b", "name": "B", "launch": {"type": "appid", "value": "B!App"}});
        assert_eq!(mend(&store, &ix2, &|_| true), Mend::Fine);
        assert_eq!(mend(&store, &ix2, &none), Mend::Missing);
        assert_eq!(version_dir("app-1.0.9157").map(|v| v.1), Some(vec![1, 0, 9157]));
        assert!(version_dir("bin").is_none() && version_dir("Program Files (x86)").is_none() && version_dir("v2").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
