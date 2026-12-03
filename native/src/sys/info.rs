// Network, radios, light/dark theme, media playing, monitor brightness, weather, system
// stats and "About This PC". The slow ones are called from the worker thread.
use windows::core::*;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::util::WStr;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wifi {
    pub has_wifi: bool,
    pub connected: bool,
    pub ssid: Option<String>,
    pub signal: Option<u32>,
}

pub fn wifi() -> Wifi {
    let mut out = Wifi::default();
    unsafe {
        let mut ver = 0u32;
        let mut h = HANDLE::default();
        if WlanOpenHandle(2, None, &mut ver, &mut h) != 0 {
            return out;
        }
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(h, None, &mut list) == 0 && !list.is_null() {
            let l = &*list;
            let items = std::slice::from_raw_parts(l.InterfaceInfo.as_ptr(), l.dwNumberOfItems as usize);
            out.has_wifi = !items.is_empty();
            for it in items {
                if it.isState == wlan_interface_state_connected {
                    out.connected = true;
                    let mut size = 0u32;
                    let mut data: *mut std::ffi::c_void = std::ptr::null_mut();
                    if WlanQueryInterface(h, &it.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None) == 0 && !data.is_null() {
                        let a = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                        let s = &a.wlanAssociationAttributes.dot11Ssid;
                        out.ssid = Some(String::from_utf8_lossy(&s.ucSSID[..(s.uSSIDLength as usize).min(32)]).to_string());
                        out.signal = Some(a.wlanAssociationAttributes.wlanSignalQuality);
                        WlanFreeMemory(data);
                    }
                    break;
                }
            }
            WlanFreeMemory(list as _);
        }
        WlanCloseHandle(h, None);
    }
    out
}

/// Bluetooth radio: Some(on) if there is one.
pub fn bluetooth() -> Option<bool> {
    use windows::Devices::Radios::*;
    let radios = Radio::GetRadiosAsync().ok()?.join().ok()?;
    for r in radios {
        if r.Kind().ok()? == RadioKind::Bluetooth {
            return Some(r.State().ok()? == RadioState::On);
        }
    }
    None
}
pub fn set_bluetooth(on: bool) {
    use windows::Devices::Radios::*;
    let _ = (|| -> Result<()> {
        let _ = Radio::RequestAccessAsync()?.join();
        for r in Radio::GetRadiosAsync()?.join()? {
            if r.Kind()? == RadioKind::Bluetooth {
                let _ = r.SetStateAsync(if on { RadioState::On } else { RadioState::Off })?.join();
            }
        }
        Ok(())
    })();
}

const PERSONALIZE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";

fn reg_dword(root: HKEY, path: &str, name: &str) -> Option<u32> {
    let p = WStr::new(path);
    let n = WStr::new(name);
    let mut v = 0u32;
    let mut size = 4u32;
    unsafe {
        if RegGetValueW(root, p.pcwstr(), n.pcwstr(), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as _), Some(&mut size)).is_ok() {
            return Some(v);
        }
    }
    None
}
pub fn reg_string(root: HKEY, path: &str, name: &str) -> Option<String> {
    let p = WStr::new(path);
    let n = WStr::new(name);
    let mut buf = vec![0u16; 512];
    let mut size = (buf.len() * 2) as u32;
    unsafe {
        if RegGetValueW(root, p.pcwstr(), n.pcwstr(), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut size)).is_ok() {
            return Some(crate::util::from_wide(&buf));
        }
    }
    None
}

