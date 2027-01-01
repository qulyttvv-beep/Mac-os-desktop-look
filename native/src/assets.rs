// What the app draws with and hands out, built into the exe: it runs from any folder, alone.
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Inter (variable): the Latin letters, and those with accents.
pub const FONTS: [&[u8]; 2] = [include_bytes!("../assets/inter-latin-wght-normal.woff2"), include_bytes!("../assets/inter-latin-ext-wght-normal.woff2")];
/// Glyphs and app icons as SVG.
pub const SVG: &str = include_str!("../assets/svg.json");

type Files = &'static [(&'static str, &'static [u8])];
macro_rules! files {
    ($dir:literal $ext:literal $($name:literal)*) => { &[$(($name, include_bytes!(concat!("../assets/", $dir, "/", $name, $ext)) as &[u8])),*] };
}
/// The pictures of our own apps (`--bake-icons` makes them).
const ICONS: Files = files!("icons" ".png"
    "airpods" "bagley" "calculator" "calendar" "clock" "compass" "downloads" "finder" "folder" "game" "generic" "headphones"
    "launchpad" "lock" "mail" "music" "notes" "photos" "settings" "store" "terminal" "trash" "trashFull" "weather");
const CHROME_EQ: Files = files!("chrome-eq" "" "background.js" "content.js" "eq.js" "manifest.json" "popup.css" "popup.html" "popup.js");

/// The PNG of one of our icons.
pub fn icon(key: &str) -> Option<&'static [u8]> {
    ICONS.iter().find(|(n, _)| *n == key).map(|(_, png)| *png)
}

/// The folder with the equalizer for Chrome, which loads it from there every time it starts.
/// One that lies next to the exe stays the one (a copy that came as a folder has it); else
/// it is written to the app's data, and again when this version's is a different one.
pub fn chrome_eq() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let near = crate::util::exe_dir().join("assets").join("chrome-eq");
        if near.join("manifest.json").is_file() {
            return near;
        }
        let dir = eq_dir();
        unpack(CHROME_EQ, &dir);
        dir
    })
}
fn eq_dir() -> PathBuf {
    crate::util::data_dir().join("chrome-eq")
}
/// At the start: what Chrome has already loaded from the app's data becomes this version's.
pub fn renew_chrome_eq() {
    if eq_dir().is_dir() {
        chrome_eq();
    }
}

fn unpack(files: Files, dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    for (name, body) in files {
        let p = dir.join(name);
        if std::fs::read(&p).ok().as_deref() != Some(*body) {
            if let Err(e) = std::fs::write(&p, body) {
                log!("[assets] {name}: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_built_in() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        for (dir, ext, have) in [("icons", ".png", ICONS), ("chrome-eq", "", CHROME_EQ)] {
            let mut there: Vec<String> = std::fs::read_dir(root.join(dir)).unwrap().map(|f| f.unwrap().file_name().to_string_lossy().into_owned()).collect();
            let mut ours: Vec<String> = have.iter().map(|(n, _)| format!("{n}{ext}")).collect();
            there.sort();
            ours.sort();
            assert_eq!(there, ours, "{dir}");
        }
        assert!(icon("finder").unwrap().starts_with(b"\x89PNG") && icon("../finder").is_none() && icon("").is_none());
        let svg: serde_json::Value = serde_json::from_str(SVG).unwrap();
        assert!(svg["glyph"].as_object().is_some_and(|g| g.len() > 10));
    }

    #[test]
    fn the_equalizer_is_written_once() {
        let dir = std::env::temp_dir().join(format!("mac-desktop-eq-{}", std::process::id()));
        unpack(CHROME_EQ, &dir);
        let when = |n: &str| std::fs::metadata(dir.join(n)).unwrap().modified().unwrap();
        let (a, b) = (when("eq.js"), when("popup.js"));
        std::fs::write(dir.join("popup.js"), "an older one").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        unpack(CHROME_EQ, &dir);
        assert_eq!(when("eq.js"), a);
        assert!(when("popup.js") > b);
        assert_eq!(std::fs::read(dir.join("popup.js")).unwrap(), CHROME_EQ.iter().find(|f| f.0 == "popup.js").unwrap().1);
        for (n, _) in CHROME_EQ {
            std::fs::remove_file(dir.join(n)).unwrap();
        }
        std::fs::remove_dir(&dir).unwrap();
    }
}
