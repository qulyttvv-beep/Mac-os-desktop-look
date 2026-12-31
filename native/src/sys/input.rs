// The keyboard language. Windows shows it beside its clock, which is out of sight here.
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::util::from_wide;

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub id: isize,
    /// "HR"
    pub short: String,
    /// "Croatian"
    pub name: String,
}

#[link(name = "kernel32")]
extern "system" {
    fn LCIDToLocaleName(lcid: u32, name: *mut u16, n: i32, flags: u32) -> i32;
    fn GetLocaleInfoEx(name: PCWSTR, what: u32, out: *mut u16, n: i32) -> i32;
}

fn describe(id: isize) -> Layout {
    let mut loc = [0u16; 90];
    let ask = |loc: &[u16], what: u32| {
        let mut b = [0u16; 120];
        let n = unsafe { GetLocaleInfoEx(PCWSTR(loc.as_ptr()), what, b.as_mut_ptr(), b.len() as i32) };
        if n > 0 { from_wide(&b) } else { String::new() }
    };
    let ok = unsafe { LCIDToLocaleName(id as u32 & 0xffff, loc.as_mut_ptr(), loc.len() as i32, 0) } > 0;
    let (short, name) = if ok {
        // LOCALE_SISO639LANGNAME, LOCALE_SENGLISHLANGUAGENAME
        (ask(&loc, 0x59).to_uppercase(), ask(&loc, 0x1001))
    } else {
        (String::new(), String::new())
    };
    Layout { id, short: if short.is_empty() { "??".into() } else { short.chars().take(3).collect() }, name: if name.is_empty() { "Keyboard".into() } else { name } }
}

/// The layouts the owner set up.
pub fn layouts() -> Vec<Layout> {
    let mut l = [HKL::default(); 32];
    let n = unsafe { GetKeyboardLayoutList(Some(&mut l)) }.clamp(0, 32) as usize;
    let mut v: Vec<Layout> = l[..n].iter().map(|h| describe(h.0 as isize)).collect();
    // two of one language: number them
    for i in 0..v.len() {
        let same = v[..i].iter().filter(|x| x.id as u16 == v[i].id as u16).count();
        if same > 0 {
            v[i].name = format!("{} {}", v[i].name, same + 1);
        }
    }
    v
}

/// The window that gets the keys in the app in front.
fn typing_in(fg: HWND) -> HWND {
    unsafe {
        let t = GetWindowThreadProcessId(fg, None);
        let mut g = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        if t != 0 && GetGUIThreadInfo(t, &mut g).is_ok() && !g.hwndFocus.is_invalid() { g.hwndFocus } else { fg }
    }
}

/// The layout that is on in the app in front (0: it does not say).
pub fn current(fg: HWND) -> isize {
    if fg.is_invalid() {
        return 0;
    }
    unsafe { GetKeyboardLayout(GetWindowThreadProcessId(typing_in(fg), None)).0 as isize }
}

pub fn switch(fg: HWND, id: isize) {
    if !fg.is_invalid() {
        unsafe {
            let _ = PostMessageW(Some(typing_in(fg)), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_languages() {
        let hr = describe(0x041a_041a);
        assert_eq!((hr.short.as_str(), hr.name.as_str()), ("HR", "Croatian"));
        let us = describe(0x0409_0409);
        assert_eq!((us.short.as_str(), us.name.as_str()), ("EN", "English"));
        assert!(!layouts().is_empty());
    }
}
