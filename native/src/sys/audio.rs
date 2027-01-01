// Sound: output volume and mute, microphone level, the list of devices and which one is
// the default (Core Audio; switching uses the shell's policy-config interface).
use windows::core::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

use crate::util::{from_pwstr, WStr};

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub level: f32,
    pub muted: bool,
}

const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn endpoint(flow: EDataFlow) -> Result<IAudioEndpointVolume> {
    unsafe {
        let dev = enumerator()?.GetDefaultAudioEndpoint(flow, eConsole)?;
        dev.Activate(CLSCTX_ALL, None)
    }
}

pub fn volume(flow_in: bool) -> Option<Level> {
    let ep = endpoint(if flow_in { eCapture } else { eRender }).ok()?;
    unsafe { Some(Level { level: ep.GetMasterVolumeLevelScalar().ok()?, muted: ep.GetMute().ok()?.as_bool() }) }
}

pub fn set_volume(flow_in: bool, v: f32) {
    if let Ok(ep) = endpoint(if flow_in { eCapture } else { eRender }) {
        unsafe {
            let _ = ep.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null());
        }
    }
}
/// One press of a volume key, in Windows' steps of two percent; the sound comes back with it.
pub fn step_volume(up: bool) -> Option<Level> {
    let ep = endpoint(eRender).ok()?;
    unsafe {
        let level = stepped(ep.GetMasterVolumeLevelScalar().ok()?, up);
        ep.SetMasterVolumeLevelScalar(level, std::ptr::null()).ok()?;
        if ep.GetMute().is_ok_and(|m| m.as_bool()) {
            let _ = ep.SetMute(false, std::ptr::null());
        }
        Some(Level { level, muted: false })
    }
}
fn stepped(now: f32, up: bool) -> f32 {
    let x = now * 50.0;
    (if up { (x + 0.02).floor() + 1.0 } else { (x - 0.02).ceil() - 1.0 } / 50.0).clamp(0.0, 1.0)
}

pub fn set_mute(flow_in: bool, m: bool) {
    if let Ok(ep) = endpoint(if flow_in { eCapture } else { eRender }) {
        unsafe {
            let _ = ep.SetMute(m, std::ptr::null());
        }
    }
}

fn name_of(dev: &IMMDevice) -> String {
    unsafe {
        dev.OpenPropertyStore(STGM_READ).ok().and_then(|ps| ps.GetValue(&PKEY_DEVICE_FRIENDLY_NAME).ok()).map(|v| v.to_string()).unwrap_or_default()
    }
}

pub fn devices(flow_in: bool) -> Vec<Device> {
    let mut out = vec![];
    let flow = if flow_in { eCapture } else { eRender };
    unsafe {
        let Ok(en) = enumerator() else { return out };
        let def = en.GetDefaultAudioEndpoint(flow, eConsole).ok().and_then(|d| d.GetId().ok()).map(|p| from_pwstr(p)).unwrap_or_default();
        let Ok(col) = en.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else { return out };
        let n = col.GetCount().unwrap_or(0);
        for i in 0..n {
            if let Ok(d) = col.Item(i) {
                let id = d.GetId().map(|p| from_pwstr(p)).unwrap_or_default();
                out.push(Device { name: name_of(&d), is_default: id == def, id });
            }
        }
    }
    out
}

/// Make a device the default for every role (IPolicyConfig::SetDefaultEndpoint).
pub fn set_default(id: &str) {
    const CLSID_POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const IID_POLICY: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    unsafe {
        let Ok(unk) = CoCreateInstance::<_, IUnknown>(&CLSID_POLICY, None, CLSCTX_ALL) else { return };
        let mut p: *mut std::ffi::c_void = std::ptr::null_mut();
        if unk.query(&IID_POLICY, &mut p).is_err() || p.is_null() {
            return;
        }
        // vtable: IUnknown (3) + 10 methods before SetDefaultEndpoint
        let vt = *(p as *const *const usize);
        let f: extern "system" fn(*mut std::ffi::c_void, PCWSTR, i32) -> HRESULT = std::mem::transmute(*vt.add(13));
        let w = WStr::new(id);
        for role in 0..3 {
            let _ = f(p, w.pcwstr(), role);
        }
        let rel: extern "system" fn(*mut std::ffi::c_void) -> u32 = std::mem::transmute(*vt.add(2));
        rel(p);
    }
}

pub fn short_name(n: &str) -> String {
    match n.find(" (") {
        Some(i) if n.ends_with(')') => n[..i].to_string(),
        _ => n.to_string(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn volume_steps() {
        let s = |v: f32, up| (super::stepped(v, up) * 100.0).round() as i32;
        assert_eq!([s(0.5, true), s(0.5, false), s(0.33, true), s(0.33, false)], [52, 48, 34, 32]);
        assert_eq!([s(1.0, true), s(0.0, false), s(0.01, false), s(0.99, true)], [100, 0, 0, 100]);
        // a hundred presses lead all the way
        let mut v = 0.0;
        for _ in 0..50 {
            v = super::stepped(v, true);
        }
        assert_eq!(v, 1.0);
    }
}
