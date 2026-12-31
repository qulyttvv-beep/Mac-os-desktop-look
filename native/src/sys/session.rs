// Signing in and out, and what has to outlive the app:
//   facts            when the user signed in, whether Windows is locked, remote, safe mode
//   start_at_login   a scheduled task of this user (Windows holds the Run list back a minute)
//   ask_hello, lock_windows   Windows Hello and the real lock, for ui/lock.rs
//   guard            a tiny process that brings the taskbar and the app back when the app dies
//                    or hangs, and locks Windows first when that happens behind the lock screen
//   set_lock_picture the picture of Windows' own lock screen
// Nothing here weakens Windows: the real lock stays as it is, and whatever goes wrong ends there.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::sys::win;
use crate::util::{data_dir, log_once, WStr};

/// A test or a preview runs with a data folder of its own: it must not touch what belongs to
/// the user's Windows (scheduled tasks, the lock screen's picture).
pub fn sandbox() -> bool {
    std::env::var_os("MACDESKTOP_DATA").is_some()
}

// ------------------------------------------------------------------ session facts
/// What Windows knows about this session.
#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    /// when the user signed in, and now (100 ns since 1601)
    pub logon: i64,
    pub now: i64,
    pub locked: Option<bool>,
}
impl Facts {
    pub fn since_logon(&self) -> f64 {
        (self.now - self.logon) as f64 / 1e7
    }
}

pub fn facts() -> Option<Facts> {
    unsafe {
        let mut p = PWSTR::null();
        let mut n = 0u32;
        WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut p, &mut n).ok()?;
        let r = if n as usize >= std::mem::size_of::<WTSINFOEXW>() && (*(p.0 as *const WTSINFOEXW)).Level == 1 {
            let d = &(*(p.0 as *const WTSINFOEXW)).Data.WTSInfoExLevel1;
            let locked = match d.SessionFlags as u32 {
                WTS_SESSIONSTATE_LOCK => Some(true),
                WTS_SESSIONSTATE_UNLOCK => Some(false),
                _ => None,
            };
            Some(Facts { logon: d.LogonTime, now: d.CurrentTime, locked })
        } else {
            None
        };
        WTSFreeMemory(p.0 as _);
        r
    }
}
/// Is the real Windows lock up? None = Windows did not say.
pub fn windows_locked() -> Option<bool> {
    facts().and_then(|f| f.locked)
}
pub fn remote() -> bool {
    unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 }
}
pub fn safe_mode() -> bool {
    unsafe { GetSystemMetrics(SM_CLEANBOOT) != 0 }
}
/// The user is signing out or the PC is going down.
pub fn ending() -> bool {
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}
/// Explorer has its taskbar and its desktop up: at an early start the app can be faster.
pub fn shell_ready() -> bool {
    crate::sys::tray::explorer().is_some() && unsafe { !GetShellWindow().is_invalid() }
}

fn reg_dword(root: HKEY, path: &str, name: &str) -> Option<u32> {
    let (p, n) = (WStr::new(path), WStr::new(name));
    let (mut v, mut len) = (0u32, 4u32);
    unsafe { RegGetValueW(root, p.pcwstr(), n.pcwstr(), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as _), Some(&mut len)) }.is_ok().then_some(v)
}

// ------------------------------------------------------------------ other processes of ours
/// A process we started; its handle is closed with it.
pub struct Proc {
    h: isize,
    pub pid: u32,
}
impl Proc {
    pub fn handle(&self) -> HANDLE {
        HANDLE(self.h as *mut _)
    }
    pub fn running(&self) -> bool {
        unsafe { WaitForSingleObject(self.handle(), 0) == WAIT_TIMEOUT }
    }
}
impl Drop for Proc {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle());
        }
    }
}

/// Start this program once more with other arguments (a helper, or the app again) without
/// the busy pointer a starting program usually shows. `desktop` is for tests: where its
/// windows open; normally they open where ours do.
pub fn spawn(args: &str, desktop: Option<&str>) -> Option<Proc> {
    let exe = std::env::current_exe().ok()?;
    let app = WStr::new(&exe.to_string_lossy());
    let mut line = WStr::new(&format!("\"{}\" {args}", exe.display()));
    let dir = WStr::new(&crate::util::exe_dir().to_string_lossy());
    let mut desk = desktop.map(WStr::new);
    unsafe {
        let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, dwFlags: STARTF_FORCEOFFFEEDBACK, lpDesktop: desk.as_mut().map(|d| d.pwstr()).unwrap_or(PWSTR::null()), ..Default::default() };
        let mut pi = PROCESS_INFORMATION::default();
        CreateProcessW(app.pcwstr(), Some(line.pwstr()), None, None, false, PROCESS_CREATION_FLAGS(0), None, dir.pcwstr(), &si, &mut pi).ok()?;
        let _ = CloseHandle(pi.hThread);
        Some(Proc { h: pi.hProcess.0 as isize, pid: pi.dwProcessId })
    }
}

/// A small piece of memory two processes share by name. It starts zeroed and lives as long
/// as one of them holds it.
pub struct Shared<T: 'static> {
    pub it: &'static T,
    map: isize,
}
impl<T> Shared<T> {
    /// `T` must be made of atomics (all zero is its first state).
    pub fn create(name: &str) -> Option<Shared<T>> {
        let n = WStr::new(name);
        unsafe {
            use windows::Win32::System::Memory::*;
            let h = CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, std::mem::size_of::<T>() as u32, n.pcwstr()).ok()?;
            Self::view(h)
        }
    }
    pub fn open(name: &str) -> Option<Shared<T>> {
        let n = WStr::new(name);
        unsafe {
            use windows::Win32::System::Memory::*;
            let h = OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, n.pcwstr()).ok()?;
            Self::view(h)
        }
    }
    unsafe fn view(h: HANDLE) -> Option<Shared<T>> {
        use windows::Win32::System::Memory::*;
        let v = MapViewOfFile(h, FILE_MAP_ALL_ACCESS, 0, 0, std::mem::size_of::<T>());
        if v.Value.is_null() {
            let _ = CloseHandle(h);
            return None;
        }
        Some(Shared { it: &*(v.Value as *const T), map: h.0 as isize })
    }
}
// the view stays mapped for the life of the process: `it` may be used by any thread then
impl<T> Drop for Shared<T> {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(HANDLE(self.map as *mut _));
        }
    }
}

// ------------------------------------------------------------------ the start at logon
/// The user's own security id: the task's trigger and principal name it, so that an ordinary
/// user may register the task.
fn own_sid() -> Option<(String, u32)> {
    unsafe {
        let mut tok = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok).ok()?;
        let mut buf = [0u64; 32]; // aligned for TOKEN_USER; a SID is 68 bytes at most
        let mut n = 0u32;
        let ok = GetTokenInformation(tok, TokenUser, Some(buf.as_mut_ptr() as _), std::mem::size_of_val(&buf) as u32, &mut n).is_ok();
        let _ = CloseHandle(tok);
        if !ok {
            return None;
        }
        let sid = (*(buf.as_ptr() as *const TOKEN_USER)).User.Sid;
        let auth = (*GetSidIdentifierAuthority(sid)).Value.iter().fold(0u64, |a, b| a << 8 | *b as u64);
        let count = *GetSidSubAuthorityCount(sid) as u32;
        let mut s = format!("S-1-{auth}");
        let mut last = 0;
        for i in 0..count {
            last = *GetSidSubAuthority(sid, i);
            s += &format!("-{last}");
        }
        Some((s, last))
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
fn unesc(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}
fn tag(xml: &str, name: &str) -> Option<String> {
    let a = xml.find(&format!("<{name}>"))? + name.len() + 2;
    let b = xml[a..].find(&format!("</{name}>"))? + a;
    Some(unesc(xml[a..b].trim()))
}

/// The task: at the sign-in of this user only, with the user's ordinary rights, on battery
/// too, never stopped, one at a time, at normal priority (the default, 7, would also slow
/// down the app's disk reads and memory).
fn task_xml(sid: &str, exe: &str, args: &str, dir: &str, on: bool) -> String {
    let (exe, args, dir) = (esc(exe), esc(args), esc(dir));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Author>Mac Desktop</Author><Description>Starts Mac Desktop when you sign in. Turn it off in Mac Desktop's own settings.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>false</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>{on}</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <DisallowStartOnRemoteAppSession>false</DisallowStartOnRemoteAppSession>
    <UseUnifiedSchedulingEngine>true</UseUnifiedSchedulingEngine>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>{args}</Arguments><WorkingDirectory>{dir}</WorkingDirectory></Exec></Actions>
</Task>"#
    )
}
/// The registered task already does what `task_xml` asks for. A task the user switched off in
/// Task Scheduler stays off: only what it starts counts.
fn task_right(xml: &str, exe: &str, args: &str) -> bool {
    let same = |t: &str, v: &str| tag(xml, t).is_some_and(|x| x.trim_matches('"').eq_ignore_ascii_case(v));
    same("Command", exe) && same("Arguments", args) && same("Priority", "4") && same("ExecutionTimeLimit", "PT0S")
}

const TASK: &str = "Mac Desktop start";
const NOT_FOUND: HRESULT = HRESULT(0x80070002u32 as i32);

