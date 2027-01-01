// The menu a program puts on its taskbar button: its tasks ("New Incognito Window"), lists of
// its own ("Recent Folders") and the documents it opened last. With the taskbar hidden the
// Dock's menu shows them. Windows keeps the first two in files named after a checksum of the
// program's AppUserModelID; the documents come from Windows itself, which leaves them out
// when the owner switched recent files off.
use std::sync::mpsc::channel;
use std::time::Duration;

use windows::core::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::*;

use super::win;
use crate::util::{from_pwstr, from_wide, WStr};

const LINK: [u8; 16] = [1, 0x14, 2, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46];
const TITLE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9), pid: 2 };
const END: u32 = 0xBABF_FBAB;
/// Entries of one list in the menu.
const MOST: usize = 7;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub title: String,
    /// a program with its arguments and folder, or a document
    pub target: String,
    pub args: String,
    pub dir: String,
    pub document: bool,
    /// "Run as Administrator": its link asks for it
    pub admin: bool,
}

/// One list; without a name it is the program's tasks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub name: String,
    pub list: Vec<Entry>,
}

enum Part {
    Named(String, Vec<Entry>),
    Known(u32),
    Tasks(Vec<Entry>),
}

/// CRC-64 of the id in capitals: what Windows calls the file.
fn hash(id: &str) -> u64 {
    let mut c = u64::MAX;
    for b in id.to_uppercase().encode_utf16().flat_map(|u| u.to_le_bytes()) {
        c ^= b as u64;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0x92C6_4265_D321_39A4 } else { c >> 1 };
        }
    }
    c
}