pub fn dark_mode() -> bool {
    reg_dword(HKEY_CURRENT_USER, PERSONALIZE, "AppsUseLightTheme").map(|v| v == 0).unwrap_or(false)
}
pub fn set_dark_mode(dark: bool) {
    unsafe {
        let p = WStr::new(PERSONALIZE);
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, p.pcwstr(), None, KEY_SET_VALUE, &mut key).is_ok() {
            let v: u32 = if dark { 0 } else { 1 };
            for name in ["AppsUseLightTheme", "SystemUsesLightTheme"] {
                let n = WStr::new(name);
                let _ = RegSetValueExW(key, n.pcwstr(), None, REG_DWORD, Some(&v.to_le_bytes()));
            }
            let _ = RegCloseKey(key);
        }
        let s = WStr::new("ImmersiveColorSet");
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(s.0.as_ptr() as isize), SMTO_ABORTIFHUNG, 2000, None);
    }
}

// ------------------------------------------------------------------ media
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub app: String,
}

pub fn media() -> Option<Media> {
    use windows::Media::Control::*;
    let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok()?.join().ok()?;
    let s = mgr.GetCurrentSession().ok()?;
    let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let playing = s.GetPlaybackInfo().ok().and_then(|i| i.PlaybackStatus().ok()).map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing).unwrap_or(false);
    Some(Media { title: props.Title().map(|h| h.to_string()).unwrap_or_default(), artist: props.Artist().map(|h| h.to_string()).unwrap_or_default(), playing, app: s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default() })
}

pub fn media_cmd(cmd: &str) {
    use windows::Media::Control::*;
    let _ = (|| -> Result<()> {
        let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?;
        let s = mgr.GetCurrentSession()?;
        let _ = match cmd {
            "prev" => s.TrySkipPreviousAsync()?.join(),
            "next" => s.TrySkipNextAsync()?.join(),
            _ => s.TryTogglePlayPauseAsync()?.join(),
        };
        Ok(())
    })();
}

// ------------------------------------------------------------------ monitor brightness (DDC/CI)
#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub index: usize,
    pub label: String,
    pub min: u32,
    pub max: u32,
    pub value: u32,
}

unsafe extern "system" fn mon_cb(m: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
    (*(lp.0 as *mut Vec<HMONITOR>)).push(m);
    TRUE
}

fn physical_monitors() -> Vec<PHYSICAL_MONITOR> {
    let mut mons: Vec<HMONITOR> = vec![];
    let mut out = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(mon_cb), LPARAM(&mut mons as *mut _ as isize));
        for m in mons {
            let mut n = 0u32;
            if GetNumberOfPhysicalMonitorsFromHMONITOR(m, &mut n).is_ok() && n > 0 {
                let mut v = vec![PHYSICAL_MONITOR::default(); n as usize];
                if GetPhysicalMonitorsFromHMONITOR(m, &mut v).is_ok() {
                    out.extend(v);
                }
            }
        }
    }
    out
}

pub fn monitors() -> Vec<Monitor> {
    let pm = physical_monitors();
    let mut out = vec![];
    for (i, p) in pm.iter().enumerate() {
        let (mut mn, mut cur, mut mx) = (0u32, 0u32, 0u32);
        unsafe {
            if GetMonitorBrightness(p.hPhysicalMonitor, &mut mn, &mut cur, &mut mx) != 0 && mx > mn {
                let desc = p.szPhysicalMonitorDescription;
                let label = crate::util::from_wide(&desc);
                out.push(Monitor { index: i, label: if label.is_empty() { format!("Display {}", i + 1) } else { label }, min: mn, max: mx, value: cur });
            }
        }
    }
    unsafe {
        let _ = DestroyPhysicalMonitors(&pm);
    }
    out
}

pub fn set_monitor(index: usize, value: u32) {
    let pm = physical_monitors();
    if let Some(p) = pm.get(index) {
        unsafe {
            SetMonitorBrightness(p.hPhysicalMonitor, value);
        }
    }
    unsafe {
        let _ = DestroyPhysicalMonitors(&pm);
    }
}