unsafe fn tasks() -> Result<windows::Win32::System::TaskScheduler::ITaskFolder> {
    use windows::Win32::System::TaskScheduler::*;
    use windows::Win32::System::Variant::VARIANT;
    let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
    let e = VARIANT::default();
    s.Connect(&e, &e, &e, &e)?;
    s.GetFolder(&BSTR::from("\\"))
}
unsafe fn task_set(name: &str, xml: &str) -> Result<()> {
    use windows::Win32::System::TaskScheduler::*;
    use windows::Win32::System::Variant::VARIANT;
    let e = VARIANT::default();
    tasks()?.RegisterTask(&BSTR::from(name), &BSTR::from(xml), TASK_CREATE_OR_UPDATE.0, &e, &e, TASK_LOGON_INTERACTIVE_TOKEN, &e)?;
    Ok(())
}
/// The XML of a task, None if there is none.
unsafe fn task_get(name: &str) -> Result<Option<String>> {
    match tasks()?.GetTask(&BSTR::from(name)) {
        Ok(t) => Ok(Some(t.Xml()?.to_string())),
        Err(e) if e.code() == NOT_FOUND => Ok(None),
        Err(e) => Err(e),
    }
}
unsafe fn task_delete(name: &str) -> Result<()> {
    match tasks()?.DeleteTask(&BSTR::from(name), 0) {
        Err(e) if e.code() != NOT_FOUND => Err(e),
        _ => Ok(()),
    }
}

/// Start with Windows, without the minute the Run list waits: "<exe> --login" as a scheduled
/// task of this user. Call it whenever the setting is applied: it works on a thread of its
/// own, writes only when something is different, and a refusal is only logged (the Run entry
/// stays as the way in).
pub fn start_at_login(on: bool) {
    static LAST: AtomicU8 = AtomicU8::new(0);
    let v = 1 + on as u8;
    if LAST.swap(v, SeqCst) == v || sandbox() {
        return;
    }
    let _ = std::thread::Builder::new().name("logon task".into()).stack_size(512 * 1024).spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let r = (|| -> Result<Option<&str>> {
            let (sid, rid) = own_sid().ok_or_else(|| Error::from(E_FAIL))?;
            // every user of the PC has the same list of tasks: the name must be this user's own
            let name = format!("{TASK} {rid}");
            let exe = std::env::current_exe().map_err(|_| Error::from(E_FAIL))?.to_string_lossy().into_owned();
            let have = task_get(&name)?;
            if !on {
                return Ok(if have.is_some() { task_delete(&name).map(|_| Some("removed"))? } else { None });
            }
            if have.is_some_and(|x| task_right(&x, &exe, "--login")) {
                return Ok(None);
            }
            task_set(&name, &task_xml(&sid, &exe, "--login", &crate::util::exe_dir().to_string_lossy(), true))?;
            Ok(Some("registered"))
        })();
        match r {
            Ok(Some(what)) => log!("[session] start at sign-in: task {what}"),
            Ok(None) => {}
            Err(e) => {
                LAST.store(0, SeqCst);
                log_once(&format!("[session] start at sign-in: {e} (the Run entry is still there)"));
            }
        }
        if com {
            CoUninitialize();
        }
    });
}

// ------------------------------------------------------------------ the real lock, Windows Hello
/// Lock Windows. It answers before the lock is up; whether it came is in windows_locked().
/// With a data folder of its own (tests, previews) the program never does this.
pub fn lock_windows() -> bool {
    if sandbox() {
        log!("[session] a test: Windows would be locked now");
        return false;
    }
    match unsafe { windows::Win32::System::Shutdown::LockWorkStation() } {
        Ok(_) => true,
        Err(e) => {
            log_once(&format!("[session] LockWorkStation: {e}"));
            false
        }
    }
}
/// A policy can take Win+L away; then nothing of ours may count on the real lock.
pub fn can_lock_windows() -> bool {
    let p = "Software\\Microsoft\\Windows\\CurrentVersion\\Policies\\System";
    reg_dword(HKEY_CURRENT_USER, p, "DisableLockWorkstation").unwrap_or(0) == 0 && reg_dword(HKEY_LOCAL_MACHINE, p, "DisableLockWorkstation").unwrap_or(0) == 0
}

/// What Windows Hello answered.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hello {
    Verified,
    Canceled,
    /// the camera or the reader is in use by another program
    Busy,
    /// not on this PC, not set up, or switched off by a policy
    Missing,
    TooMany,
    /// it could not be asked at all
    Failed,
}
fn hello_of(r: i32) -> Hello {
    match r {
        0 => Hello::Verified,
        1..=3 => Hello::Missing,
        4 => Hello::Busy,
        5 => Hello::TooMany,
        6 => Hello::Canceled,
        _ => Hello::Failed,
    }
}

static HELLO: AtomicU8 = AtomicU8::new(0);
/// Can Windows Hello be asked? None until probe_hello() has an answer.
pub fn hello_ready() -> Option<bool> {
    match HELLO.load(Relaxed) {
        0 => None,
        v => Some(v == 1),
    }
}
/// Find that out on a thread (nothing appears; the call can take a while after sign-in).
pub fn probe_hello() {
    let _ = std::thread::Builder::new().name("hello?".into()).stack_size(512 * 1024).spawn(|| unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let r = hello_available();
        HELLO.store(if r == Hello::Verified || r == Hello::Busy { 1 } else { 2 }, Relaxed);
        if com {
            CoUninitialize();
        }
    });
}
/// Verified = ready to be asked. Blocks: from a thread only.
fn hello_available() -> Hello {
    use windows::Security::Credentials::UI::*;
    UserConsentVerifier::CheckAvailabilityAsync().and_then(|o| o.join()).map(|a| hello_of(a.0)).unwrap_or(Hello::Failed)
}

/// The interop call returns any interface; this one ties it to the type the plain call has.
fn like<T>(_: fn(&HSTRING) -> Result<T>, r: Result<T>) -> Result<T> {
    r
}

/// A question to Windows Hello that is on the screen.
pub struct Asked {
    slot: Arc<Mutex<Option<Hello>>>,
    stop: Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>,
    off: Arc<AtomicBool>,
}
impl Asked {
    pub fn answer(&self) -> Option<Hello> {
        self.slot.lock().ok().and_then(|s| *s)
    }
    /// Take the dialog away; its answer is Canceled then. Never waits.
    pub fn cancel(&self) {
        self.off.store(true, SeqCst);
        if let Some(stop) = self.stop.lock().ok().and_then(|mut s| s.take()) {
            // a broker that hangs would hang this call too
            let _ = std::thread::Builder::new().name("hello off".into()).stack_size(256 * 1024).spawn(stop);
        }
    }
}

/// Ask the user to prove who they are, in Windows' own dialog over `owner`: this program
/// never sees the PIN. When the answer is there, `msg` is posted to `notify`.
pub fn ask_hello(owner: HWND, text: &str, notify: HWND, msg: u32) -> Asked {
    let a = Asked { slot: Arc::default(), stop: Arc::default(), off: Arc::default() };
    if sandbox() {
        // a test must not put a dialog on somebody's screen
        if let Ok(mut s) = a.slot.lock() {
            *s = Some(Hello::Failed);
        }
        return a;
    }
    let (slot, stop, off) = (a.slot.clone(), a.stop.clone(), a.off.clone());
    let (owner, notify, text) = (owner.0 as isize, notify.0 as isize, HSTRING::from(text));
    let started = std::thread::Builder::new().name("hello".into()).stack_size(512 * 1024).spawn(move || unsafe {
        use windows::Security::Credentials::UI::UserConsentVerifier;
        use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let r = (|| -> Result<Hello> {
            let it = windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
            let op = like(UserConsentVerifier::RequestVerificationAsync, it.RequestVerificationForWindowAsync(HWND(owner as *mut _), &text))?;
            let o = op.clone();
            if let Ok(mut s) = stop.lock() {
                *s = Some(Box::new(move || {
                    let _ = o.Cancel();
                }));
            }
            if off.load(SeqCst) {
                let _ = op.Cancel();
            }
            Ok(hello_of(op.join()?.0))
        })();
        let got = match r {
            Ok(h) => h,
            Err(_) if off.load(SeqCst) => Hello::Canceled,
            Err(e) => {
                log_once(&format!("[session] Windows Hello: {e}"));
                Hello::Failed
            }
        };
        if let Ok(mut s) = stop.lock() {
            *s = None;
        }
        if let Ok(mut s) = slot.lock() {
            *s = Some(got);
        }
        let _ = PostMessageW(Some(HWND(notify as *mut _)), msg, WPARAM(0), LPARAM(0));
        if com {
            CoUninitialize();
        }
    });
    if started.is_err() {
        if let Ok(mut s) = a.slot.lock() {
            *s = Some(Hello::Failed);
        }
    }
    a
}

/// The graphics driver was reset under `dev`: nothing drawn with it will appear again. The
/// app cannot go on then; see guard::restart.
pub fn gpu_lost(dev: &windows::Win32::Graphics::Direct3D11::ID3D11Device) -> bool {
    unsafe { dev.GetDeviceRemovedReason().is_err() }
}

// ------------------------------------------------------------------ the guard
/// The app hides the Windows taskbar, so when it dies or hangs nothing can be opened any
/// more. `MacDesktop.exe --guard <pid>` waits beside it (no GPU, no window that shows):
/// - the app ends without a goodbye: the taskbar comes back and the app is started again;
/// - the app hands over to a new copy of itself: nothing, unless that one does not come up;
/// - its message window does not answer for 30 s: it is ended and started again;
/// - the lock screen was up when that happened: Windows is locked before anything else, and
///   black windows of the guard's own, below the app's covers, leave nothing to be seen.
pub mod guard {
    use super::*;

    /// What the app tells its guard. All zero at first.
    #[repr(C)]
    struct Block {
        /// 1 = the app quits on purpose, 2 = it leaves its place to a new copy of itself
        bye: AtomicU32,
        /// that copy's process id if the app has started it already
        next: AtomicU32,
        /// the lock screen is up
        locked: AtomicU32,
        /// the lowest cover of the lock screen while black windows are wanted below it
        cover: AtomicU64,
        /// they are up
        black: AtomicU32,
        /// the guard's process id once it watches
        guard: AtomicU32,
        /// the state the taskbar had before the app hid it, plus one (0 = it did not)
        taskbar: AtomicU32,
    }
    fn name(pid: u32, what: &str) -> String {
        format!("Local\\MacDesktopGuard.{pid}{what}")
    }

