// The app index (what the Start menu lists), names, running apps grouped per app, the
// Dock's model and pins. Icons are in sys::icons.
use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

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
    pub windows: Vec<AppWin>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DockItem {
    pub id: String,
    pub name: String,
    pub svg: Option<String>,
    pub icon_src: Option<String>,
    pub running: bool,
    pub pinned: bool,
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
}

impl Apps {
    pub fn new() -> Apps {
        let names: HashMap<String, String> = std::fs::read_to_string(crate::util::data_dir().join("names.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Apps { index: vec![], by_appid: HashMap::new(), by_exe: HashMap::new(), running: vec![], running_sig: String::new(), names, names_dirty: false, alias: HashMap::new(), trash_full: false }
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

    pub fn app_name(&mut self, w: &AppWin) -> String {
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
            if w.aumid.is_empty() {
                if let Some(a) = self.alias_exe(&w.exe.clone(), &w.base.clone()) {
                    w.base = base_of(&a);
                    w.exe = a;
                }
            }
            let key = if !w.aumid.is_empty() { format!("aumid:{}", lower(&w.aumid)) } else { format!("exe:{}", lower(&w.exe)) };
            if let Some(g) = groups.iter_mut().find(|g| g.key == key) {
                g.windows.push(w);
                continue;
            }
            let idx = (if w.aumid.is_empty() { None } else { self.by_appid.get(&lower(&w.aumid)) }).or_else(|| self.by_exe.get(&lower(&w.exe))).copied();
            let name = self.app_name(&w);
            let icon_src = match idx {
                Some(i) => self.index[i].icon_src.clone(),
                None if !w.aumid.is_empty() => format!("shell:AppsFolder\\{}", w.aumid),
                None => w.exe.clone(),
            };
            groups.push(Running { key, exe: w.exe.clone(), base: w.base.clone(), aumid: w.aumid.clone(), name, icon_src, windows: vec![w] });
        }
        self.save_names();
        let sig: String = groups.iter().map(|g| format!("{}|{}|{};", g.key, g.name, g.windows.len())).collect();
        self.running = groups;
        if sig != self.running_sig {
            self.running_sig = sig;
            return true;
        }
        false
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
            items.push(DockItem {
                id: p["id"].as_str().unwrap_or("").into(),
                name: clean_name(p["name"].as_str().unwrap_or("")),
                icon_src: if svg.is_some() { None } else { p["iconSrc"].as_str().map(|s| s.to_string()) },
                svg,
                running: !rs.is_empty(),
                pinned: true,
            });
        }
        for r in &self.running {
            if used.contains(&r.key) {
                continue;
            }
            items.push(DockItem { id: format!("run:{}", r.key), name: r.name.clone(), svg: None, icon_src: Some(r.icon_src.clone()), running: true, pinned: false });
        }
        items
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
        let wins: Vec<HWND> = rs.iter().flat_map(|r| r.windows.iter().map(|w| w.hwnd)).filter(|&h| win::alive(h)).collect();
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
        "appid" => win::launch_appid(v),
        "explorer" => {
            let args: Vec<String> = spec["args"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
            win::explorer(&args.join(" "));
        }
        _ => {}
    }
}

fn first_existing(c: &[String]) -> Option<String> {
    c.iter().find(|p| std::path::Path::new(p).exists()).cloned()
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