// ------------------------------------------------------------------ http (weather)
pub fn http_get(host: &str, path: &str) -> Option<String> {
    unsafe {
        let agent = WStr::new("MacDesktop/2");
        let s = WinHttpOpen(agent.pcwstr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if s.is_null() {
            return None;
        }
        let _ = WinHttpSetTimeouts(s, 8000, 8000, 12000, 12000);
        let h = WStr::new(host);
        let c = WinHttpConnect(s, h.pcwstr(), 443, 0);
        let mut body = None;
        if !c.is_null() {
            let p = WStr::new(path);
            let get = WStr::new("GET");
            let r = WinHttpOpenRequest(c, get.pcwstr(), p.pcwstr(), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE);
            if !r.is_null() {
                if WinHttpSendRequest(r, None, None, 0, 0, 0).is_ok() && WinHttpReceiveResponse(r, std::ptr::null_mut()).is_ok() {
                    let mut data = vec![];
                    loop {
                        let mut avail = 0u32;
                        if WinHttpQueryDataAvailable(r, &mut avail).is_err() || avail == 0 {
                            break;
                        }
                        let mut buf = vec![0u8; avail as usize];
                        let mut read = 0u32;
                        if WinHttpReadData(r, buf.as_mut_ptr() as _, avail, &mut read).is_err() || read == 0 {
                            break;
                        }
                        data.extend_from_slice(&buf[..read as usize]);
                        if data.len() > 2_000_000 {
                            break;
                        }
                    }
                    body = Some(String::from_utf8_lossy(&data).to_string());
                }
                let _ = WinHttpCloseHandle(r);
            }
            let _ = WinHttpCloseHandle(c);
        }
        let _ = WinHttpCloseHandle(s);
        body
    }
}

fn url_enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
pub struct Weather {
    pub place: String,
    pub temp: f32,
    pub feels: f32,
    pub code: i32,
    pub is_day: bool,
    pub hi: f32,
    pub lo: f32,
    pub hourly: Vec<(String, f32, i32)>,
    pub error: Option<String>,
}

pub fn weather(city: &str, fahrenheit: bool) -> Weather {
    let err = |e: &str| Weather { error: Some(e.into()), ..Default::default() };
    if city.trim().is_empty() {
        return err("no-city");
    }
    let Some(g) = http_get("geocoding-api.open-meteo.com", &format!("/v1/search?count=1&language=en&format=json&name={}", url_enc(city.trim()))) else { return err("offline") };
    let g: serde_json::Value = serde_json::from_str(&g).unwrap_or_default();
    let place = &g["results"][0];
    if place.is_null() {
        return err("not-found");
    }
    let (lat, lon) = (place["latitude"].as_f64().unwrap_or(0.0), place["longitude"].as_f64().unwrap_or(0.0));
    let path = format!(
        "/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,weather_code,is_day,apparent_temperature&daily=temperature_2m_max,temperature_2m_min&hourly=temperature_2m,weather_code&forecast_days=2&timezone=auto&temperature_unit={}",
        if fahrenheit { "fahrenheit" } else { "celsius" }
    );
    let Some(w) = http_get("api.open-meteo.com", &path) else { return err("offline") };
    let w: serde_json::Value = serde_json::from_str(&w).unwrap_or_default();
    if w["current"].is_null() {
        return err("failed");
    }
    let cur_time = w["current"]["time"].as_str().unwrap_or("").chars().take(13).collect::<String>();
    let times: Vec<String> = w["hourly"]["time"].as_array().map(|a| a.iter().filter_map(|t| t.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
    let now_idx = times.iter().position(|t| t.as_str() >= cur_time.as_str()).unwrap_or(0);
    let hourly = (0..6)
        .filter_map(|i| {
            let k = now_idx + i;
            Some((times.get(k)?.clone(), w["hourly"]["temperature_2m"][k].as_f64()? as f32, w["hourly"]["weather_code"][k].as_i64()? as i32))
        })
        .collect();
    Weather {
        place: place["name"].as_str().unwrap_or("").into(),
        temp: w["current"]["temperature_2m"].as_f64().unwrap_or(0.0) as f32,
        feels: w["current"]["apparent_temperature"].as_f64().unwrap_or(0.0) as f32,
        code: w["current"]["weather_code"].as_i64().unwrap_or(0) as i32,
        is_day: w["current"]["is_day"].as_i64().unwrap_or(1) == 1,
        hi: w["daily"]["temperature_2m_max"][0].as_f64().unwrap_or(0.0) as f32,
        lo: w["daily"]["temperature_2m_min"][0].as_f64().unwrap_or(0.0) as f32,
        hourly,
        error: None,
    }
}

pub fn weather_text(code: i32) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mostly Clear",
        2 => "Partly Cloudy",
        3 => "Cloudy",
        45 | 48 => "Fog",
        51..=57 => "Drizzle",
        61..=67 => "Rain",
        71..=77 => "Snow",
        80..=82 => "Showers",
        85 | 86 => "Snow Showers",
        95..=99 => "Thunderstorm",
        _ => "—",
    }
}

// ------------------------------------------------------------------ stats + about
pub struct Cpu {
    prev: Option<(u64, u64)>,
    pub pct: f32,
}
impl Cpu {
    pub fn new() -> Cpu {
        Cpu { prev: None, pct: 0.0 }
    }
    pub fn sample(&mut self) {
        let (mut idle, mut kern, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        unsafe {
            if GetSystemTimes(Some(&mut idle), Some(&mut kern), Some(&mut user)).is_err() {
                return;
            }
        }
        let f = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
        let (i, total) = (f(idle), f(kern) + f(user));
        if let Some((pi, pt)) = self.prev {
            let dt = total.saturating_sub(pt);
            if dt > 0 {
                self.pct = (100.0 * (1.0 - (i.saturating_sub(pi)) as f32 / dt as f32)).clamp(0.0, 100.0);
            }
        }
        self.prev = Some((i, total));
    }
}

pub fn memory() -> (u64, u64) {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe {
        let _ = GlobalMemoryStatusEx(&mut m);
    }
    (m.ullTotalPhys, m.ullTotalPhys - m.ullAvailPhys)
}

pub fn disk() -> Option<(u64, u64)> {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\";
    let d = WStr::new(&drive);
    let (mut free, mut total, mut tfree) = (0u64, 0u64, 0u64);
    unsafe {
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(d.pcwstr(), Some(&mut free), Some(&mut total), Some(&mut tfree)).ok()?;
    }
    Some((total, total - free))
}

pub fn uptime() -> u64 {
    unsafe { GetTickCount64() / 1000 }
}

#[derive(Clone, Debug, Default)]
pub struct About {
    pub os: String,
    pub version: String,
    pub cpu: String,
    pub cores: u32,
    pub memory: String,
    pub gpu: String,
    pub display: String,
    pub host: String,
    pub user: String,
}

pub fn about() -> About {
    let nt = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
    let build: u32 = reg_string(HKEY_LOCAL_MACHINE, nt, "CurrentBuildNumber").and_then(|s| s.parse().ok()).unwrap_or(0);
    let edition = reg_string(HKEY_LOCAL_MACHINE, nt, "EditionID").unwrap_or_default();
    let edition = match edition.as_str() {
        "Core" => "Home".to_string(),
        "Professional" => "Pro".to_string(),
        e => e.to_string(),
    };
    let ubr = reg_dword(HKEY_LOCAL_MACHINE, nt, "UBR");
    let dv = reg_string(HKEY_LOCAL_MACHINE, nt, "DisplayVersion").unwrap_or_default();
    let cpu = reg_string(HKEY_LOCAL_MACHINE, "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0", "ProcessorNameString").unwrap_or_else(|| "Unknown".into());
    let mut si = SYSTEM_INFO::default();
    unsafe { GetSystemInfo(&mut si) };
    let (total, _) = memory();
    let gpu = unsafe {
        use windows::Win32::Graphics::Dxgi::*;
        CreateDXGIFactory1::<IDXGIFactory1>().ok().and_then(|f| f.EnumAdapters1(0).ok()).and_then(|a| a.GetDesc1().ok()).map(|d| crate::util::from_wide(&d.Description)).unwrap_or_default()
    };
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let mut hb = [0u16; 256];
    let mut hl = hb.len() as u32;
    unsafe {
        let _ = GetComputerNameExW(ComputerNameDnsHostname, Some(PWSTR(hb.as_mut_ptr())), &mut hl);
    }
    About {
        os: format!("Windows {} {}", if build >= 22000 { 11 } else { 10 }, edition).trim().to_string(),
        version: format!("{dv} (Build {build}{})", ubr.map(|u| format!(".{u}")).unwrap_or_default()).trim().to_string(),
        cpu: cpu.trim().to_string(),
        cores: si.dwNumberOfProcessors,
        memory: format!("{} GB", (total as f64 / 1024f64.powi(3)).round()),
        gpu,
        display: format!("{w} × {h}"),
        host: crate::util::from_wide(&hb),
        user: super::win::user_name(),
    }
}

// ------------------------------------------------------------------ device batteries
/// Battery levels the devices report to Windows (Bluetooth headphones, mice, keyboards,
/// controllers): (name, percent), one per device. Devices on a vendor receiver that tell
/// Windows nothing (many 2.4 GHz combos) are not here.
pub fn device_batteries() -> Vec<(String, u8)> {
    use windows::Win32::Devices::DeviceAndDriverInstallation::*;
    use windows::Win32::Devices::Properties::*;
    let battery = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };
    let mut out: Vec<(String, u8)> = vec![];
    unsafe {
        let mut len = 0u32;
        if CM_Get_Device_ID_List_SizeW(&mut len, PCWSTR::null(), CM_GETIDLIST_FILTER_PRESENT) != CR_SUCCESS || len == 0 {
            return out;
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_ID_ListW(PCWSTR::null(), &mut buf, CM_GETIDLIST_FILTER_PRESENT) != CR_SUCCESS {
            return out;
        }
        for id in buf.split(|&c| c == 0).filter(|s| !s.is_empty()) {
            let mut z = id.to_vec();
            z.push(0);
            let mut dn = 0u32;
            if CM_Locate_DevNodeW(&mut dn, PCWSTR(z.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
                continue;
            }
            let mut ty = DEVPROPTYPE(0);
            let mut b = [0u8; 4];
            let mut sz = b.len() as u32;
            if CM_Get_DevNode_PropertyW(dn, &battery, &mut ty, Some(b.as_mut_ptr()), &mut sz, 0) != CR_SUCCESS || sz == 0 {
                continue;
            }
            let pct = b[0].min(100);
            let mut nb = [0u16; 256];
            let mut ns = (nb.len() * 2) as u32;
            if CM_Get_DevNode_PropertyW(dn, &DEVPKEY_Device_FriendlyName, &mut ty, Some(nb.as_mut_ptr() as *mut u8), &mut ns, 0) != CR_SUCCESS {
                continue;
            }
            let name = from_wide_z(&nb);
            let name = clean_device_name(&name);
            if !name.is_empty() && !out.iter().any(|o| o.0 == name) {
                out.push((name, pct));
            }
        }
    }
    out.sort();
    out
}

fn from_wide_z(w: &[u16]) -> String {
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n])
}

/// "Redmi Buds 6 Active Hands-Free AG" -> "Redmi Buds 6 Active".
fn clean_device_name(n: &str) -> String {
    let mut s = n.trim().to_string();
    for suffix in [" Hands-Free AG", " Hands-Free", " Stereo", " Avrcp Transport", " - Find My", " LE"] {
        if let Some(t) = s.strip_suffix(suffix) {
            s = t.trim().to_string();
        }
    }
    s
}