struct Reader(IStream);
impl Reader {
    fn bytes(&self, n: usize) -> Option<Vec<u8>> {
        let mut v = vec![0u8; n];
        let mut got = 0u32;
        unsafe { self.0.Read(v.as_mut_ptr() as *mut _, n as u32, Some(&mut got)) }.ok().ok()?;
        (got as usize == n).then_some(v)
    }
    fn u16(&self) -> Option<u16> {
        self.bytes(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&self) -> Option<u32> {
        self.bytes(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// "@shell32.dll,-123" is a text inside a file.
fn plain(s: String) -> String {
    if !s.starts_with('@') {
        return s;
    }
    let mut b = [0u16; 512];
    match unsafe { SHLoadIndirectString(WStr::new(&s).pcwstr(), &mut b, None) } {
        Ok(()) => from_wide(&b),
        Err(_) => String::new(),
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn ExpandEnvironmentStringsW(src: PCWSTR, dst: *mut u16, n: u32) -> u32;
}

fn expand(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let mut b = [0u16; 1024];
    let n = unsafe { ExpandEnvironmentStringsW(WStr::new(s).pcwstr(), b.as_mut_ptr(), b.len() as u32) };
    if n > 0 && n as usize <= b.len() { from_wide(&b) } else { s.to_string() }
}

fn stem(path: &str) -> String {
    let f = path.trim_end_matches('\\').rsplit('\\').next().unwrap_or(path);
    f.rsplit_once('.').map(|x| x.0).filter(|s| !s.is_empty()).unwrap_or(f).to_string()
}

unsafe fn title_of(l: &IShellLinkW) -> Option<String> {
    let s: IPropertyStore = l.cast().ok()?;
    let mut v = s.GetValue(&TITLE).ok()?;
    let t = if v.is_empty() { String::new() } else { PropVariantToStringAlloc(&v).map(|p| from_pwstr(p)).unwrap_or_default() };
    let _ = PropVariantClear(&mut v);
    Some(plain(t)).filter(|t| !t.is_empty())
}

/// None: a separator, or something that is not a file.
unsafe fn entry_of(l: &IShellLinkW) -> Option<Entry> {
    let mut b = [0u16; 2048];
    l.GetPath(&mut b, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32).ok()?;
    let target = expand(&from_wide(&b));
    if target.is_empty() {
        return None;
    }
    let mut a = vec![0u16; 8192];
    let args = l.GetArguments(&mut a).map(|_| from_wide(&a)).unwrap_or_default();
    b = [0; 2048];
    let dir = l.GetWorkingDirectory(&mut b).map(|_| expand(&from_wide(&b))).unwrap_or_default();
    let title = title_of(l).or_else(|| {
        let mut d = [0u16; 1024];
        l.GetDescription(&mut d).ok().map(|_| from_wide(&d)).filter(|s| !s.is_empty())
    });
    let admin = l.cast::<IShellLinkDataList>().and_then(|d| d.GetFlags()).is_ok_and(|f| f & SLDF_RUNAS_USER.0 as u32 != 0);
    Some(Entry { title: title.unwrap_or_else(|| stem(&target)), target, args, dir, document: false, admin })
}

fn parse(data: &[u8]) -> Vec<Part> {
    let mut out = vec![];
    let Some(st) = (unsafe { SHCreateMemStream(Some(data)) }) else { return out };
    let r = Reader(st);
    let link = || -> Option<Option<Entry>> {
        // (anything else has a length only its own class knows)
        if r.bytes(16)? != LINK {
            return None;
        }
        unsafe {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            l.cast::<IPersistStream>().ok()?.Load(&r.0).ok()?;
            Some(entry_of(&l))
        }
    };
    let mut go = || -> Option<()> {
        if r.u32()? != 2 {
            return None;
        }
        let n = r.u32()?;
        r.u32()?;
        for _ in 0..n.min(32) {
            let kind = r.u32()?;
            if kind == 1 {
                out.push(Part::Known(r.u32()?));
            } else if kind == 0 || kind == 2 {
                let name = if kind == 0 {
                    let n = r.u16()? as usize;
                    let b = r.bytes(n * 2)?;
                    plain(String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()))
                } else {
                    String::new()
                };
                let n = r.u32()?;
                let mut list = vec![];
                for _ in 0..n.min(300) {
                    list.extend(link()?);
                }
                out.push(if kind == 0 { Part::Named(name, list) } else { Part::Tasks(list) });
            } else {
                return None;
            }
            if r.u32()? != END {
                return None;
            }
        }
        Some(())
    };
    go();
    out
}

/// What Windows remembers the program opened, the newest (or most used) first.
fn documents(id: &str, kind: APPDOCLISTTYPE) -> Vec<Entry> {
    let mut out = vec![];
    unsafe {
        let Ok(l) = CoCreateInstance::<_, IApplicationDocumentLists>(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER) else { return out };
        if l.SetAppID(WStr::new(id).pcwstr()).is_err() {
            return out;
        }
        let Ok(a) = l.GetList::<IObjectArray>(kind, MOST as u32) else { return out };
        for i in 0..a.GetCount().unwrap_or(0) {
            if let Ok(s) = a.GetAt::<IShellItem>(i) {
                let name = |k| s.GetDisplayName(k).map(|p| from_pwstr(p)).unwrap_or_default();
                let target = name(SIGDN_FILESYSPATH);
                if !target.is_empty() {
                    out.push(Entry { title: name(SIGDN_NORMALDISPLAY), target, document: true, ..Default::default() });
                }
            } else if let Ok(l) = a.GetAt::<IShellLinkW>(i) {
                out.extend(entry_of(&l));
            }
        }
    }
    out
}

/// The menu of the first of `ids` that has one.
pub fn read(ids: &[String]) -> Vec<Group> {
    let dir = format!("{}\\Microsoft\\Windows\\Recent\\CustomDestinations", std::env::var("APPDATA").unwrap_or_default());
    for id in ids {
        let own = std::fs::read(format!("{dir}\\{:x}.customDestinations-ms", hash(id))).map(|b| parse(&b)).unwrap_or_default();
        let (mut groups, mut tasks) = (vec![], vec![]);
        if own.is_empty() {
            groups.push(Group { name: "Recent".into(), list: documents(id, ADLT_RECENT) });
        }
        for p in own {
            match p {
                Part::Named(name, list) => groups.push(Group { name, list }),
                Part::Known(1) => groups.push(Group { name: "Frequent".into(), list: documents(id, ADLT_FREQUENT) }),
                Part::Known(_) => groups.push(Group { name: "Recent".into(), list: documents(id, ADLT_RECENT) }),
                Part::Tasks(l) => tasks = l,
            }
        }
        groups.push(Group { name: String::new(), list: tasks });
        groups.retain_mut(|g| {
            g.list.truncate(MOST + if g.name.is_empty() { 3 } else { 0 });
            !g.list.is_empty()
        });
        if !groups.is_empty() {
            return groups;
        }
    }
    vec![]
}

/// `read`, but the menu does not wait long for a slow disk.
pub fn quick(ids: Vec<String>) -> Vec<Group> {
    if ids.is_empty() {
        return vec![];
    }
    let (tx, rx) = channel();
    let _ = std::thread::Builder::new().name("jump".into()).stack_size(512 * 1024).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let g = read(&ids);
        CoUninitialize();
        let _ = tx.send(g);
    });
    rx.recv_timeout(Duration::from_millis(200)).unwrap_or_default()
}

/// Do what an entry says; a document opens with `app`, a program's file or a Store app's id.
/// Never with what Windows would do with it: that runs a script someone only wants to edit.
pub fn open(e: &Entry, app: &str) {
    if e.admin {
        win::open_as_admin(&e.target, &e.args);
    } else if !e.document {
        win::open_in(&e.target, &e.args, &e.dir);
    } else if app.to_lowercase().ends_with(".exe") {
        win::open_in(app, &win::quoted(&e.target), "");
    } else if app.contains('!') {
        win::open_in_store_app(app, std::slice::from_ref(&e.target));
    } else {
        win::explorer(&format!("/select,{}", win::quoted(&e.target)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn com() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
    }

    /// A link as a program would put it there, with its class in front.
    fn link(path: &str, args: &str, title: &str) -> Vec<u8> {
        unsafe {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            l.SetPath(WStr::new(path).pcwstr()).unwrap();
            l.SetArguments(WStr::new(args).pcwstr()).unwrap();
            l.SetDescription(WStr::new(title).pcwstr()).unwrap();
            let st = SHCreateMemStream(None).unwrap();
            l.cast::<IPersistStream>().unwrap().Save(&st, true).unwrap();
            let mut n = 0u64;
            st.Seek(0, STREAM_SEEK_END, Some(&mut n)).unwrap();
            st.Seek(0, STREAM_SEEK_SET, None).unwrap();
            let mut v = LINK.to_vec();
            v.extend(Reader(st).bytes(n as usize).unwrap());
            v
        }
    }

    #[test]
    fn file_names() {
        assert_eq!(format!("{:x}", hash("Chrome")), "5d696d521de238c3");
        assert_eq!(format!("{:x}", hash("microsoft.windows.explorer")), "f01b4d95cf55d32a");
        assert_eq!(stem("C:\\a\\Izvještaj v1.2.docx"), "Izvještaj v1.2");
        assert_eq!(stem("D:\\"), "D:");
        assert_eq!(expand("%SystemRoot%\\x").to_lowercase(), "c:\\windows\\x");
    }

    #[test]
    fn reads_what_a_program_wrote() {
        com();
        let u = |n: u32| n.to_le_bytes();
        let mut f = [u(2), u(3), u(0)].concat();
        // "Mape": one link
        f.extend(u(0));
        f.extend(4u16.to_le_bytes());
        f.extend("Mape".encode_utf16().flat_map(|c| c.to_le_bytes()));
        f.extend(u(1));
        f.extend(link("C:\\Windows\\notepad.exe", "\"C:\\a b\\č.txt\"", "Bilješke"));
        f.extend(u(END));
        f.extend([u(1), u(2), u(END)].concat());
        f.extend([u(2), u(2)].concat());
        f.extend(link("%SystemRoot%\\explorer.exe", "/n", "New Window"));
        f.extend(link("C:\\Windows\\write.exe", "", ""));
        f.extend(u(END));
        let p = parse(&f);
        assert_eq!(p.len(), 3);
        let Part::Named(n, l) = &p[0] else { panic!() };
        assert_eq!((n.as_str(), l.len()), ("Mape", 1));
        assert_eq!((l[0].title.as_str(), l[0].args.as_str()), ("Bilješke", "\"C:\\a b\\č.txt\""));
        assert!(matches!(p[1], Part::Known(2)));
        let Part::Tasks(t) = &p[2] else { panic!() };
        assert_eq!(t.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["New Window", "write"]);
        assert!(t[0].target.to_lowercase().ends_with("\\windows\\explorer.exe") && !t[0].target.contains('%'));
        // cut short or wrong: what was whole, and no panic
        for n in [0, 3, 11, 30, 200] {
            assert!(parse(&f[..n]).len() < 3);
        }
        assert_eq!(parse(&f[..f.len() - 4]).len(), 3);
        assert!(parse(&[2, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 9, 0, 0, 0]).is_empty());
    }

    /// `cargo test live_jump -- --ignored --nocapture`: counts only, no names.
    #[test]
    #[ignore]
    fn live_jump() {
        com();
        for id in ["Chrome", "Valve.Steam.Client", "Microsoft.VisualStudioCodeInsiders", "Microsoft.Windows.Explorer"] {
            let t = std::time::Instant::now();
            let g = quick(vec![id.to_string()]);
            println!("{id}: {:?} in {} ms", g.iter().map(|g| (g.list.len(), g.list.iter().filter(|e| e.document).count())).collect::<Vec<_>>(), t.elapsed().as_millis());
        }
    }
}