    // -------------------------------------------------------------- the app's side
    struct App {
        block: Shared<Block>,
        wake: isize,
    }
    static APP: OnceLock<Option<App>> = OnceLock::new();
    static HELPER: Mutex<Option<Proc>> = Mutex::new(None);
    /// (starts so far, not again before)
    static TRIES: Mutex<(u32, f64)> = Mutex::new((0, 0.0));

    fn app() -> Option<&'static App> {
        APP.get_or_init(|| {
            let pid = std::process::id();
            let n = WStr::new(&name(pid, ".wake"));
            let wake = unsafe { CreateEventW(None, false, false, n.pcwstr()) }.ok()?.0 as isize;
            Some(App { block: Shared::create(&name(pid, ""))?, wake })
        })
        .as_ref()
    }
    fn block() -> Option<&'static Block> {
        APP.get().and_then(|a| a.as_ref()).map(|a| a.block.it)
    }
    /// How the taskbar was before the app hid it.
    fn tell_taskbar() {
        let was = win::TASKBAR_ORIGINAL.load(Relaxed);
        if let Some(b) = block() {
            b.taskbar.store(if was == u32::MAX { 0 } else { was + 1 }, Relaxed);
        }
    }
    fn tell(f: impl Fn(&Block)) {
        if let Some(Some(a)) = APP.get() {
            f(a.block.it);
            unsafe {
                let _ = SetEvent(HANDLE(a.wake as *mut _));
            }
        }
    }

    /// Start the guard for this process. Returns at once.
    pub fn start() {
        launch("");
    }
    pub(super) fn launch(more: &str) {
        if app().is_none() {
            log_once("[guard] no shared memory: the app runs without one");
            return;
        }
        tell_taskbar();
        if let Ok(mut t) = TRIES.lock() {
            t.0 += 1;
            t.1 = crate::util::now() + 5.0 * (1u32 << t.0.min(7)) as f64;
        }
        let args = format!("--guard {}{more}", std::process::id());
        let _ = std::thread::Builder::new().name("guard".into()).stack_size(256 * 1024).spawn(move || {
            let p = spawn(&args, None);
            if p.is_none() {
                log_once("[guard] could not be started");
            }
            if let Ok(mut h) = HELPER.lock() {
                *h = p;
            }
        });
    }
    /// The guard is there and watches.
    pub fn alive() -> bool {
        HELPER.lock().map(|h| h.as_ref().is_some_and(|p| p.running())).unwrap_or(false)
    }
    /// Once a second from the app: start the guard again if it is gone (less and less often),
    /// and tell it how the taskbar was.
    pub fn watch() {
        let Some(b) = block() else { return };
        tell_taskbar();
        if b.bye.load(SeqCst) == 0 && !alive() && TRIES.lock().map(|t| crate::util::now() >= t.1).unwrap_or(false) {
            b.guard.store(0, SeqCst);
            launch("");
        }
    }
    /// The lock screen is up (or not): from now on Windows is locked if the app dies.
    pub fn locked(on: bool) {
        tell(|b| b.locked.store(on as u32, SeqCst));
    }
    /// Black windows just below this one, the lowest cover of the lock screen; None = away.
    pub fn black(below: Option<HWND>) {
        tell(|b| b.cover.store(below.map(|h| h.0 as usize as u64).unwrap_or(0), SeqCst));
    }
    /// They are up.
    pub fn black_up() -> bool {
        block().is_some_and(|b| b.black.load(SeqCst) != 0) && alive()
    }
    /// The app quits on purpose: call it before the taskbar is given back. The guard leaves
    /// with the app.
    pub fn goodbye() {
        tell(|b| b.bye.store(1, SeqCst));
    }
    /// The app cannot go on (the graphics driver was reset) and leaves its place to a new copy
    /// of itself: `next` is that process if the app has started it, None = the guard starts it.
    /// Call it instead of goodbye() and end at once, with the taskbar as it is. The guard goes
    /// when the new copy is up, and if that one falls over it does what it does after a crash.
    /// Behind the lock screen Windows is locked first; this waits for it, two seconds at most.
    pub fn handover(next: Option<u32>) {
        let Some(b) = block() else { return };
        if b.locked.load(SeqCst) != 0 && lock_windows() {
            let t = std::time::Instant::now();
            while windows_locked() != Some(true) && t.elapsed().as_secs_f64() < 2.0 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        b.next.store(next.unwrap_or(0), SeqCst);
        tell(|b| b.bye.store(2, SeqCst));
    }
    /// All of that in one call: start "--after <this process> <args>" and hand over. True = end
    /// now. False = that has happened three times in ten minutes (or nothing can be started):
    /// quit for good, with a goodbye and the taskbar back.
    pub fn restart(args: &str) -> bool {
        if recent(&std::fs::read_to_string(file()).unwrap_or_default(), unix()).len() >= TIMES {
            log!("[guard] started {TIMES} times in ten minutes: not again");
            return false;
        }
        let p = spawn(format!("--after {} {args}", std::process::id()).trim(), None);
        if !alive() {
            count(); // nobody else will
            return p.is_some();
        }
        handover(p.map(|p| p.pid));
        true
    }

    // -------------------------------------------------------------- is it hanging?
    /// Seconds.
    #[derive(Clone, Copy, Debug)]
    pub struct Limits {
        /// silence allowed before the app has answered for the first time (it is starting)
        first: f64,
        /// silence after which it hangs
        hung: f64,
        /// silence after which Windows is locked while the lock screen is up
        lock: f64,
        /// between two questions, and between them once one was not answered
        every: f64,
        again: f64,
        /// a sign-out can end the app before the guard hears of it
        news: f64,
        /// time to quit after a goodbye
        bye: f64,
        /// the black windows stay this long after the app is gone if no Windows lock comes
        black: f64,
    }
    const LIMITS: Limits = Limits { first: 120.0, hung: 30.0, lock: 10.0, every: 5.0, again: 1.0, news: 1.5, bye: 20.0, black: 6.0 };
    const FAST: Limits = Limits { first: 8.0, hung: 3.0, lock: 1.0, every: 0.5, again: 0.1, news: 0.3, bye: 2.0, black: 1.0 };

    /// One question to the app.
    struct Round {
        /// since the last one, and how long that should have been
        dt: f64,
        planned: f64,
        answered: bool,
        /// some other program answered
        others: bool,
        debugger: bool,
        locked: bool,
    }
    #[derive(PartialEq, Eq, Debug, Clone, Copy)]
    enum Verdict {
        Fine,
        Silent,
        LockWindows,
        Kill,
    }
    /// Counts the silence. A PC that is only slow must not cost the user the app: a round
    /// counts only if it came on time itself and somebody else did answer.
    struct Watch {
        lim: Limits,
        silent: f64,
        missing: bool,
        met: bool,
        told: bool,
    }
    impl Watch {
        fn new(lim: Limits) -> Watch {
            Watch { lim, silent: 0.0, missing: false, met: false, told: false }
        }
        fn round(&mut self, r: &Round) -> Verdict {
            if r.answered || r.debugger {
                *self = Watch { met: self.met || r.answered, ..Watch::new(self.lim) };
                return Verdict::Fine;
            }
            if self.missing && r.others && r.dt <= r.planned + 1.5 {
                self.silent += r.dt;
            }
            self.missing = true;
            if self.silent >= if self.met { self.lim.hung } else { self.lim.first } {
                return Verdict::Kill;
            }
            if r.locked && self.met && !self.told && self.silent >= self.lim.lock {
                self.told = true;
                return Verdict::LockWindows;
            }
            Verdict::Silent
        }
    }

    // -------------------------------------------------------------- what to do about it
    #[derive(PartialEq, Eq, Debug, Clone, Copy)]
    enum Step {
        LockWindows,
        Taskbar,
        /// the app has started its new copy itself: see that it comes up
        Follow,
        Start,
    }
    /// How often the app may be started again within WINDOW seconds.
    const TIMES: usize = 3;
    const WINDOW: f64 = 600.0;

    /// The app is gone. `ending`: the user signs out or the PC goes down.
    fn steps(bye: u32, next: bool, code: u32, locked: bool, ending: bool) -> Vec<Step> {
        match bye {
            1 if code == 0 => vec![],
            _ if ending => vec![],
            // it fell over while it was quitting: only what it could not put back itself
            1 => vec![Step::Taskbar],
            _ => {
                let mut v = vec![];
                if locked {
                    v.push(Step::LockWindows);
                }
                // a new copy hides the taskbar again in a moment: no need to show it for that long
                v.extend(match (bye, next) {
                    (2, true) => [Step::Follow].as_slice(),
                    (2, false) => &[Step::Start],
                    _ => &[Step::Taskbar, Step::Start],
                });
                v
            }
        }
    }
    /// The starts of the last ten minutes in the file's text (seconds since 1970, one a line).
    fn recent(text: &str, now: f64) -> Vec<f64> {
        text.lines().filter_map(|l| l.trim().parse::<f64>().ok()).filter(|t| (0.0..WINDOW).contains(&(now - t))).collect()
    }
    fn unix() -> f64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
    }
    fn file() -> PathBuf {
        data_dir().join("restarts")
    }
    /// Write down one more start. False = there were enough of them.
    fn count() -> bool {
        let mut t = recent(&std::fs::read_to_string(file()).unwrap_or_default(), unix());
        let room = t.len() < TIMES;
        if room {
            t.push(unix());
            let _ = std::fs::write(file(), t.iter().map(|t| format!("{t:.0}\n")).collect::<String>());
        }
        room
    }
    /// What the app has put away of Windows' own: the state the taskbar had plus one (0 = it is
    /// where it was) and the icons of the desktop. The app says how the taskbar was; if it
    /// died before that, or not in this run, its settings know.
    fn put_away(said: u32, settings: &str) -> (u32, bool) {
        let v: serde_json::Value = serde_json::from_str(settings.trim_start_matches('\u{feff}')).unwrap_or_default();
        let t = &v["_taskbar"];
        let bar = if said != 0 {
            said
        } else if t["hiddenByUs"].as_bool() == Some(true) {
            t["originalState"].as_u64().unwrap_or(2).min(3) as u32 + 1
        } else {
            0
        };
        (bar, v["desktop"]["hideIcons"].as_bool() == Some(true))
    }

    /// What the guard does to Windows; `dry` writes it to a file instead (tests).
    struct Hands {
        dry: Option<PathBuf>,
        bars: Vec<HWND>,
    }
    impl Hands {
        fn note(&self, s: &str) -> bool {
            use std::io::Write;
            let Some(p) = &self.dry else { return false };
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
                let _ = writeln!(f, "{s}");
            }
            true
        }
        fn lock(&self) {
            if !self.note("lock") {
                lock_windows();
            }
        }
        /// Windows as it is without the app: its taskbar, its desktop icons, and the room the
        /// dead menu bar still holds at the top of the screen.
        fn taskbar(&self, said: u32) {
            let (state, icons) = put_away(said, &std::fs::read_to_string(data_dir().join("settings.json")).unwrap_or_default());
            if self.note(&if state > 0 { format!("taskbar {}", state - 1) } else { "taskbar left alone".into() }) {
                return;
            }
            for &h in &self.bars {
                win::appbar_remove(h);
            }
            if state > 0 {
                win::taskbar_set_state(state - 1);
                win::taskbar_show(true);
            }
            if icons {
                win::desktop_icons_show(true);
            }
        }
        fn start(&self, args: &str) -> Option<Proc> {
            if self.note(&format!("start {args}")) {
                return None;
            }
            spawn(args, None)
        }
    }

    // -------------------------------------------------------------- the process
    static ENDS: AtomicBool = AtomicBool::new(false);
    static DISPLAYS: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match m {
            // the guard hears of a sign-out before the app does (see SetProcessShutdownParameters)
            WM_QUERYENDSESSION => {
                ENDS.store(true, SeqCst);
                LRESULT(1)
            }
            WM_ENDSESSION => {
                ENDS.store(w.0 != 0, SeqCst);
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                DISPLAYS.store(true, SeqCst);
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_CLOSE => LRESULT(0),
            _ => DefWindowProcW(h, m, w, l),
        }
    }
    unsafe fn window(ex: WINDOW_EX_STYLE, title: PCWSTR) -> HWND {
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        CreateWindowExW(ex | WS_EX_TOOLWINDOW, w!("MacDesktopGuard"), title, WS_POPUP, 0, 0, 0, 0, None, None, Some(GetModuleHandleW(None).unwrap_or_default().into()), None).unwrap_or_default()
    }

    /// One black window per display, right below the app's lowest cover.
    #[derive(Default)]
    struct Black(Vec<HWND>);
    impl Black {
        unsafe fn follow(&mut self, b: &Block) {
            let cover = HWND(b.cover.load(SeqCst) as usize as *mut _);
            let moved = DISPLAYS.swap(false, SeqCst);
            if cover.is_invalid() {
                self.clear(b);
            } else if win::alive(cover) && (self.0.is_empty() || moved) {
                self.clear(b);
                for m in crate::ui::monitors() {
                    let h = window(WS_EX_TOPMOST | WS_EX_NOACTIVATE, w!("Mac Desktop Guard"));
                    // hidden until it is in its place: it must never come up above the cover
                    let _ = SetWindowPos(h, Some(cover), m.rc.left, m.rc.top, m.rc.right - m.rc.left, m.rc.bottom - m.rc.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                    self.0.push(h);
                }
                b.black.store(1, SeqCst);
            }
        }
        unsafe fn clear(&mut self, b: &Block) {
            for h in self.0.drain(..) {
                let _ = DestroyWindow(h);
            }
            b.black.store(0, SeqCst);
        }
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn QueryUnbiasedInterruptTime(t: *mut u64) -> i32;
    }
    /// Seconds the PC was awake: a night asleep is no silence.
    fn awake() -> f64 {
        let mut t = 0u64;
        unsafe { QueryUnbiasedInterruptTime(&mut t) };
        t as f64 / 1e7
    }
    unsafe fn pump() {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    unsafe fn rest(on: &[HANDLE], secs: f64) -> bool {
        let r = MsgWaitForMultipleObjectsEx(Some(on), (secs.clamp(0.0, 60.0) * 1000.0) as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        pump();
        r == WAIT_OBJECT_0
    }

    /// Windows of the app by title (its menu bars, its message window).
    unsafe fn windows_of(pid: u32, title: PCWSTR) -> Vec<HWND> {
        let mut v = vec![];
        let mut h = HWND::default();
        while let Ok(n) = FindWindowExW(None, if h.is_invalid() { None } else { Some(h) }, w!("MacDesktopUI"), title) {
            if win::pid_of(n) == pid {
                v.push(n);
            }
            h = n;
            if v.len() > 7 {
                break;
            }
        }
        v
    }
    unsafe fn answers(h: HWND, ms: u32) -> bool {
        SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, ms, None).0 != 0
    }
    /// Does any other program answer? (Not Explorer alone: it hangs too now and then.)
    unsafe fn others_answer(app: u32) -> bool {
        unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
            let v = &mut *(lp.0 as *mut Vec<(u32, HWND)>);
            let pid = win::pid_of(h);
            if IsWindowVisible(h).as_bool() && !v.iter().any(|x| x.0 == pid) {
                v.push((pid, h));
            }
            (v.len() < 8).into()
        }
        let mut v: Vec<(u32, HWND)> = vec![(app, HWND::default()), (std::process::id(), HWND::default())];
        let _ = EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize));
        v.iter().skip(2).any(|x| answers(x.1, 300))
    }

    fn run(pid: u32, dry: Option<PathBuf>, lim: Limits) {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return };
            let Some(b) = Shared::<Block>::open(&name(pid, "")) else { return };
            let n = WStr::new(&name(pid, ".wake"));
            let Ok(wake) = OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, n.pcwstr()) else { return };
            // one is enough
            let n = WStr::new(&name(pid, ".one"));
            let _one = CreateMutexW(None, true, n.pcwstr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                return;
            }
            let b = b.it;
            // at a sign-out the programs with the highest number are told first
            let _ = SetProcessShutdownParameters(0x300, 0);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default().into(),
                lpszClassName: w!("MacDesktopGuard"),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(windows::Win32::Graphics::Gdi::GetStockObject(windows::Win32::Graphics::Gdi::BLACK_BRUSH).0),
                ..Default::default()
            };
            RegisterClassExW(&wc);
            window(WINDOW_EX_STYLE(0), w!("Mac Desktop Guard"));
            let mut hands = Hands { dry, bars: vec![] };
            let mut black = Black::default();
            let mut w = Watch::new(lim);
            let mut asked = awake();
            let mut planned = lim.every;
            let mut bye_at = None;
            b.guard.store(std::process::id(), SeqCst);
            log!("[guard] watching the app ({pid})");
            loop {
                if rest(&[h, wake], asked + planned - awake()) || WaitForSingleObject(h, 0) == WAIT_OBJECT_0 {
                    break;
                }
                black.follow(b);
                if ENDS.load(SeqCst) || ending() {
                    // signing out: the app ends any moment, and so do we
                    planned = 60.0;
                    asked = awake();
                    continue;
                }
                let bye = b.bye.load(SeqCst);
                if bye != 0 {
                    // quitting must not take for ever either: the taskbar is still away
                    if awake() - *bye_at.get_or_insert_with(awake) > if bye == 2 { lim.bye / 4.0 } else { lim.bye } {
                        log!("[guard] the app does not get done with quitting");
                        let _ = TerminateProcess(h, 0xdead);
                        WaitForSingleObject(h, 10_000);
                        break;
                    }
                    planned = 0.25;
                    asked = awake();
                    continue;
                }
                if awake() < asked + planned - 0.01 {
                    continue; // woken for something else
                }
                let dt = awake() - asked;
                let ms = (lim.again.max(0.5) * 2000.0) as u32;
                let answered = windows_of(pid, w!("Mac Desktop")).first().is_some_and(|&m| answers(m, ms));
                if answered {
                    hands.bars = windows_of(pid, w!("Menu Bar"));
                }
                let mut dbg = BOOL(0);
                let _ = windows::Win32::System::Diagnostics::Debug::CheckRemoteDebuggerPresent(h, &mut dbg);
                let r = Round { dt, planned, answered, others: answered || others_answer(pid), debugger: dbg.as_bool(), locked: b.locked.load(SeqCst) != 0 };
                let v = w.round(&r);
                // the time the questions themselves took belongs to the next round
                asked += dt;
                planned = match v {
                    Verdict::Fine => lim.every,
                    _ => lim.again + ms as f64 / 1000.0,
                };
                match v {
                    Verdict::Fine | Verdict::Silent => {}
                    Verdict::LockWindows => {
                        log!("[guard] the app does not answer behind its lock screen: locking Windows");
                        hands.lock();
                    }
                    Verdict::Kill => {
                        // one last and longer chance
                        if windows_of(pid, w!("Mac Desktop")).first().is_some_and(|&m| SendMessageTimeoutW(m, WM_NULL, WPARAM(0), LPARAM(0), SMTO_NORMAL, ms * 2, None).0 != 0) {
                            w = Watch { met: true, ..Watch::new(lim) };
                            continue;
                        }
                        if r.locked && !w.told {
                            hands.lock();
                        }
                        log!("[guard] the app does not answer any more: ending it");
                        let _ = TerminateProcess(h, 0xdead);
                        // stuck inside a driver it can take its time; the taskbar cannot
                        if WaitForSingleObject(h, 10_000) == WAIT_TIMEOUT {
                            hands.taskbar(b.taskbar.load(SeqCst));
                            WaitForSingleObject(h, INFINITE);
                        }
                        break;
                    }
                }
            }
            // ---- the app is gone
            let mut code = 0u32;
            let _ = GetExitCodeProcess(h, &mut code);
            let (bye, next) = (b.bye.load(SeqCst), b.next.load(SeqCst));
            let (locked, bar) = (b.locked.load(SeqCst) != 0, b.taskbar.load(SeqCst));
            // behind the lock screen nothing waits: Windows takes over now
            if steps(bye, next != 0, code, locked, false).first() == Some(&Step::LockWindows) {
                hands.lock();
            }
            let gone = awake();
            while bye != 1 && awake() - gone < lim.news && !ENDS.load(SeqCst) {
                rest(&[], 0.1);
            }
            let todo = steps(bye, next != 0, code, locked, ENDS.load(SeqCst) || ending());
            if todo.is_empty() {
                return;
            }
            log!("[guard] the app {} (code {code:#x}{})", if bye == 2 { "hands over" } else { "ended by itself" }, if locked { ", locked" } else { "" });
            if todo.contains(&Step::Taskbar) {
                hands.taskbar(bar);
            }
            // black until the real lock is there
            let mut safe = !locked;
            while !safe && awake() - gone < lim.black {
                safe = hands.dry.is_none() && windows_locked() == Some(true);
                rest(&[], 0.1);
            }
            // the lock screen has to come back by itself if Windows could not be locked
            let args = if safe { "--login" } else { "--login --locked" };
            if todo.contains(&Step::Follow) {
                count();
                match up(next, lim.first) {
                    Up::Yes => _ = hands.note("the new copy is up"),
                    Up::Late => hands.taskbar(bar),
                    Up::Gone => {
                        log!("[guard] the new copy is gone too");
                        hands.taskbar(bar);
                        bring_back(&hands, bar, args);
                    }
                }
            }
            if todo.contains(&Step::Start) {
                bring_back(&hands, bar, args);
            }
            black.clear(b);
        }
    }

    #[derive(PartialEq, Debug)]
    enum Up {
        Yes,
        /// it runs, but has not come up in all that time
        Late,
        Gone,
    }
    /// Wait for another copy of the app: it is up when it has its message window (its own guard
    /// takes over from then on).
    unsafe fn up(pid: u32, secs: f64) -> Up {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return Up::Gone };
        let t0 = awake();
        let r = loop {
            if rest(&[h], 0.2) || WaitForSingleObject(h, 0) == WAIT_OBJECT_0 {
                break Up::Gone;
            }
            if !windows_of(pid, w!("Mac Desktop")).is_empty() {
                break Up::Yes;
            }
            if awake() - t0 > secs {
                break Up::Late;
            }
        };
        let _ = CloseHandle(h);
        r
    }

    /// Start the app until it stays, at most TIMES in ten minutes.
    unsafe fn bring_back(hands: &Hands, bar: u32, args: &str) {
        loop {
            if !count() {
                log!("[guard] started {TIMES} times in ten minutes: not again");
                hands.note("enough");
                return hands.taskbar(bar);
            }
            // the user was faster
            if FindWindowW(w!("MacDesktopUI"), w!("Mac Desktop")).is_ok() {
                return;
            }
            let Some(p) = hands.start(args) else {
                if hands.dry.is_none() {
                    hands.taskbar(bar);
                }
                return;
            };
            if up(p.pid, 60.0) != Up::Gone {
                return;
            }
            hands.taskbar(bar);
        }
    }

    pub(super) fn cli(args: &[String]) -> bool {
        let at = |s: &str| args.iter().position(|a| a == s);
        if let Some(i) = at("--guard") {
            if let Some(pid) = args.get(i + 1).and_then(|p| p.parse().ok()) {
                let dry = at("--dry").and_then(|i| args.get(i + 1)).map(PathBuf::from);
                run(pid, dry, if at("--fast").is_some() { FAST } else { LIMITS });
            }
            return true;
        }
        if !sandbox() && (at("--guard-dummy").is_some() || at("--guard-test").is_some()) {
            log!("[guard test] only with MACDESKTOP_DATA set: without it Windows would really be locked");
            return true;
        }
        if let Some(i) = at("--guard-dummy") {
            if let (Some(mode), Some(out)) = (args.get(i + 1), args.get(i + 2)) {
                dummy(mode, out);
            }
            return true;
        }
        if let Some(i) = at("--guard-test") {
            // on a thread without windows of its own: only such a one may change its desktop
            let dir = PathBuf::from(args.get(i + 1).map(|s| s.as_str()).unwrap_or("."));
            let _ = std::thread::spawn(move || test_all(&dir)).join();
            return true;
        }
        false
    }

    // -------------------------------------------------------------- the guard with real processes
    /// Stands in for the app in `--guard-test`: does what `mode` says, with a real guard that
    /// only writes down what it would do.
    fn dummy(mode: &str, out: &str) {
        unsafe {
            crate::ui::register_class();
            let msg = crate::ui::message_window();
            let hands = Hands { dry: Some(PathBuf::from(out)), bars: vec![] };
            if mode == "next" {
                // the copy the app has started itself
                let t = std::time::Instant::now();
                while t.elapsed().as_millis() < 2500 {
                    pump();
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                return;
            }
            win::TASKBAR_ORIGINAL.store(2, Relaxed);
            launch(&format!(" --fast --dry \"{out}\""));
            let t = std::time::Instant::now();
            let up = |a: &App| a.block.it.guard.load(SeqCst) != 0;
            while !matches!(APP.get(), Some(Some(a)) if up(a)) && t.elapsed().as_secs() < 10 {
                pump();
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            watch();
            hands.note(&if alive() { format!("guard up in {} ms", t.elapsed().as_millis()) } else { "no guard".into() });
            let wait = |ms: u64| {
                let t = std::time::Instant::now();
                while t.elapsed().as_millis() < ms as u128 {
                    pump();
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            };
            if mode.contains("locked") {
                locked(true);
                let cover = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("MacDesktopUI"), w!("Mac Desktop Lock Cover"), WS_POPUP | WS_VISIBLE, 0, 0, 300, 200, None, None, None, None).unwrap_or_default();
                black(Some(cover));
                wait(700);
                let below = GetWindow(cover, GW_HWNDNEXT).unwrap_or_default();
                hands.note(&format!("black up: {}, right below the cover: {}", black_up(), win::class_name(below) == "MacDesktopGuard" && IsWindowVisible(below).as_bool()));
                if mode == "unlocked" {
                    black(None);
                    locked(false);
                    wait(300);
                    hands.note(&format!("black away: {}", !black_up()));
                }
            }
            wait(1200);
            if mode.starts_with("hang") {
                // the window is there and nobody answers it
                std::thread::sleep(std::time::Duration::from_secs(60));
            } else if mode.starts_with("busy") {
                // a long piece of work that is not a hang: shorter than the limit
                std::thread::sleep(std::time::Duration::from_millis(1800));
                wait(1500);
                goodbye();
            } else if mode.starts_with("handover") {
                let next = match mode {
                    "handover none" => None,
                    // one that is over before it has begun
                    "handover gone" => spawn("--guard-dummy", None),
                    _ => spawn(&format!("--guard-dummy next \"{out}\""), None),
                };
                handover(next.map(|p| p.pid));
                std::process::exit(0);
            } else if mode.starts_with("bye") || mode == "unlocked" {
                goodbye();
            } else if mode == "slow bye" {
                goodbye();
                std::thread::sleep(std::time::Duration::from_secs(60));
            } else {
                let _ = TerminateProcess(GetCurrentProcess(), 0xc0000005);
            }
            let _ = DestroyWindow(msg);
        }
    }

    /// `--guard-test <dir>`: every ending of the app with real processes, on a desktop nobody
    /// sees; the guards write what they would do to <dir>/<case>.txt.
    fn test_all(dir: &Path) {
        use windows::Win32::System::StationsAndDesktops::*;
        let _ = std::fs::create_dir_all(dir);
        unsafe {
            let Ok(desk) = CreateDesktopW(w!("MacDesktopGuardTest"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None) else { return };
            if let Err(e) = SetThreadDesktop(desk) {
                log!("[guard test] no desktop of its own: {e}");
                return;
            }
            // somebody else who answers, as on any desktop
            crate::ui::register_class();
            let _other = CreateWindowExW(WS_EX_TOOLWINDOW, w!("MacDesktopUI"), w!("another program"), WS_POPUP | WS_VISIBLE, 0, 0, 40, 40, None, None, None, None);
            for case in ["die", "die locked", "hang", "hang locked", "busy", "bye", "unlocked", "slow bye", "handover", "handover locked", "handover gone", "handover none", "die too often"] {
                let out = dir.join(format!("{case}.txt"));
                let _ = std::fs::remove_file(&out);
                let _ = std::fs::remove_file(file());
                if case == "die too often" {
                    let _ = std::fs::write(file(), format!("{0:.0}\n{0:.0}\n{0:.0}\n", unix() - 60.0));
                }
                let Some(p) = spawn(&format!("--guard-dummy \"{case}\" \"{}\"", out.display()), Some("MacDesktopGuardTest")) else { return };
                let t0 = std::time::Instant::now();
                // until the dummy is gone and its guard has left too
                let mutex = WStr::new(&name(p.pid, ".one"));
                loop {
                    rest(&[], 0.05);
                    let guard = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, mutex.pcwstr());
                    let there = guard.is_ok();
                    if let Ok(g) = guard {
                        let _ = CloseHandle(g);
                    }
                    if (!p.running() && !there) || t0.elapsed().as_secs() > 40 {
                        break;
                    }
                }
                let text = std::fs::read_to_string(&out).unwrap_or_default();
                log!("[guard test] {case} ({:.1} s): {}", t0.elapsed().as_secs_f32(), text.trim().replace('\n', " | "));
            }
            let _ = std::fs::remove_file(file());
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn r(dt: f64, answered: bool, locked: bool) -> Round {
            Round { dt, planned: 1.0, answered, others: true, debugger: false, locked }
        }

        #[test]
        fn guard_counts_only_real_silence() {
            let mut w = Watch::new(LIMITS);
            assert_eq!(w.round(&r(5.0, true, false)), Verdict::Fine);
            // 30 s without an answer, one second at a time (the first miss starts the clock)
            let mut n = 0;
            while w.round(&r(1.0, false, false)) == Verdict::Silent {
                n += 1;
                assert!(n < 100);
            }
            assert_eq!(n, 30);
            // an answer in between starts from the beginning
            let mut w = Watch { met: true, ..Watch::new(LIMITS) };
            for _ in 0..29 {
                assert_eq!(w.round(&r(1.0, false, false)), Verdict::Silent);
            }
            assert_eq!(w.round(&r(1.0, true, false)), Verdict::Fine);
            for _ in 0..30 {
                assert_eq!(w.round(&r(1.0, false, false)), Verdict::Silent);
            }
            assert_eq!(w.round(&r(1.0, false, false)), Verdict::Kill);
        }

        #[test]
        fn guard_waits_for_a_slow_pc() {
            let mut w = Watch { met: true, ..Watch::new(LIMITS) };
            for i in 0..500 {
                // nobody answers, or the guard itself was not run in time (paging, a suspended VM)
                let late = Round { dt: 40.0, ..r(40.0, false, true) };
                let all = Round { others: false, ..r(1.0, false, true) };
                assert_eq!(w.round(if i % 2 == 0 { &late } else { &all }), Verdict::Silent);
            }
            // somebody stopped it in a debugger
            for _ in 0..100 {
                assert_eq!(w.round(&Round { debugger: true, ..r(1.0, false, true) }), Verdict::Fine);
            }
            // it is still starting: two minutes
            let mut w = Watch::new(LIMITS);
            for _ in 0..119 {
                assert_eq!(w.round(&r(1.0, false, false)), Verdict::Silent);
            }
        }

        #[test]
        fn guard_locks_windows_before_the_app_is_ended() {
            let mut w = Watch { met: true, ..Watch::new(LIMITS) };
            let mut seen = vec![];
            for i in 0..=31 {
                let v = w.round(&r(1.0, false, true));
                if v != Verdict::Silent {
                    seen.push((i, v));
                }
                if v == Verdict::Kill {
                    break;
                }
            }
            assert_eq!(seen, vec![(10, Verdict::LockWindows), (30, Verdict::Kill)]);
        }

        #[test]
        fn guard_steps_in_order() {
            use Step::*;
            assert_eq!(steps(0, false, 0xc0000005, false, false), vec![Taskbar, Start]);
            assert_eq!(steps(0, false, 0, true, false), vec![LockWindows, Taskbar, Start]);
            // a new copy takes over: the taskbar never shows in between
            assert_eq!(steps(2, true, 3, false, false), vec![Follow]);
            assert_eq!(steps(2, true, 0, true, false), vec![LockWindows, Follow]);
            assert_eq!(steps(2, false, 0, false, false), vec![Start]);
            assert_eq!(steps(1, false, 0, true, false), vec![]);
            assert_eq!(steps(1, false, 7, false, false), vec![Taskbar]);
            // signing out: hands off
            assert_eq!(steps(0, false, 1, true, true), vec![]);
            assert_eq!(steps(2, true, 1, false, true), vec![]);
        }

        #[test]
        fn guard_knows_what_was_put_away() {
            // what the app said counts, its settings only if it said nothing
            let s = r#"{ "_taskbar": { "hiddenByUs": true, "originalState": 3 }, "desktop": { "hideIcons": true } }"#;
            assert_eq!(put_away(3, s), (3, true));
            assert_eq!(put_away(0, s), (4, true));
            assert_eq!(put_away(0, &format!("\u{feff}{}", s.replace("true", "false"))), (0, false));
            assert_eq!(put_away(0, "rubbish"), (0, false));
            assert_eq!(put_away(0, r#"{ "_taskbar": { "hiddenByUs": true, "originalState": 99 } }"#).0, 4);
        }

        #[test]
        fn guard_restarts_are_counted() {
            assert_eq!(recent("100\n650\nrubbish\n 700 \n9999\n", 710.0), vec![650.0, 700.0]);
            assert!(recent("", 5.0).is_empty());
        }
    }
}

// ------------------------------------------------------------------ the picture of the Windows lock
/// The picture Windows' own lock screen shows (Win+L, sleep, the first sign-in). The user's
/// own one is kept in <data>/lock-picture before ours is ever set, and comes back exactly as
/// it was. Whatever cannot be read, kept or checked leaves everything as it is.
mod picture {
    use super::*;
    use windows::Storage::Streams::*;
    use windows::System::UserProfile::LockScreen;

    /// lock-picture/state.json
    #[derive(Default, Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
    #[serde(default)]
    pub struct State {
        /// the user's own picture: its file in the folder and its fingerprint
        pub own: String,
        pub own_print: String,
        /// what Windows gave back after ours was set
        pub ours: String,
        /// what it was given, noted before it was: the program may end in between
        pub sent: String,
    }
    impl State {
        /// `now` is what is up, `marked` whether it carries our mark: is it ours?
        fn ours_up(&self, now: &str, marked: bool) -> bool {
            marked || self.ours == now || self.sent == now
        }
    }
    #[derive(PartialEq, Debug)]
    pub enum Plan {
        /// keep the picture that is up now, then set ours
        KeepThenSet,
        /// the user's own one is safe already
        Set,
        /// put it back
        Restore,
        /// change nothing: to put back, nothing of ours is up (any more); to set, ours is up but
        /// the user's own one is not known, so it could never come back
        Leave,
    }
    pub fn plan_set(s: &State, now: &str, marked: bool) -> Plan {
        if s.ours_up(now, marked) {
            // never keep ours as the user's
            if s.own.is_empty() { Plan::Leave } else { Plan::Set }
        } else if !s.own.is_empty() && s.own_print == now {
            Plan::Set
        } else {
            // the first time, or the user has chosen another picture since
            Plan::KeepThenSet
        }
    }
    pub fn plan_restore(s: &State, now: &str, marked: bool) -> Plan {
        if s.own.is_empty() || !s.ours_up(now, marked) {
            Plan::Leave // never set, or the user has changed it since: theirs stays
        } else {
            Plan::Restore
        }
    }

    /// Ours says so itself, in a comment behind the JPEG's first segment.
    const MARK: &[u8] = b"\xff\xfe\x00\x0dMac Desktop";
    pub fn mark(jpg: &[u8]) -> Vec<u8> {
        let at = match jpg {
            [0xff, 0xd8, 0xff, 0xe0, a, b, ..] => (4 + (*a as usize) * 256 + *b as usize).min(jpg.len()),
            _ => 2.min(jpg.len()),
        };
        [&jpg[..at], MARK, &jpg[at..]].concat()
    }
    pub fn marked(b: &[u8]) -> bool {
        b[..b.len().min(4096)].windows(MARK.len()).any(|w| w == MARK)
    }

    pub fn print(b: &[u8]) -> String {
        let mut h = 0xcbf29ce484222325u64;
        for x in b {
            h = (h ^ *x as u64).wrapping_mul(0x100000001b3);
        }
        format!("{h:016x}-{}", b.len())
    }
    pub fn kind(b: &[u8]) -> Option<&'static str> {
        match b {
            [0xff, 0xd8, 0xff, ..] => Some("jpg"),
            [0x89, b'P', b'N', b'G', ..] => Some("png"),
            [b'B', b'M', ..] => Some("bmp"),
            [b'G', b'I', b'F', b'8', ..] => Some("gif"),
            [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => Some("tif"),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
            [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("heic"),
            _ => None,
        }
    }
    fn dir() -> PathBuf {
        data_dir().join("lock-picture")
    }
    fn load() -> State {
        std::fs::read(dir().join("state.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn save(s: &State) -> bool {
        let p = dir().join("state.json");
        let t = dir().join("state.new");
        serde_json::to_vec_pretty(s).ok().is_some_and(|b| std::fs::write(&t, b).is_ok() && std::fs::rename(&t, &p).is_ok())
    }

    /// Windows shows something that is not one picture (Spotlight, a slideshow, a company's
    /// own): it could not be put back, so it is left alone.
    fn fixed() -> Option<&'static str> {
        let u = |p, n| reg_dword(HKEY_CURRENT_USER, p, n).unwrap_or(0) != 0;
        let m = |p, n: &str| {
            let (p, n) = (WStr::new(p), WStr::new(n));
            unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, p.pcwstr(), n.pcwstr(), RRF_RT_ANY, None, None, None) }.is_ok()
        };
        if u("Software\\Microsoft\\Windows\\CurrentVersion\\ContentDeliveryManager", "RotatingLockScreenEnabled") {
            Some("Windows Spotlight is on")
        } else if u("Software\\Microsoft\\Windows\\CurrentVersion\\Lock Screen", "SlideshowEnabled") {
            Some("a slideshow is on")
        } else if m("SOFTWARE\\Policies\\Microsoft\\Windows\\Personalization", "LockScreenImage") || m("SOFTWARE\\Policies\\Microsoft\\Windows\\Personalization", "NoChangingLockScreen") || m("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\PersonalizationCSP", "LockScreenImagePath") {
            Some("a policy sets it")
        } else {
            None
        }
    }

    /// The picture that is up now.
    pub fn current() -> std::result::Result<Vec<u8>, String> {
        let get = || -> Result<Vec<u8>> {
            let s = LockScreen::GetImageStream()?;
            let n = s.Size()?;
            if n == 0 || n > 96 << 20 {
                return Err(Error::from(E_FAIL));
            }
            let r = DataReader::CreateDataReader(&s.GetInputStreamAt(0)?)?;
            let mut v = vec![];
            while (v.len() as u64) < n {
                let k = r.LoadAsync((n - v.len() as u64) as u32)?.join()?;
                if k == 0 {
                    return Err(Error::from(E_FAIL));
                }
                let a = v.len();
                v.resize(a + k as usize, 0);
                r.ReadBytes(&mut v[a..])?;
            }
            Ok(v)
        };
        let v = get().map_err(|e| format!("cannot read the picture that is up: {e}"))?;
        if kind(&v).is_none() {
            return Err("the picture that is up has an unknown format".into());
        }
        Ok(v)
    }
    fn put(b: &[u8]) -> Result<()> {
        let s = InMemoryRandomAccessStream::new()?;
        let w = DataWriter::CreateDataWriter(&s)?;
        w.WriteBytes(b)?;
        w.StoreAsync()?.join()?;
        w.FlushAsync()?.join()?;
        w.DetachStream()?;
        s.Seek(0)?;
        LockScreen::SetImageStreamAsync(&s)?.join()
    }

    /// Keep `now` as the user's own picture; true only if it is safely on the disk.
    pub fn keep(s: &mut State, now: &[u8]) -> bool {
        let Some(ext) = kind(now) else { return false };
        let p = print(now);
        // a name of its own: an older one is never written over
        let name = format!("own-{p}.{ext}");
        let (file, tmp) = (dir().join(&name), dir().join("own.new"));
        let _ = std::fs::create_dir_all(dir());
        let safe = std::fs::write(&tmp, now).is_ok() && std::fs::read(&tmp).is_ok_and(|b| b == now) && std::fs::rename(&tmp, &file).is_ok();
        if !safe {
            return false;
        }
        let n = State { own: name, own_print: p, ..State::default() };
        if !save(&n) {
            return false;
        }
        *s = n;
        true
    }

    /// BGRA pixels as a JPEG file.
    fn encode(bgra: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
        use windows::Win32::Graphics::Imaging::*;
        if w == 0 || h == 0 || bgra.len() < (w * h * 4) as usize {
            return Err(Error::from(E_INVALIDARG));
        }
        let _ = std::fs::create_dir_all(dir());
        let path = dir().join("ours.jpg");
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let bmp = wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGR, w * 4, bgra)?;
            let conv = wic.CreateFormatConverter()?;
            conv.Initialize(&bmp, &GUID_WICPixelFormat24bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let st = wic.CreateStream()?;
            let p = WStr::new(&path.to_string_lossy());
            st.InitializeFromFilename(p.pcwstr(), GENERIC_WRITE.0)?;
            let enc = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
            enc.Initialize(&st, WICBitmapEncoderNoCache)?;
            let mut f = None;
            enc.CreateNewFrame(&mut f, std::ptr::null_mut())?;
            let f = f.ok_or_else(|| Error::from(E_FAIL))?;
            f.Initialize(None)?;
            f.SetSize(w, h)?;
            let mut fmt = GUID_WICPixelFormat24bppBGR;
            f.SetPixelFormat(&mut fmt)?;
            f.WriteSource(&conv, std::ptr::null())?;
            f.Commit()?;
            enc.Commit()?;
        }
        std::fs::read(&path).map(|b| mark(&b)).map_err(|_| Error::from(E_FAIL))
    }

    pub fn set(bgra: &[u8], w: u32, h: u32) -> std::result::Result<(), String> {
        if sandbox() {
            return Err("not from a test".into());
        }
        if let Some(why) = fixed() {
            return Err(why.into());
        }
        let now = current()?;
        let before = print(&now);
        let mut s = load();
        match plan_set(&s, &before, marked(&now)) {
            Plan::Leave => return Err("ours is up and the user's own one is not known: nothing changed".into()),
            Plan::KeepThenSet if !keep(&mut s, &now) => return Err("the user's own picture could not be kept: nothing changed".into()),
            _ => {}
        }
        // it must really be there before anything changes
        let own = std::fs::read(dir().join(&s.own)).unwrap_or_default();
        if s.own.is_empty() || print(&own) != s.own_print {
            return Err("the kept picture is damaged: nothing changed".into());
        }
        let jpg = encode(bgra, w, h).map_err(|e| format!("encode: {e}"))?;
        // without the note it could not be told from the user's own later
        s.sent = print(&jpg);
        if !save(&s) {
            return Err("the note could not be written: nothing changed".into());
        }
        if s.sent == before {
            return Ok(()); // it is up already
        }
        put(&jpg).map_err(|e| format!("set: {e}"))?;
        // Windows takes a moment, and may store it differently: remember what it gives back
        for _ in 0..20 {
            match current().map(|b| print(&b)) {
                Ok(p) if p != before => {
                    s.ours = p;
                    save(&s);
                    return Ok(());
                }
                _ => std::thread::sleep(std::time::Duration::from_millis(150)),
            }
        }
        Err("Windows did not take it".into())
    }
    pub fn restore() -> std::result::Result<bool, String> {
        if sandbox() {
            return Err("not from a test".into());
        }
        let mut s = load();
        if s.ours.is_empty() && s.sent.is_empty() {
            return Ok(false);
        }
        let now = current()?;
        if plan_restore(&s, &print(&now), marked(&now)) == Plan::Restore {
            let own = std::fs::read(dir().join(&s.own)).map_err(|e| format!("the kept picture: {e}"))?;
            if print(&own) != s.own_print {
                return Err("the kept picture is damaged".into());
            }
            put(&own).map_err(|e| format!("put back: {e}"))?;
        }
        s.ours.clear();
        s.sent.clear();
        save(&s);
        Ok(true)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn lock_picture_never_loses_the_users_own() {
            let none = State::default();
            assert_eq!(plan_set(&none, "a", false), Plan::KeepThenSet);
            assert_eq!(plan_restore(&none, "a", false), Plan::Leave);
            let up = State { own: "own-a.jpg".into(), own_print: "a".into(), ours: "x".into(), sent: "y".into() };
            // ours is up: the kept one stays what it is, ours is never kept as the user's
            for now in ["x", "y"] {
                assert_eq!(plan_set(&up, now, false), Plan::Set);
                assert_eq!(plan_restore(&up, now, false), Plan::Restore);
            }
            // the user has picked another one since: that one counts from now on
            assert_eq!(plan_set(&up, "b", false), Plan::KeepThenSet);
            assert_eq!(plan_restore(&up, "b", false), Plan::Leave);
            // the notes are older than what is up, but it carries our mark
            assert_eq!(plan_set(&up, "b", true), Plan::Set);
            assert_eq!(plan_restore(&up, "b", true), Plan::Restore);
            // the notes are gone and ours is up: nobody knows the user's own, so hands off
            assert_eq!(plan_set(&none, "x", true), Plan::Leave);
            assert_eq!(plan_restore(&none, "x", true), Plan::Leave);
            // it ended between the note and the setting: the user's own is still up
            let cut = State { ours: String::new(), ..up.clone() };
            assert_eq!(plan_set(&cut, "a", false), Plan::Set);
            assert_eq!(plan_restore(&cut, "a", false), Plan::Leave);
            // put back earlier, and set again
            let back = State { ours: String::new(), sent: String::new(), ..up };
            assert_eq!(plan_set(&back, "a", false), Plan::Set);
            assert_eq!(plan_restore(&back, "a", false), Plan::Leave);
        }

        #[test]
        fn lock_picture_is_kept_byte_for_byte() {
            let jpg: Vec<u8> = [0xff, 0xd8, 0xff, 0xe0].into_iter().chain((0..5000u32).map(|i| (i * 7) as u8)).collect();
            let mut s = State::default();
            assert!(!keep(&mut s, b"not a picture"));
            assert_eq!(s, State::default());
            assert!(keep(&mut s, &jpg));
            assert_eq!(std::fs::read(dir().join(&s.own)).unwrap(), jpg);
            assert_eq!(load(), s);
            assert_eq!(s.own_print, print(&jpg));
            // tests never change the real one
            assert!(set(&[0; 16], 2, 2).is_err());
            assert!(restore().is_err());
            let _ = std::fs::remove_dir_all(dir());
        }

        #[test]
        fn lock_picture_can_be_read() {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let t = std::time::Instant::now();
            let file = LockScreen::OriginalImageFile().is_ok();
            match current() {
                Ok(b) => println!("picture: {} bytes, {}, original file known: {file}, {:.0} ms, left alone because: {:?}", b.len(), kind(&b).unwrap_or("?"), t.elapsed().as_secs_f32() * 1000.0, fixed()),
                Err(e) => println!("picture: {e}, original file known: {file}"),
            }
        }

        #[test]
        fn lock_picture_encodes() {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let px: Vec<u8> = (0..64 * 40).flat_map(|i| [(i % 64) as u8 * 4, (i / 64) as u8 * 6, 90, 255]).collect();
            let jpg = encode(&px, 64, 40).unwrap();
            assert_eq!(kind(&jpg), Some("jpg"));
            assert!(encode(&px, 640, 400).is_err());
            // with our mark in it, and still a picture
            assert!(marked(&jpg) && !marked(b"no") && !marked(&[]));
            let _ = std::fs::create_dir_all(dir());
            let f = dir().join("marked.jpg");
            std::fs::write(&f, &jpg).unwrap();
            unsafe {
                use windows::Win32::Graphics::Imaging::*;
                let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
                let p = WStr::new(&f.to_string_lossy());
                let d = wic.CreateDecoderFromFilename(p.pcwstr(), None, GENERIC_READ, WICDecodeMetadataCacheOnLoad).unwrap();
                let (mut w, mut h) = (0, 0);
                d.GetFrame(0).unwrap().GetSize(&mut w, &mut h).unwrap();
                assert_eq!((w, h), (64, 40));
            }
            let _ = std::fs::remove_file(f);
        }

        #[test]
        fn lock_picture_from_the_small_one() {
            // left half black, right half white, two displays side by side
            let (w, h) = (64u32, 18u32);
            let px: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
            let (a, aw, ah) = lock_picture_of(&px, w, h, (0, 0, 5120, 1440), (0, 0, 2560, 1440), 320);
            assert_eq!((aw, ah, a.len()), (320, 180, 320 * 180 * 4));
            let at = |v: &Vec<u8>, x: u32, y: u32| v[((y * 320 + x) * 4) as usize];
            assert!(at(&a, 100, 90) < 6, "{}", at(&a, 100, 90));
            let (b, ..) = lock_picture_of(&px, w, h, (0, 0, 5120, 1440), (2560, 0, 2560, 1440), 320);
            assert!(at(&b, 200, 90) > 200);
            // a picture of the main display only: another display shows all of it
            let (c, ..) = lock_picture_of(&px, w, h, (0, 0, 2560, 1440), (2560, 0, 2560, 1440), 320);
            assert!(at(&c, 40, 90) < 6 && at(&c, 280, 90) > 200);
        }
    }
}

/// Show `bgra` (opaque, w x h) on Windows' own lock screen. Works on a thread; the user's own
/// picture is kept first (see above).
pub fn set_lock_picture(bgra: Vec<u8>, w: u32, h: u32) {
    on_thread("lock picture", move || match picture::set(&bgra, w, h) {
        Ok(_) => log!("[session] lock screen picture set"),
        Err(e) => log_once(&format!("[session] lock screen picture: {e}")),
    });
}
/// Put exactly the user's own picture back.
pub fn restore_lock_picture() {
    on_thread("lock picture", || match picture::restore() {
        Ok(true) => log!("[session] the user's own lock screen picture is back"),
        Ok(false) => {}
        Err(e) => log_once(&format!("[session] lock screen picture: {e}")),
    });
}
fn on_thread(name: &str, f: impl FnOnce() + Send + 'static) {
    // one after the other, in the order they were asked for
    static ONE: Mutex<()> = Mutex::new(());
    let _ = std::thread::Builder::new().name(name.into()).stack_size(1024 * 1024).spawn(move || unsafe {
        let _one = ONE.lock();
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        f();
        if com {
            CoUninitialize();
        }
    });
}

/// A picture for one display out of the small one of the wallpaper (`rect` x y w h is what
/// that covers, `mon` the display), `wide` pixels wide: enlarged smoothly and a little darker
/// at the top, where the clock is. For set_lock_picture.
pub fn lock_picture_of(px: &[u8], w: u32, h: u32, rect: (i32, i32, i32, i32), mon: (i32, i32, i32, i32), wide: u32) -> (Vec<u8>, u32, u32) {
    let tall = (wide as f64 * mon.3 as f64 / mon.2.max(1) as f64).round().max(1.0) as u32;
    let mut out = vec![0u8; (wide * tall * 4) as usize];
    if w == 0 || h == 0 || px.len() < (w * h * 4) as usize {
        return (out, wide, tall);
    }
    // a picture that does not reach this display fills it on its own
    let inside = mon.0 >= rect.0 && mon.1 >= rect.1 && mon.0 + mon.2 <= rect.0 + rect.2 && mon.1 + mon.3 <= rect.1 + rect.3;
    let r = if inside { rect } else { mon };
    // cubic B-spline: four samples and their weights for every column and row
    let taps = |n: u32, a: i32, len: i32, whole: i32, src: u32| -> Vec<([usize; 4], [f32; 4])> {
        (0..n)
            .map(|i| {
                let x = (a as f32 + (i as f32 + 0.5) / n as f32 * len as f32) / whole.max(1) as f32 * src as f32 - 0.5;
                let (b, f) = (x.floor(), x - x.floor());
                let at = |k: i32| (b as i32 + k).clamp(0, src as i32 - 1) as usize;
                let g = 1.0 - f;
                ([at(-1), at(0), at(1), at(2)], [g * g * g / 6.0, (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0, (4.0 - 6.0 * g * g + 3.0 * g * g * g) / 6.0, f * f * f / 6.0])
            })
            .collect()
    };
    let (cols, rows) = (taps(wide, mon.0 - r.0, mon.2, r.2, w), taps(tall, mon.1 - r.1, mon.3, r.3, h));
    // across first, then down
    let mut mid = vec![[0f32; 3]; (wide * h) as usize];
    for y in 0..h as usize {
        let line = &px[y * w as usize * 4..];
        for (x, (at, k)) in cols.iter().enumerate() {
            let m = &mut mid[y * wide as usize + x];
            for t in 0..4 {
                for c in 0..3 {
                    m[c] += line[at[t] * 4 + c] as f32 * k[t];
                }
            }
        }
    }
    let mut rng = crate::util::Rng::seeded(7);
    for (y, (at, k)) in rows.iter().enumerate() {
        let v = y as f32 / tall as f32;
        let dark = 0.92 - 0.16 * (1.0 - v / 0.4).clamp(0.0, 1.0);
        for x in 0..wide as usize {
            let grain = rng.f() - 0.5; // no bands in the smooth parts
            let o = (y * wide as usize + x) * 4;
            for c in 0..3 {
                let s: f32 = (0..4).map(|t| mid[at[t] * wide as usize + x][c] * k[t]).sum();
                out[o + c] = (s * dark + 0.5 + grain).clamp(0.0, 255.0) as u8;
            }
            out[o + 3] = 255;
        }
    }
    (out, wide, tall)
}

/// `MacDesktop.exe` switches of this file. True = handled, the program ends.
pub fn cli(args: &[String]) -> bool {
    guard::cli(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_facts_are_quick() {
        let t = std::time::Instant::now();
        let f = facts().expect("WTS");
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let t = std::time::Instant::now();
        for _ in 0..50 {
            facts();
        }
        println!("first {ms:.2} ms, then {:.3} ms; locked {:?}, remote {}, safe mode {}, shell {}", t.elapsed().as_secs_f64() * 20.0, f.locked, remote(), safe_mode(), shell_ready());
        assert!(f.logon > 0 && f.since_logon() > 0.0);
        assert!(!ending());
    }

    #[test]
    fn hello_can_be_looked_up() {
        // harmless: nothing appears
        std::thread::spawn(|| unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let t = std::time::Instant::now();
            println!("Windows Hello: {:?} in {:.0} ms", hello_available(), t.elapsed().as_secs_f64() * 1000.0);
        })
        .join()
        .unwrap();
        assert_eq!([0, 1, 2, 3, 4, 5, 6, 99].map(hello_of), [Hello::Verified, Hello::Missing, Hello::Missing, Hello::Missing, Hello::Busy, Hello::TooMany, Hello::Canceled, Hello::Failed]);
        println!("Windows can be locked: {}", can_lock_windows());
    }

    #[test]
    fn login_task_text() {
        let (sid, rid) = own_sid().unwrap();
        assert!(sid.starts_with("S-1-5-21-") || sid.starts_with("S-1-12-"), "an account of a person");
        assert!(sid.ends_with(&format!("-{rid}")));
        let exe = "C:\\Program Files\\A & B <x>\\MacDesktop.exe";
        let x = task_xml(&sid, exe, "--login", "C:\\Program Files\\A & B <x>", true);
        assert!(!x.contains("A & B"));
        assert_eq!(tag(&x, "Command").as_deref(), Some(exe));
        assert!(task_right(&x, exe, "--login"));
        assert!(task_right(&x, &exe.to_uppercase(), "--login"));
        assert!(!task_right(&x, "C:\\other.exe", "--login"));
        assert!(!task_right(&x.replace("<Priority>4", "<Priority>7"), exe, "--login"));
        // switched off in Task Scheduler by the user: left alone
        assert!(task_right(&x.replace("<Enabled>true</Enabled>\n    <Hidden>", "<Enabled>false</Enabled>\n    <Hidden>"), exe, "--login"));
        start_at_login(true); // a test has a data folder of its own: does nothing
        assert!(sandbox());
    }

    /// Run once by hand: may an ordinary user register such a task? It is disabled, does
    /// nothing, and is deleted again at once.
    #[test]
    #[ignore]
    fn login_task_may_be_registered() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let (sid, _) = own_sid().unwrap();
            let name = "Mac Desktop test (can be deleted)";
            assert_eq!(task_get(name).unwrap(), None);
            let t = std::time::Instant::now();
            let set = task_set(name, &task_xml(&sid, "C:\\Windows\\System32\\cmd.exe", "/c exit", "C:\\Windows", false));
            let took = t.elapsed();
            let back = task_get(name);
            let gone = task_delete(name);
            let after = task_get(name);
            let (tok, mut e, mut n) = (HANDLE(-4isize as *mut _), TOKEN_ELEVATION::default(), 0u32);
            let _ = GetTokenInformation(tok, TokenElevation, Some(&mut e as *mut _ as _), 4, &mut n);
            println!("elevated: {}; registered: {:?} in {:.0} ms; deleted: {gone:?}; there afterwards: {}", e.TokenIsElevated != 0, set.is_ok(), took.as_secs_f64() * 1000.0, !matches!(after, Ok(None)));
            if let Ok(Some(x)) = &back {
                println!("enabled {:?}, command {:?}, priority {:?}, limit {:?}, run level {:?}, recognised: {}", tag(&x[x.find("<Settings>").unwrap()..], "Enabled"), tag(x, "Command"), tag(x, "Priority"), tag(x, "ExecutionTimeLimit"), tag(x, "RunLevel"), task_right(x, "C:\\Windows\\System32\\cmd.exe", "/c exit"));
            }
            set.unwrap();
            gone.unwrap();
            assert_eq!(after.unwrap(), None);
        }
    }

    #[test]
    fn shared_memory_between_two_views() {
        #[repr(C)]
        struct T {
            a: AtomicU32,
        }
        let n = format!("Local\\MacDesktopTest.{}", std::process::id());
        assert!(Shared::<T>::open(&n).is_none());
        let a = Shared::<T>::create(&n).unwrap();
        assert_eq!(a.it.a.load(SeqCst), 0);
        let b = Shared::<T>::open(&n).unwrap();
        a.it.a.store(7, SeqCst);
        assert_eq!(b.it.a.load(SeqCst), 7);
        drop(a);
        assert_eq!(b.it.a.load(SeqCst), 7);
    }
}
