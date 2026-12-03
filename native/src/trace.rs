// Heap allocation tracer for the GPU driver (diag.txt "trace"): hooks HeapAlloc / HeapFree
// in the import tables of the NVIDIA modules loaded in this process, and keeps a call stack
// for every block of the sizes that kept piling up in the heap census. The memory report
// then shows which stacks hold blocks that were never freed.
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

const SIZES: [usize; 9] = [5936, 1584, 3584, 5040, 1920, 1680, 1552, 5120, 1040];
const DEPTH: usize = 62;

type AllocFn = unsafe extern "system" fn(*mut c_void, u32, usize) -> *mut c_void;
type FreeFn = unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> u8;

static ORIG_ALLOC: AtomicUsize = AtomicUsize::new(0);
static ORIG_FREE: AtomicUsize = AtomicUsize::new(0);
static ON: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static CALLS: AtomicU64 = AtomicU64::new(0);

struct Stack {
    size: usize,
    frames: [usize; DEPTH],
    n: usize,
    allocated: u64,
    live: u64,
}

struct Trace {
    stacks: Vec<Stack>,
    live: HashMap<usize, usize>, // block -> index in stacks
}

static TRACE: Mutex<Option<Trace>> = Mutex::new(None);

#[link(name = "kernel32")]
extern "system" {
    fn RtlCaptureStackBackTrace(skip: u32, n: u32, out: *mut *mut c_void, hash: *mut u32) -> u16;
}

fn tracked(size: usize) -> bool {
    SIZES.contains(&size)
}

unsafe extern "system" fn hook_alloc(heap: *mut c_void, flags: u32, size: usize) -> *mut c_void {
    let orig: AllocFn = std::mem::transmute(ORIG_ALLOC.load(Ordering::Relaxed));
    let p = orig(heap, flags, size);
    CALLS.fetch_add(1, Ordering::Relaxed);
    if p.is_null() || !ON.load(Ordering::Relaxed) || !tracked(size) {
        return p;
    }
    let mut fr = [std::ptr::null_mut::<c_void>(); DEPTH];
    let n = RtlCaptureStackBackTrace(1, DEPTH as u32, fr.as_mut_ptr(), std::ptr::null_mut()) as usize;
    let mut frames = [0usize; DEPTH];
    for i in 0..n {
        frames[i] = fr[i] as usize;
    }
    let mut g = TRACE.lock().unwrap_or_else(|e| e.into_inner());
    let t = g.get_or_insert_with(|| Trace { stacks: Vec::with_capacity(256), live: HashMap::with_capacity(4096) });
    let idx = match t.stacks.iter().position(|s| s.size == size && s.n == n && s.frames == frames) {
        Some(i) => i,
        None if t.stacks.len() < 512 => {
            t.stacks.push(Stack { size, frames, n, allocated: 0, live: 0 });
            t.stacks.len() - 1
        }
        None => return p,
    };
    t.stacks[idx].allocated += 1;
    t.stacks[idx].live += 1;
    t.live.insert(p as usize, idx);
    p
}

unsafe extern "system" fn hook_free(heap: *mut c_void, flags: u32, p: *mut c_void) -> i32 {
    if !p.is_null() && INSTALLED.load(Ordering::Relaxed) {
        let mut g = TRACE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = g.as_mut() {
            if let Some(i) = t.live.remove(&(p as usize)) {
                t.stacks[i].live = t.stacks[i].live.saturating_sub(1);
            }
        }
    }
    let orig: FreeFn = std::mem::transmute(ORIG_FREE.load(Ordering::Relaxed));
    orig(heap, flags, p) as i32
}

/// Patch the import tables of every loaded module whose name starts with "nv".
/// Returns one line per patched import. Hooks stay in place for the life of the process
/// (unhooking while a driver thread may be inside one is not safe); `stop` only stops
/// the recording.
pub fn start() -> Vec<String> {
    ON.store(true, Ordering::Relaxed);
    if INSTALLED.swap(true, Ordering::Relaxed) {
        return vec!["already installed".into()];
    }
    use windows::core::s;
    use windows::Win32::System::LibraryLoader::*;
    let mut out = vec![];
    unsafe {
        let Ok(nt) = GetModuleHandleW(windows::core::w!("ntdll.dll")) else { return vec!["no ntdll".into()] };
        let (Some(a), Some(f)) = (GetProcAddress(nt, s!("RtlAllocateHeap")), GetProcAddress(nt, s!("RtlFreeHeap"))) else { return vec!["no heap functions".into()] };
        ORIG_ALLOC.store(a as usize, Ordering::Relaxed);
        ORIG_FREE.store(f as usize, Ordering::Relaxed);
        for (base, _, name) in crate::selftest::modules() {
            if !name.to_ascii_lowercase().starts_with("nv") {
                continue;
            }
            let n = patch(base);
            out.push(format!("{name}: {}", if n.is_empty() { "no heap imports".to_string() } else { n.join(", ") }));
        }
    }
    out
}

