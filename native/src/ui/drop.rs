// Things dragged to the Dock. Held over the icon of a running app they bring its window to
// the front, to be dropped into (the Windows taskbar does the same); files dropped on an
// icon open with that app, on the Trash or Downloads they go there. This is the COM side:
// it turns the drag into events for the Dock, which says with `answer` what a drop would do.
use std::cell::{Cell, RefCell};

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;

use super::{post, Ev};

thread_local! {
    static ANSWER: Cell<DROPEFFECT> = const { Cell::new(DROPEFFECT_NONE) };
}

/// What a drop would do where the pointer is: DROPEFFECT_COPY (open), _MOVE, or _NONE.
pub fn answer(e: DROPEFFECT) {
    ANSWER.with(|a| a.set(e));
}

fn format() -> FORMATETC {
    FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

fn has_files(d: &IDataObject) -> bool {
    unsafe { d.QueryGetData(&format()).is_ok() }
}

fn files(d: &IDataObject) -> Vec<String> {
    unsafe {
        let Ok(mut m) = d.GetData(&format()) else { return vec![] };
        let g = m.u.hGlobal;
        let mut out = vec![];
        if !g.is_invalid() && !GlobalLock(g).is_null() {
            let h = HDROP(g.0);
            for i in 0..DragQueryFileW(h, u32::MAX, None).min(2000) {
                let n = DragQueryFileW(h, i, None) as usize;
                let mut b = vec![0u16; n + 1];
                if DragQueryFileW(h, i, Some(&mut b)) > 0 {
                    out.push(crate::util::from_wide(&b));
                }
            }
            let _ = GlobalUnlock(g);
        }
        ReleaseStgMedium(&mut m);
        out
    }
}

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    files: Cell<bool>,
    /// draws the picture of what is dragged
    helper: Option<IDropTargetHelper>,
    data: RefCell<Option<IDataObject>>,
}

impl Target_Impl {
    unsafe fn over(&self, pt: &POINTL, effect: *mut DROPEFFECT) {
        post(Ev::Drag(self.hwnd, pt.x, pt.y, self.files.get()));
        if effect.is_null() {
            return;
        }
        // (a source that only copies cannot be moved from, and the other way round)
        let want = if self.files.get() { ANSWER.with(|a| a.get()) } else { DROPEFFECT_NONE };
        let can = *effect;
        *effect = if want == DROPEFFECT_NONE {
            DROPEFFECT_NONE
        } else if can.0 & want.0 != 0 {
            want
        } else {
            *[DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE].iter().find(|e| can.0 & e.0 != 0).unwrap_or(&DROPEFFECT_NONE)
        };
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        answer(DROPEFFECT_NONE);
        self.files.set(data.as_ref().is_some_and(has_files));
        *self.data.borrow_mut() = data.as_ref().cloned();
        unsafe {
            self.over(pt, effect);
            if let (Some(h), Some(d)) = (&self.helper, data.as_ref()) {
                let _ = h.DragEnter(self.hwnd, d, &POINT { x: pt.x, y: pt.y }, if effect.is_null() { DROPEFFECT_NONE } else { *effect });
            }
        }
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            self.over(pt, effect);
            if let Some(h) = &self.helper {
                let _ = h.DragOver(&POINT { x: pt.x, y: pt.y }, if effect.is_null() { DROPEFFECT_NONE } else { *effect });
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        *self.data.borrow_mut() = None;
        post(Ev::DragLeave(self.hwnd));
        if let Some(h) = &self.helper {
            unsafe {
                let _ = h.DragLeave();
            }
        }
        Ok(())
    }
    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        *self.data.borrow_mut() = None;
        let list = data.as_ref().map(files).unwrap_or_default();
        unsafe {
            if let (Some(h), Some(d)) = (&self.helper, data.as_ref()) {
                let _ = h.Drop(d, &POINT { x: pt.x, y: pt.y }, DROPEFFECT_NONE);
            }
            // the program that dragged them must not move or delete anything itself
            if !effect.is_null() {
                *effect = DROPEFFECT_NONE;
            }
        }
        post(if list.is_empty() { Ev::DragLeave(self.hwnd) } else { Ev::Drop(self.hwnd, pt.x, pt.y, list) });
        Ok(())
    }
}

fn target(hwnd: HWND) -> IDropTarget {
    let helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok() };
    Target { hwnd, files: Cell::new(false), helper, data: RefCell::new(None) }.into()
}

/// Take drags on `h` (on the thread that pumps its messages, after OleInitialize).
pub fn register(h: HWND) {
    if let Err(e) = unsafe { RegisterDragDrop(h, &target(h)) } {
        crate::util::log_line(&format!("no drag and drop on the Dock: {e}"));
    }
}

pub fn revoke(h: HWND) {
    unsafe {
        let _ = RevokeDragDrop(h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::WStr;

    /// What Explorer hands over when files are dragged, given to the target directly.
    #[test]
    fn files_become_events() {
        unsafe {
            let _ = OleInitialize(None);
            let dir = std::env::temp_dir().join(format!("macdesktop-drop-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let f = dir.join("Račun č 1.txt");
            std::fs::write(&f, b"x").unwrap();
            let item: IShellItem = SHCreateItemFromParsingName(WStr::new(&f.to_string_lossy()).pcwstr(), None).unwrap();
            let d: IDataObject = item.BindToHandler(None, &BHID_DataObject).unwrap();
            let h = HWND(0x1234 as *mut _);
            let t = target(h);
            let _ = super::super::take_events();
            let mut e = DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0 | DROPEFFECT_LINK.0);
            t.DragEnter(&d, MODIFIERKEYS_FLAGS(1), POINTL { x: 10, y: 20 }, &mut e).unwrap();
            assert_eq!(e, DROPEFFECT_NONE, "nobody said yes yet");
            answer(DROPEFFECT_COPY);
            e = DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0);
            t.DragOver(MODIFIERKEYS_FLAGS(1), POINTL { x: 11, y: 21 }, &mut e).unwrap();
            assert_eq!(e, DROPEFFECT_COPY);
            answer(DROPEFFECT_MOVE);
            e = DROPEFFECT_COPY;
            t.DragOver(MODIFIERKEYS_FLAGS(1), POINTL { x: 11, y: 21 }, &mut e).unwrap();
            assert_eq!(e, DROPEFFECT_COPY, "only what the source allows");
            t.Drop(&d, MODIFIERKEYS_FLAGS(0), POINTL { x: 12, y: 22 }, &mut e).unwrap();
            assert_eq!(e, DROPEFFECT_NONE, "the source keeps its hands off");
            t.DragLeave().unwrap();
            let ev = super::super::take_events();
            assert!(matches!(&ev[0], Ev::Drag(_, 10, 20, true)));
            assert!(ev.iter().any(|e| matches!(e, Ev::Drop(_, 12, 22, l) if l.len() == 1 && l[0].ends_with("Račun č 1.txt"))));
            assert!(matches!(ev.last(), Some(Ev::DragLeave(_))));
            drop((t, d, item));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
