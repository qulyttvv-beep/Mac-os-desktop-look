// Bagley's voice: one that Windows has for the language he speaks, if there is one (Croatian is
// an extra of Windows: Settings > Time & language > Speech). It speaks on a thread of its own,
// which goes away when he has been quiet for a while.
use super::say::Lang;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Media::Speech::*;
use windows::Win32::System::Com::*;

type Line = (String, Lang);
static LINE: Mutex<Option<Sender<Line>>> = Mutex::new(None);

/// Say this, instead of what he is saying now. "" = be quiet.
pub fn speak(text: &str, l: Lang) {
    let mut line = LINE.lock().unwrap();
    let mut msg = (text.replace(['„', '”', '“', '\u{a0}'], " "), l);
    if let Some(tx) = line.as_ref() {
        match tx.send(msg) {
            Ok(()) => return,
            Err(e) => msg = e.0,
        }
    }
    if msg.0.trim().is_empty() {
        return;
    }
    let (tx, rx) = channel();
    let _ = tx.send(msg);
    if std::thread::Builder::new().name("voice".into()).stack_size(512 * 1024).spawn(move || { let _ = run(rx); }).is_ok() {
        *line = Some(tx);
    }
}
pub fn hush() {
    if let Some(tx) = LINE.lock().unwrap().as_ref() {
        let _ = tx.send((String::new(), Lang::Hr));
    }
}

fn run(rx: Receiver<Line>) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let v: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL)?;
        let now = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0 | SPF_IS_NOT_XML.0) as u32;
        let mut voices: [Option<Option<ISpObjectToken>>; 2] = [None, None];
        loop {
            let (text, l) = match rx.recv_timeout(Duration::from_secs(60)) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => break,
            };
            if text.trim().is_empty() {
                let _ = v.Speak(PCWSTR::null(), SPF_PURGEBEFORESPEAK.0 as u32, None);
                continue;
            }
            // (no voice for his language: he stays quiet, rather than read it like a foreigner)
            let Some(t) = voices[l as usize].get_or_insert_with(|| voice(l)).clone() else { continue };
            v.SetVoice(&t)?;
            let _ = v.Speak(&HSTRING::from(text), now, None);
        }
        Ok(())
    }
}

/// A man's voice if there is one; British for English.
unsafe fn voice(l: Lang) -> Option<ISpObjectToken> {
    for lang in l.of("41A 101A", "809 409 C09 1009 4009").split(' ') {
        for id in [w!("HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Speech_OneCore\\Voices"), w!("HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Speech\\Voices")] {
            // (each takes an id once)
            let cat: ISpObjectTokenCategory = CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL).ok()?;
            if cat.SetId(id, false).is_err() {
                continue;
            }
            let Ok(e) = cat.EnumTokens(&HSTRING::from(format!("Language={lang}")), w!("Gender=Male")) else { continue };
            let (mut t, mut n) = (None, 0u32);
            if e.Next(1, &mut t, Some(&mut n)).is_ok() && n == 1 && t.is_some() {
                return t;
            }
        }
    }
    None
}

/// For the switches: which languages he can speak aloud here.
pub fn known() -> [bool; 2] {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        [voice(Lang::Hr).is_some(), voice(Lang::En).is_some()]
    }
}