pub fn stop() {
    ON.store(false, Ordering::Relaxed);
}

unsafe fn patch(base: usize) -> Vec<String> {
    use windows::Win32::System::Memory::*;
    let rd32 = |o: usize| std::ptr::read_unaligned((base + o) as *const u32) as usize;
    let mut done = vec![];
    let nt = rd32(0x3C);
    if std::ptr::read_unaligned((base + nt) as *const u32) != 0x4550 {
        return done;
    }
    let opt = nt + 24;
    if std::ptr::read_unaligned((base + opt) as *const u16) != 0x20B {
        return done; // not PE32+
    }
    let imp = rd32(opt + 0x70 + 8);
    if imp == 0 {
        return done;
    }
    let mut d = base + imp;
    loop {
        let oft = std::ptr::read_unaligned(d as *const u32) as usize;
        let dll = std::ptr::read_unaligned((d + 12) as *const u32) as usize;
        let ft = std::ptr::read_unaligned((d + 16) as *const u32) as usize;
        if dll == 0 && ft == 0 {
            break;
        }
        if oft != 0 && ft != 0 {
            let mut i = 0usize;
            loop {
                let name_thunk = std::ptr::read_unaligned((base + oft + i * 8) as *const u64);
                if name_thunk == 0 {
                    break;
                }
                if name_thunk & (1 << 63) == 0 {
                    let fname = std::ffi::CStr::from_ptr((base + name_thunk as usize + 2) as *const i8).to_string_lossy();
                    let hook = match fname.as_ref() {
                        "HeapAlloc" | "RtlAllocateHeap" => Some(hook_alloc as *const () as usize),
                        "HeapFree" | "RtlFreeHeap" => Some(hook_free as *const () as usize),
                        _ => None,
                    };
                    if let Some(h) = hook {
                        let slot = (base + ft + i * 8) as *mut usize;
                        let mut old = PAGE_PROTECTION_FLAGS(0);
                        if VirtualProtect(slot as *const c_void, 8, PAGE_READWRITE, &mut old).is_ok() {
                            std::ptr::write_volatile(slot, h);
                            let mut o2 = PAGE_PROTECTION_FLAGS(0);
                            let _ = VirtualProtect(slot as *const c_void, 8, old, &mut o2);
                            let dn = std::ffi::CStr::from_ptr((base + dll) as *const i8).to_string_lossy();
                            done.push(format!("{dn}!{fname}"));
                        }
                    }
                }
                i += 1;
            }
        }
        d += 20;
    }
    done
}

/// The stacks holding the most never-freed blocks, as module+offset frames.
pub fn report(top: usize) -> Vec<String> {
    let mods = crate::selftest::modules();
    let name = |a: usize| -> String {
        let i = mods.partition_point(|m| m.0 <= a);
        if i > 0 && a < mods[i - 1].1 {
            format!("{}+{:x}", mods[i - 1].2, a - mods[i - 1].0)
        } else {
            format!("{a:x}")
        }
    };
    let g = TRACE.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = vec![format!("trace: {} hooked heap calls", CALLS.load(Ordering::Relaxed))];
    let Some(t) = g.as_ref() else {
        out.push("trace: nothing recorded".into());
        return out;
    };
    let mut idx: Vec<usize> = (0..t.stacks.len()).collect();
    idx.sort_by_key(|&i| std::cmp::Reverse(t.stacks[i].live));
    let mut by_size: HashMap<usize, (u64, u64)> = HashMap::new();
    for s in &t.stacks {
        let e = by_size.entry(s.size).or_default();
        e.0 += s.allocated;
        e.1 += s.live;
    }
    let mut sizes: Vec<_> = by_size.into_iter().collect();
    sizes.sort();
    out.push(format!("trace: by size (allocated/live): {}", sizes.iter().map(|(s, (a, l))| format!("{s}B {a}/{l}")).collect::<Vec<_>>().join(", ")));
    for &i in idx.iter().take(top) {
        let s = &t.stacks[i];
        // the first frames in full, runs of one module folded, the last frames in full
        let fr: Vec<String> = s.frames[..s.n].iter().map(|&a| name(a)).collect();
        let modn = |f: &String| f.split('+').next().unwrap_or("").to_string();
        let mut parts: Vec<String> = vec![];
        let (head, tail) = (4.min(fr.len()), fr.len().saturating_sub(10).max(4.min(fr.len())));
        parts.extend(fr[..head].iter().cloned());
        let mut k = head;
        while k < tail {
            let m = modn(&fr[k]);
            let mut j = k;
            while j < tail && modn(&fr[j]) == m {
                j += 1;
            }
            parts.push(format!("{m}({})", j - k));
            k = j;
        }
        parts.extend(fr[tail..].iter().cloned());
        out.push(format!("trace: {}B live {} of {}: {}", s.size, s.live, s.allocated, parts.join(" < ")));
    }
    out
}
