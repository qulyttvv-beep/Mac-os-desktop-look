// Settings in %APPDATA%\Mac Desktop\settings.json — the same file and schema as the
// Electron build, so switching between them keeps everything. Never silently replaces
// someone's settings: tolerates a BOM, falls back to the last good backup, and sets an
// unreadable file aside instead of overwriting it.
use serde_json::{json, Value};
use std::path::PathBuf;

pub fn defaults() -> Value {
    json!({
      "games": { "keep": true, "fill": [] },
      "dock": { "autohide": true, "magnify": true, "size": 52, "magnifyScale": 1.75, "recent": true, "numbers": true, "pinned": null },
      "menubar": { "reserve": true, "allDisplays": false, "clock24": false, "seconds": false, "showDate": true, "showBattery": true, "extras": true, "input": true, "volumeKeys": true },
      "startMenu": { "winKey": true, "pinned": null, "recent": true },
      "appearance": { "liquidGlass": true, "widgetStyle": "glass", "snapWidgets": true },
      "wallpaper": { "on": true, "scene": "obsidian", "span": false, "quality": "balanced", "fps": 60, "audio": true, "mouse": true },
      "hideTaskbar": true,
      "openAtLogin": true,
      "boot": { "on": true, "sound": true },
      "lock": { "mac": true, "picture": true, "afterIdle": false, "windowsAfter": 0 },
      "airpods": { "card": true, "earPause": true, "lowBattery": true },
      "batteries": { "low": true },
      "brightness": { "keys": true },
      "bagley": { "on": true, "voice": true, "lang": "auto", "local": true, "timers": [] },
      "widgets": {
        "clock": { "on": true, "x": null, "y": null },
        "weather": { "on": true, "x": null, "y": null, "city": "", "units": "auto" },
        "calendar": { "on": true, "x": null, "y": null },
        "system": { "on": true, "x": null, "y": null },
        "notes": { "on": true, "x": null, "y": null, "text": "" }
      },
      "_taskbar": { "hiddenByUs": false, "originalState": 2 }
    })
}

fn merge(base: &Value, over: &Value) -> Value {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            let mut out = b.clone();
            for (k, v) in o {
                let nv = match b.get(k) {
                    Some(bv) if bv.is_object() && v.is_object() => merge(bv, v),
                    _ => v.clone(),
                };
                out.insert(k.clone(), nv);
            }
            Value::Object(out)
        }
        (b, _) => b.clone(),
    }
}

pub struct Settings {
    pub data: Value,
    file: PathBuf,
    dirty_at: Option<f64>,
}

fn read(p: &std::path::Path) -> Option<Value> {
    let text = std::fs::read_to_string(p).ok()?;
    let text = text.trim_start_matches('\u{feff}');
    let v: Value = serde_json::from_str(text).ok()?;
    if v.is_object() {
        Some(v)
    } else {
        None
    }
}

impl Settings {
    pub fn load() -> Settings {
        Settings::load_from(crate::util::data_dir().join("settings.json"))
    }
    fn load_from(file: PathBuf) -> Settings {
        let backup = file.with_extension("json.bak");
        let mut data = defaults();
        if let Some(stored) = read(&file) {
            data = merge(&data, &stored);
            let _ = std::fs::copy(&file, &backup);
        } else if file.exists() {
            if let Some(b) = read(&backup) {
                data = merge(&data, &b);
            }
            let stamp = (crate::util::now() * 1000.0) as u64 + std::process::id() as u64;
            let _ = std::fs::rename(&file, file.with_file_name(format!("settings.unreadable-{stamp}.json")));
        }
        // (the first three are the Electron build's; they show as Flux here)
        let scene = data["wallpaper"]["scene"].as_str().unwrap_or("").to_string();
        if !["obsidian", "gummy", "warp"].contains(&scene.as_str()) && !crate::wall::known_scene(&scene) {
            data["wallpaper"]["scene"] = json!("obsidian");
        }
        Settings { data, file, dirty_at: None }
    }

    pub fn get(&self, path: &str) -> &Value {
        let mut v = &self.data;
        for k in path.split('.') {
            v = match v.get(k) {
                Some(x) => x,
                None => return &Value::Null,
            };
        }
        v
    }
    pub fn bool(&self, path: &str) -> bool {
        self.get(path).as_bool().unwrap_or(false)
    }
    pub fn f(&self, path: &str, d: f64) -> f64 {
        self.get(path).as_f64().unwrap_or(d)
    }
    pub fn str(&self, path: &str) -> String {
        self.get(path).as_str().unwrap_or("").to_string()
    }

    pub fn set(&mut self, path: &str, value: Value) {
        let keys: Vec<&str> = path.split('.').collect();
        let mut o = &mut self.data;
        for k in &keys[..keys.len() - 1] {
            if !o.get(*k).map(|v| v.is_object()).unwrap_or(false) {
                o[*k] = json!({});
            }
            o = o.get_mut(*k).unwrap();
        }
        o[keys[keys.len() - 1]] = value;
        self.dirty_at = Some(crate::util::now());
    }

    /// Write pending changes ~300 ms after the last one (call often).
    pub fn tick(&mut self) {
        if let Some(t) = self.dirty_at {
            if crate::util::now() - t > 0.3 {
                self.save_now();
            }
        }
    }
    pub fn save_now(&mut self) {
        self.dirty_at = None;
        if let Ok(text) = serde_json::to_string_pretty(&self.data) {
            let tmp = self.file.with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, &self.file);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_world_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("macdesktop-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        for (stored, read) in [("dancers", "dancers"), ("space", "space"), ("ocean", "ocean"), ("flux", "flux"), ("gummy", "gummy"), ("no such world", "obsidian")] {
            std::fs::write(&file, json!({ "wallpaper": { "scene": stored }, "own": 1 }).to_string()).unwrap();
            let s = Settings::load_from(file.clone());
            assert_eq!(s.str("wallpaper.scene"), read);
            assert_eq!(s.f("own", 0.0), 1.0);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
