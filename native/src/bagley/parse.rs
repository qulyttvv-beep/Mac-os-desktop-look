// What the model does not say: the numbers, percentages, durations, times and days in a sentence,
// the app or the town it names (inflected, misspelt, written as it is said), sums and units, and
// the rest of it for a search or a note. Croatian and English, by rules only.
use super::model::plain;

// ------------------------------------------------------------------ words
#[derive(Clone, Debug, PartialEq)]
pub struct Tok {
    /// lower case, no diacritics
    pub w: String,
    /// where it is in the sentence (bytes)
    pub at: usize,
    pub end: usize,
}

/// A sentence in words. "5min" is two, "7:30" one, "chrome-a" is chrome, signs stand alone.
pub fn toks(text: &str) -> Vec<Tok> {
    let cs: Vec<(usize, char)> = text.char_indices().collect();
    let at = |i: usize| cs.get(i).map(|c| c.1).unwrap_or(' ');
    let pos = |i: usize| cs.get(i).map(|c| c.0).unwrap_or(text.len());
    let mut out: Vec<Tok> = vec![];
    let mut i = 0;
    while i < cs.len() {
        let c = at(i);
        let st = i;
        if c.is_ascii_digit() {
            while at(i).is_ascii_digit() || (matches!(at(i), '.' | ',' | ':') && at(i + 1).is_ascii_digit()) {
                i += 1;
            }
            out.push(Tok { w: text[pos(st)..pos(i)].to_string(), at: pos(st), end: pos(i) });
        } else if c.is_alphanumeric() {
            while at(i).is_alphanumeric() || (matches!(at(i), '\'' | '’' | '.') && at(i + 1).is_alphanumeric()) || matches!(at(i), '\u{301}' | '\u{30c}') {
                i += 1;
            }
            let w: String = plain(&text[pos(st)..pos(i)]).chars().filter(|c| !matches!(c, '\'' | '’' | '\u{301}' | '\u{30c}')).collect();
            out.push(Tok { w, at: pos(st), end: pos(i) });
            // the case ending people hang on a foreign name: chrome-a, windows-e
            if at(i) == '-' && at(i + 1).is_alphabetic() {
                let mut j = i + 1;
                while at(j).is_alphanumeric() {
                    j += 1;
                }
                if j - i <= 3 {
                    i = j;
                }
            }
        } else {
            i += 1;
            if "+-*/%^=()×÷".contains(c) {
                let w = match c {
                    '×' => "*".into(),
                    '÷' => "/".into(),
                    c => c.to_string(),
                };
                out.push(Tok { w, at: pos(st), end: pos(i) });
            }
        }
    }
    out
}

pub fn has(t: &[Tok], words: &[&str]) -> bool {
    t.iter().any(|t| words.contains(&t.w.as_str()))
}

/// Some words in a row, anywhere.
pub fn has_row(t: &[Tok], row: &str) -> bool {
    find_row(t, row).is_some()
}
pub fn find_row(t: &[Tok], row: &str) -> Option<(usize, usize)> {
    let r: Vec<&str> = row.split(' ').collect();
    (0..t.len()).find(|&i| t.len() >= i + r.len() && r.iter().zip(&t[i..]).all(|(a, b)| *a == b.w)).map(|i| (i, i + r.len()))
}

/// How many slips of a finger are between two words (a swap counts as one).
pub fn slips(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (n, m) = (a.len(), b.len());
    if n.abs_diff(m) > 3 {
        return 9;
    }
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for i in 0..=n {
        for j in 0..=m {
            d[i][j] = if i == 0 || j == 0 {
                i + j
            } else {
                let mut v = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + (a[i - 1] != b[j - 1]) as usize);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    v = v.min(d[i - 2][j - 2] + 1);
                }
                v
            };
        }
    }
    d[n][m]
}

/// One of a few words, maybe with a typo in it.
fn like(w: &str, words: &[&str]) -> bool {
    words.contains(&w) || (w.len() >= 6 && words.iter().any(|x| x.len() >= 6 && slips(w, x) <= 1))
}

// ------------------------------------------------------------------ numbers
const ONES: [(&str, f64); 62] = [
    ("nula", 0.0), ("nulu", 0.0), ("jedan", 1.0), ("jedna", 1.0), ("jednu", 1.0), ("jedno", 1.0), ("jednom", 1.0), ("dva", 2.0), ("dvije", 2.0), ("dvi", 2.0), ("dvje", 2.0), ("tri", 3.0), ("cetiri", 4.0), ("cetri", 4.0), ("pet", 5.0), ("sest", 6.0), ("sedam", 7.0), ("osam", 8.0), ("devet", 9.0),
    ("deset", 10.0), ("jedanaest", 11.0), ("dvanaest", 12.0), ("trinaest", 13.0), ("cetrnaest", 14.0), ("petnaest", 15.0), ("sesnaest", 16.0), ("sedamnaest", 17.0), ("osamnaest", 18.0), ("devetnaest", 19.0),
    ("zero", 0.0), ("one", 1.0), ("two", 2.0), ("three", 3.0), ("four", 4.0), ("five", 5.0), ("six", 6.0), ("seven", 7.0), ("eight", 8.0), ("nine", 9.0), ("ten", 10.0), ("eleven", 11.0), ("twelve", 12.0), ("thirteen", 13.0), ("fourteen", 14.0), ("fifteen", 15.0), ("sixteen", 16.0), ("seventeen", 17.0), ("eighteen", 18.0), ("nineteen", 19.0),
    ("petnajst", 15.0), ("dvanajst", 12.0), ("jedanajst", 11.0), ("sesnajst", 16.0), ("petnest", 15.0), ("jedanes", 11.0), ("dvanes", 12.0), ("petnes", 15.0), ("jen", 1.0), ("oh", 0.0), ("sestnaest", 16.0), ("fifthteen", 15.0), ("desetak", 10.0),
];
const TENS: [(&str, f64); 24] = [
    ("dvadeset", 20.0), ("trideset", 30.0), ("cetrdeset", 40.0), ("pedeset", 50.0), ("sezdeset", 60.0), ("sedamdeset", 70.0), ("osamdeset", 80.0), ("devedeset", 90.0), ("twenty", 20.0), ("thirty", 30.0), ("forty", 40.0), ("fourty", 40.0), ("fifty", 50.0), ("sixty", 60.0), ("seventy", 70.0), ("eighty", 80.0), ("ninety", 90.0),
    ("dvades", 20.0), ("trides", 30.0), ("cetrdes", 40.0), ("pedes", 50.0), ("sezdes", 60.0), ("dvadesetak", 20.0), ("sesdeset", 60.0),
];
const HUNDREDS: [(&str, f64); 14] = [("sto", 100.0), ("stotinu", 100.0), ("stotina", 100.0), ("stotinjak", 100.0), ("dvjesto", 200.0), ("dvjesta", 200.0), ("dvesto", 200.0), ("tristo", 300.0), ("cetiristo", 400.0), ("petsto", 500.0), ("sesto", 600.0), ("sedamsto", 700.0), ("osamsto", 800.0), ("devetsto", 900.0)];
const THOUSANDS: [(&str, f64); 14] = [("tisuca", 1e3), ("tisucu", 1e3), ("tisuce", 1e3), ("hiljada", 1e3), ("hiljadu", 1e3), ("hiljade", 1e3), ("soma", 1e3), ("thousand", 1e3), ("milijun", 1e6), ("milijuna", 1e6), ("milion", 1e6), ("miliona", 1e6), ("million", 1e6), ("milijarda", 1e9)];

fn word_of(table: &[(&str, f64)], w: &str) -> Option<f64> {
    table.iter().find(|x| x.0 == w).or_else(|| if w.len() >= 6 { table.iter().find(|x| x.0.len() >= 6 && slips(x.0, w) <= 1) } else { None }).map(|x| x.1)
}

/// "1.234,5" and "1,234.5" and "3.5" and "3,5".
pub fn digits(s: &str) -> Option<f64> {
    if s.contains(':') || !s.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let seps: Vec<char> = s.chars().filter(|c| *c == '.' || *c == ',').collect();
    let last = seps.last().copied();
    let thousands = |sep: char| {
        let p: Vec<&str> = s.split(sep).collect();
        p.len() > 1 && p[0].len() <= 3 && p[0] != "0" && p[1..].iter().all(|x| x.len() == 3)
    };
    let t: String = match last {
        None => s.into(),
        Some(l) if seps.iter().any(|c| *c != l) => {
            let o = if l == '.' { ',' } else { '.' };
            s.replace(o, "").replace(l, ".")
        }
        Some(l) if seps.len() > 1 || thousands(l) => s.replace(l, ""),
        Some(l) => s.replace(l, "."),
    };
    t.parse().ok()
}

/// "što" and the hundred look the same without their hooks: it counts where a number belongs.
fn is_what(t: &[Tok], i: usize) -> bool {
    if t[i].w != "sto" {
        return false;
    }
    let before = i > 0 && ["na", "do", "za", "od", "puta", "plus", "minus", "i", "kroz", "sa", "s", "x", "+", "-", "*", "/", "u", "je", "to", "oko", "x"].contains(&t[i - 1].w.as_str());
    let next = t.get(i + 1).map(|t| t.w.as_str()).unwrap_or("");
    let after = ["posto", "%", "puta", "plus", "minus", "kroz", "eura", "kuna", "grama", "metara", "+", "-", "*", "/", "tisuca", "km", "kg", "kilometara", "podijeljeno", "sekundi", "minuta"].contains(&next) || word_of(&ONES, next).is_some() || word_of(&TENS, next).is_some();
    !(after || before && (i + 1 == t.len() || next.is_empty() || !next.chars().all(|c| c.is_alphabetic()) || before && i + 1 >= t.len()))
}

/// A number that starts at word i, and the word after it.
pub fn num_at(t: &[Tok], i: usize) -> Option<(f64, usize)> {
    let w = &t.get(i)?.w;
    if let Some(v) = digits(w) {
        // 2 i pol, 2 and a half
        if v.fract() == 0.0 {
            if let Some(j) = half_after(t, i + 1) {
                return Some((v + 0.5, j));
            }
        }
        if let Some(m) = t.get(i + 1).and_then(|n| word_of(&THOUSANDS, &n.w)) {
            return Some((v * m, i + 2));
        }
        return Some((v, i + 1));
    }
    if is_what(t, i) {
        return None;
    }
    let (mut total, mut part, mut j, mut any) = (0.0, 0.0, i, false);
    let mut last = f64::MAX;
    while j < t.len() {
        let w = t[j].w.as_str();
        let joins = |k: usize| k < t.len() && (word_of(&ONES, &t[k].w).is_some() || word_of(&TENS, &t[k].w).is_some());
        if let Some(v) = word_of(&TENS, w).filter(|_| last > 90.0) {
            part += v;
            last = v;
        } else if let Some(v) = word_of(&ONES, w).filter(|v| last > 19.0 && (last < 100.0 && *v < 10.0 && *v > 0.0 || last >= 100.0)) {
            part += v;
            last = v;
        } else if w == "hundred" || w == "hundreds" {
            part = if part == 0.0 { 1.0 } else { part } * 100.0;
            last = 100.0;
        } else if let Some(v) = word_of(&HUNDREDS, w).filter(|_| last > 900.0 && !is_what(t, j)) {
            part += v;
            last = 100.0;
        } else if let Some(v) = word_of(&THOUSANDS, w) {
            total += if part == 0.0 { 1.0 } else { part } * v;
            part = 0.0;
            last = 1000.0;
        } else if (w == "i" || w == "and") && any && last >= 20.0 && joins(j + 1) && t.get(j + 1).is_some_and(|n| word_of(&ONES, &n.w).is_some_and(|v| v < 10.0 || last >= 100.0)) {
            j += 1;
            continue;
        } else if w == "a" && !any && t.get(j + 1).is_some_and(|n| n.w == "hundred" || n.w == "thousand" || n.w == "million") {
            j += 1;
            continue;
        } else {
            break;
        }
        any = true;
        j += 1;
    }
    if !any {
        return None;
    }
    let mut v = total + part;
    if t.get(j).is_some_and(|w| ["zarez", "tocka", "point", "koma"].contains(&w.w.as_str())) {
        let mut k = j + 1;
        let mut s = String::new();
        while let Some(d) = t.get(k).and_then(|w| digits(&w.w).or(word_of(&ONES, &w.w)).or(word_of(&TENS, &w.w))) {
            s.push_str(&format!("{}", d as i64));
            k += 1;
        }
        if let Ok(f) = format!("0.{s}").parse::<f64>() {
            v += f;
            j = k;
        }
    } else if let Some(k) = half_after(t, j) {
        v += 0.5;
        j = k;
    }
    Some((v, j))
}

/// "i pol", "ipo", "and a half": the word after it.
fn half_after(t: &[Tok], i: usize) -> Option<usize> {
    let w = |k: usize| t.get(i + k).map(|t| t.w.as_str()).unwrap_or("");
    match (w(0), w(1), w(2)) {
        ("i", "pol" | "po", _) => Some(i + 2),
        ("ipo" | "ipol", _, _) => Some(i + 1),
        ("and", "a", "half") => Some(i + 3),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Num {
    pub v: f64,
    pub from: usize,
    pub to: usize,
    pub percent: bool,
}

pub fn numbers(t: &[Tok]) -> Vec<Num> {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        match num_at(t, i) {
            Some((v, j)) => {
                let percent = t.get(j).is_some_and(|w| PERCENT.contains(&w.w.as_str()));
                out.push(Num { v, from: i, to: j + percent as usize, percent });
                i = j.max(i + 1);
            }
            None => i += 1,
        }
    }
    out
}

const PERCENT: [&str; 10] = ["%", "posto", "postotaka", "percent", "procenata", "procenta", "procenat", "pct", "postotak", "postotka"];

// ------------------------------------------------------------------ how loud, how bright
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    /// 0..100
    To(f64),
    /// a step up or down
    By(f64),
    /// half of what it is
    Half,
}

/// How much is meant. `dir`: the sentence says up (1), down (-1) or a place (0).
pub fn level(t: &[Tok], dir: i32) -> Option<Level> {
    let sign = if dir < 0 { -1.0 } else { 1.0 };
    if has(t, &["upola", "prepolovi", "napola", "halve"]) || has_row(t, "za pola") || has_row(t, "in half") || has_row(t, "by half") {
        return Some(Level::Half);
    }
    if has_row(t, "tri cetvrtine") || has_row(t, "three quarters") || has_row(t, "tri cetvrt") {
        return Some(Level::To(75.0));
    }
    let ns = numbers(t);
    // the number after "na", "to", with a percent sign, or simply the last one
    let before = |n: &Num| if n.from > 0 { t[n.from - 1].w.as_str() } else { "" };
    let n = ns.iter().find(|n| ["na", "do", "to", "at", "=", "na:"].contains(&before(n))).or(ns.iter().find(|n| n.percent)).or(ns.iter().rev().find(|n| !(n.v == 1.0 && n.to < t.len())));
    if let Some(n) = n {
        let b = before(n);
        if ["za", "by", "jos", "another"].contains(&b) || (dir != 0 && n.v <= 20.0 && !["na", "do", "to", "at"].contains(&b)) {
            return Some(Level::By(sign * n.v));
        }
        return Some(Level::To(n.v));
    }
    let down_end = dir < 0 || has(t, &["down", "dolje"]);
    if has_row(t, "do kraja") || has(t, &["skroz", "potpuno", "all"]) && (dir != 0 || has_row(t, "all the way")) {
        return Some(Level::To(if down_end { 0.0 } else { 100.0 }));
    }
    let max = ["max", "maks", "maximum", "maksimum", "maksimuma", "maximuma", "maksimalno", "maksimalnu", "maksimalna", "maximalno", "najjace", "najglasnije", "najvise", "najvecu", "najveca", "najsvjetlije", "full", "punu", "puna", "puni", "highest", "daske", "loudest", "brightest", "blast", "sve", "maximize"];
    let min = ["min", "minimum", "minimuma", "minimalno", "minimalnu", "minimalna", "najtise", "najmanje", "najslabije", "najmanja", "najmanju", "najtamnije", "lowest", "minimal", "quietest", "dimmest"];
    let one = |ws: &[&str]| t.iter().any(|x| like(&x.w, ws));
    if one(&min) {
        return Some(Level::To(if has(t, &["ekran", "svjetlina", "svjetlinu", "brightness"]) { 0.0 } else { 5.0 }));
    }
    if one(&max) {
        return Some(Level::To(100.0));
    }
    if has(t, &["cetvrtinu", "cetvrtina", "quarter", "cetvrt"]) {
        return Some(Level::To(25.0));
    }
    if has(t, &["trecinu", "trecina", "third"]) {
        return Some(Level::To(33.0));
    }
    if has(t, &["pola", "polovicu", "polovica", "polovinu", "polovicna", "half", "halfway", "pol", "sredinu", "middle"]) {
        return Some(Level::To(50.0));
    }
    if dir != 0 {
        let little = ["malo", "malko", "malcice", "mrvicu", "mrvu", "malac", "bit", "little", "tad", "touch", "notch", "slightly", "nijansu", "jedva", "smidge", "pomalo", "malkice"];
        let lots = ["puno", "dosta", "jako", "lot", "much", "way", "znatno", "bas", "daleko", "duplo", "poprilicno"];
        let k = if has(t, &little) { 6.0 } else if has(t, &lots) { 25.0 } else { return None };
        return Some(Level::By(sign * k));
    }
    None
}

// ------------------------------------------------------------------ durations
fn unit_secs(w: &str) -> Option<f64> {
    Some(match w {
        "s" | "sec" | "secs" | "sek" | "sekunda" | "sekundi" | "sekunde" | "sekundu" | "second" | "seconds" | "sekundica" => 1.0,
        "m" | "min" | "mins" | "minuta" | "minute" | "minutu" | "minuti" | "minut" | "minutica" | "minuticu" | "minutice" | "minutes" | "minuts" | "mnuta" | "minta" => 60.0,
        "h" | "hr" | "hrs" | "sat" | "sata" | "sati" | "satova" | "ura" | "ure" | "uru" | "hour" | "hours" | "satic" => 3600.0,
        "dan" | "dana" | "day" | "days" => 86400.0,
        "tjedan" | "tjedna" | "tjedana" | "sedmicu" | "sedmica" | "sedmice" | "week" | "weeks" => 604800.0,
        "mjesec" | "mjeseca" | "mjeseci" | "month" | "months" => 2592000.0,
        "godinu" | "godine" | "godina" | "year" | "years" => 31536000.0,
        _ => {
            if w.len() >= 6 && ["minuta", "sekundi", "sekunde", "minutes", "seconds", "minute"].iter().any(|x| slips(x, w) <= 1) {
                return Some(if w.starts_with('m') || w.starts_with('n') { 60.0 } else { 1.0 });
            }
            return None;
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub secs: f64,
    pub from: usize,
    pub to: usize,
}

/// "sat i pol", "20 minuta i 30 sekundi", "an hour and a half": the first one in the sentence.
/// A number after "u" or "at" is a time of day, not that.
pub fn duration(t: &[Tok]) -> Option<Span> {
    (0..t.len()).find_map(|i| {
        let b = if i > 0 { t[i - 1].w.as_str() } else { "" };
        let clock = ["u", "at", "oko", "around", "do", "by", "till", "until", "prije", "poslije"].contains(&b);
        duration_at(t, i).filter(|s| !clock || s.secs < 3600.0 && s.secs % 3600.0 != 0.0 && !t[i..s.to].iter().any(|w| w.w.starts_with("sat")))
    })
}

fn duration_at(t: &[Tok], i: usize) -> Option<Span> {
    let w = |k: usize| t.get(k).map(|t| t.w.as_str()).unwrap_or("");
    let (mut total, mut j) = (0.0, i);
    let mut parts = 0;
    let mut small = f64::MAX;
    loop {
        let k = if parts > 0 && matches!(w(j), "i" | "and") { j + 1 } else { j };
        let piece = (|| -> Option<(f64, usize)> {
            // pola sata, half an hour, cetvrt sata, tri cetvrt sata, par minuta
            let frac = match (w(k), w(k + 1), w(k + 2)) {
                ("tri", "cetvrt" | "frtalja" | "cetvrtine" | "frtalj", _) | ("three", "quarters", _) => Some((0.75, k + 2)),
                ("a" | "one", "quarter", _) => Some((0.25, k + 2)),
                ("a", "half", _) => Some((0.5, k + 2)),
                ("a", "couple", "of") => Some((2.0, k + 3)),
                ("a", "few", _) => Some((3.0, k + 2)),
                ("pola" | "pol" | "po" | "half", _, _) => Some((0.5, k + 1)),
                ("cetvrt" | "frtalj" | "quarter", _, _) => Some((0.25, k + 1)),
                ("par" | "nekoliko", _, _) => Some((3.0, k + 1)),
                _ => None,
            };
            if let Some((f, mut n)) = frac {
                while matches!(w(n), "of" | "an" | "a") {
                    n += 1;
                }
                return unit_secs(w(n)).filter(|u| *u >= 60.0).map(|u| (f * u, n + 1));
            }
            let (v, n) = match num_at(t, k) {
                Some(x) => x,
                None if matches!(w(k), "an" | "a") => (1.0, k + 1),
                None => (1.0, k),
            };
            let bare = n == k;
            let u = unit_secs(w(n))?;
            // alone it must be one of them: "sat", "minutu"; not the "sati" of "u 7 sati"
            if bare && (!["sat", "minutu", "sekundu", "uru", "dan", "tjedan", "mjesec", "godinu", "hour", "minute", "day", "week", "month", "year"].contains(&w(n)) || k > 0 && num_at(t, k - 1).is_some()) {
                return None;
            }
            let mut e = n + 1;
            if w(e) == "vremena" || w(e) == "dana" && u >= 604800.0 {
                e += 1;
            }
            let mut s = v * u;
            if let Some(h) = half_after(t, e) {
                s += u / 2.0;
                e = h;
            } else if bare && matches!(w(e), "i") && w(e + 1) == "pol" {
                s += u / 2.0;
                e += 2;
            }
            Some((s, e))
        })();
        // "sat i 15": minutes are meant
        let piece = piece.or_else(|| if parts > 0 && k > j && small == 3600.0 { num_at(t, k).filter(|n| n.0 < 60.0).map(|(v, n)| (v * 60.0, n)) } else { None });
        match piece {
            Some((s, e)) if parts == 0 || s < small => {
                total += s;
                small = if s >= 86400.0 { 86400.0 } else if s >= 3600.0 { 3600.0 } else if s >= 60.0 { 60.0 } else { 1.0 };
                parts += 1;
                j = e;
            }
            _ => break,
        }
        if parts > 4 {
            break;
        }
    }
    (parts > 0 && total >= 1.0).then_some(Span { secs: total, from: i, to: j })
}

// ------------------------------------------------------------------ days and times
/// Days since 1970 of a date, and back (Howard Hinnant's way).
pub fn days_of(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
pub fn date_of(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, doy - (153 * mp + 2) / 5 + 1)
}
/// 0 = Sunday.
pub fn weekday(days: i64) -> i64 {
    (days + 4).rem_euclid(7)
}

const WEEKDAYS: [&[&str]; 7] = [
    &["nedjelja", "nedjelju", "nedjelje", "nedjeljom", "nedelja", "nedelju", "nedjeljni", "ned", "sunday", "sundays", "sun"],
    &["ponedjeljak", "ponedjeljka", "ponedjeljkom", "ponedeljak", "ponediljak", "pon", "monday", "mondays", "mon"],
    &["utorak", "utorka", "utorkom", "uto", "tuesday", "tuesdays", "tue"],
    &["srijeda", "srijedu", "srijede", "srijedom", "sreda", "sredu", "srida", "sridu", "sri", "wednesday", "wednesdays", "wed"],
    &["cetvrtak", "cetvrtka", "cetvrtkom", "cet", "thursday", "thursdays", "thu"],
    &["petak", "petka", "petkom", "friday", "fridays", "fri"],
    &["subota", "subotu", "subote", "subotom", "sub", "saturday", "saturdays", "sat."],
];
pub fn weekday_of(w: &str) -> Option<i64> {
    WEEKDAYS.iter().position(|d| like(w, d)).map(|i| i as i64)
}

const MONTHS: [&[&str]; 12] = [
    &["sijecanj", "sijecnja", "sijecnju", "januar", "januara", "january", "jan"],
    &["veljaca", "veljace", "veljaci", "februar", "februara", "february", "feb"],
    &["ozujak", "ozujka", "ozujku", "mart", "marta", "march", "mar"],
    &["travanj", "travnja", "travnju", "april", "aprila", "apr"],
    &["svibanj", "svibnja", "svibnju", "maj", "maja", "may"],
    &["lipanj", "lipnja", "lipnju", "juni", "juna", "june", "jun"],
    &["srpanj", "srpnja", "srpnju", "juli", "jula", "july", "jul"],
    &["kolovoz", "kolovoza", "kolovozu", "august", "avgust", "avgusta", "augusta", "aug"],
    &["rujan", "rujna", "rujnu", "septembar", "septembra", "september", "sep", "sept"],
    &["listopad", "listopada", "listopadu", "oktobar", "oktobra", "october", "oct"],
    &["studeni", "studenog", "studenoga", "studenom", "novembar", "novembra", "november", "nov"],
    &["prosinac", "prosinca", "prosincu", "decembar", "decembra", "december", "dec"],
];
pub fn month_of(w: &str) -> Option<i64> {
    MONTHS.iter().position(|m| m.contains(&w)).map(|i| i as i64 + 1)
}

fn ordinal(w: &str) -> Option<i64> {
    const H: [&str; 12] = ["prv", "drug", "trec", "cetvrt", "pet", "sest", "sedm", "osm", "devet", "deset", "jedanaest", "dvanaest"];
    const E: [&str; 12] = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "eleventh", "twelfth"];
    if let Some(i) = E.iter().position(|x| *x == w) {
        return Some(i as i64 + 1);
    }
    H.iter().position(|x| w.strip_prefix(x).is_some_and(|r| ["i", "a", "og", "oga", "eg", "ega", "om", "u"].contains(&r))).map(|i| i as i64 + 1)
}

/// A date: "24.12.", "24. prosinca", "december 24th", "the 3rd of may": (month, day, year, from, to).
pub fn date(t: &[Tok]) -> Option<(i64, i64, Option<i64>, usize, usize)> {
    let ok = |m: i64, d: i64| (1..=12).contains(&m) && (1..=31).contains(&d);
    let day = |i: usize| -> Option<(i64, usize)> {
        let w = t.get(i)?;
        if let Ok(d) = w.w.parse::<i64>() {
            let th = t.get(i + 1).is_some_and(|n| ["th", "st", "nd", "rd"].contains(&n.w.as_str()));
            return Some((d, i + 1 + th as usize));
        }
        ordinal(&w.w).map(|d| (d, i + 1)).or_else(|| num_at(t, i).map(|(v, j)| (v as i64, j)))
    };
    let year = |i: usize| t.get(i).and_then(|w| w.w.parse::<i64>().ok()).filter(|y| (1900..2200).contains(y));
    for i in 0..t.len() {
        // 24.12. or 24.12.2027
        let p: Vec<&str> = t[i].w.split('.').collect();
        if p.len() >= 2 && p.iter().all(|x| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit())) {
            if let (Ok(d), Ok(m)) = (p[0].parse(), p[1].parse()) {
                let dot = t.get(i + 1).is_none_or(|n| !PERCENT.contains(&n.w.as_str()));
                if ok(m, d) && dot {
                    let y = p.get(2).and_then(|y| y.parse().ok()).or_else(|| year(i + 1));
                    return Some((m, d, y, i, i + 1 + (p.len() == 2 && y.is_some()) as usize));
                }
            }
        }
        if let Some((d, j)) = day(i) {
            let j2 = j + t.get(j).is_some_and(|w| w.w == "of") as usize;
            if let Some(m) = t.get(j2).and_then(|w| month_of(&w.w)) {
                if ok(m, d) {
                    let y = year(j2 + 1);
                    return Some((m, d, y, i, j2 + 1 + y.is_some() as usize));
                }
            }
        }
        if let Some(m) = month_of(&t[i].w).filter(|_| t[i].w.len() > 3) {
            let j0 = i + 1 + t.get(i + 1).is_some_and(|w| w.w == "the") as usize;
            if let Some((d, j)) = day(j0) {
                if ok(m, d) {
                    let y = year(j);
                    return Some((m, d, y, i, j + y.is_some() as usize));
                }
            }
        }
    }
    None
}

/// A point in time as it was said.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct When {
    /// minutes after midnight, if a time was said
    pub min: Option<i64>,
    /// the half of the day was said (am, navecer, 19 h)
    pub sure: bool,
    /// days from today, if a day was said
    pub day: Option<i64>,
    /// repeats on these weekdays (bit 0 = Sunday)
    pub every: u8,
    /// the words it takes up
    pub spans: Vec<(usize, usize)>,
}

impl When {
    /// The time it means, in seconds of local time. `now` too. `early`: a bare "7" is a morning
    /// (alarms); else it is the next 7 there is.
    pub fn at(&self, now: i64, early: bool) -> Option<i64> {
        let today = now.div_euclid(86400);
        let mut m = match self.min {
            Some(m) => m,
            None => {
                self.day?;
                9 * 60
            }
        };
        if self.every != 0 {
            let first = (0..8).map(|i| today + i).find(|d| self.every >> weekday(*d) & 1 != 0 && (d * 86400 + m * 60) > now)?;
            return Some(first * 86400 + m * 60);
        }
        if let Some(d) = self.day {
            if !self.sure && !early && self.min.is_some() && (60..7 * 60).contains(&m) {
                m += 12 * 60;
            }
            let at = (today + d) * 86400 + m * 60;
            // "danas u 7" said at noon
            if at <= now && d == 0 && !self.sure && m < 12 * 60 && at + 43200 > now {
                return Some(at + 43200);
            }
            return Some(if at <= now && d == 0 { at + 86400 } else { at });
        }
        let mut at = today * 86400 + m * 60;
        if !self.sure && !early && m < 12 * 60 {
            while at <= now {
                at += 43200;
            }
            return Some(at);
        }
        while at <= now {
            at += 86400;
        }
        Some(at)
    }
}

/// The time and the day a sentence names. `bare`: a number alone is a time (alarms).
pub fn when(t: &[Tok], today: i64, bare: bool) -> Option<When> {
    let w = |k: usize| t.get(k).map(|t| t.w.as_str()).unwrap_or("");
    let mut out = When::default();
    let mut used = vec![false; t.len()];
    let mark = |out: &mut When, used: &mut Vec<bool>, a: usize, b: usize| {
        out.spans.push((a, b));
        used[a..b.min(t.len())].iter_mut().for_each(|u| *u = true);
    };
    // the half of the day
    let mut half = 0; // 1 morning, 2 afternoon and evening
    let mut part = None;
    for i in 0..t.len() {
        let two = format!("{} {}", w(i), w(i + 1));
        let (h, p, n) = match w(i) {
            "ujutro" | "ujutru" | "jutro" | "jutrom" | "izjutra" | "jutros" | "prijepodne" => (1, 8 * 60, 1),
            "popodne" | "poslijepodne" | "popodnevu" => (2, 15 * 60, 1),
            "navecer" | "uvecer" | "vecer" | "nocas" | "predvecer" => (2, 20 * 60, 1),
            "veceras" | "tonight" => {
                out.day = Some(0);
                (2, 20 * 60, 1)
            }
            "am" => (1, 8 * 60, 1),
            "pm" => (2, 20 * 60, 1),
            "morning" => (1, 8 * 60, 1),
            "afternoon" => (2, 15 * 60, 1),
            "evening" | "night" => (2, 20 * 60, 1),
            "a" if two == "a m" => (1, 8 * 60, 2),
            "p" if two == "p m" => (2, 20 * 60, 2),
            _ => continue,
        };
        // "dobro jutro" and the like say no time
        if i > 0 && ["dobro", "dobra", "good", "laku"].contains(&w(i - 1)) {
            continue;
        }
        half = h;
        part = Some(p);
        let a = if i > 1 && w(i - 2) == "in" && w(i - 1) == "the" { i - 2 } else if i > 0 && ["this", "at", "the", "u", "po"].contains(&w(i - 1)) { i - 1 } else { i };
        mark(&mut out, &mut used, a, i + n);
    }
    // the day
    let wd = weekday(today);
    let every = has(t, &["svaki", "svako", "svake", "svaku", "every", "each", "svakog", "svakoga", "daily", "svakodnevno"]);
    for i in 0..t.len() {
        if used[i] {
            continue;
        }
        let (d, n) = match (w(i), w(i + 1), w(i + 2)) {
            ("day", "after", "tomorrow") => (2, 3),
            ("prekosutra" | "preksutra", _, _) => (2, 1),
            ("danas" | "today", _, _) => (0, 1),
            ("sutra" | "tomorrow" | "sutrasnji" | "tmrw" | "tomorow", _, _) => (1, 1),
            ("tjedan" | "sedmicu", "dana", _) if i > 0 && w(i - 1) == "za" => (7, 2),
            ("iduci" | "sljedeci" | "next", "tjedan" | "week", _) => (7, 2),
            ("vikend" | "vikenda" | "weekend", _, _) => ((6 - wd).rem_euclid(7), 1),
            (x, _, _) => match weekday_of(x).filter(|_| x.len() > 3) {
                Some(k) => {
                    if every {
                        out.every |= 1 << k;
                    }
                    let next = i > 0 && ["iduci", "iducu", "iduce", "sljedeci", "sljedecu", "sljedece", "next"].contains(&w(i - 1));
                    let mut d = (k - wd).rem_euclid(7);
                    if d == 0 || next && d < 2 {
                        d += 7;
                    }
                    (d, 1)
                }
                None => continue,
            },
        };
        if out.day.is_none() || out.day == Some(0) {
            out.day = Some(d);
        }
        let mut a = i;
        while a > 0 && ["u", "on", "za", "the", "this", "iduci", "iducu", "sljedeci", "sljedecu", "next", "svaki", "svaku", "every", "ovaj", "ovu", "od", "for"].contains(&w(a - 1)) && !used[a - 1] {
            a -= 1;
        }
        mark(&mut out, &mut used, a, i + n);
    }
    if every && out.every == 0 {
        if let Some(i) = (0..t.len()).find(|&i| ["dan", "day", "jutro", "morning", "daily", "svakodnevno", "vecer", "evening", "night"].contains(&w(i)) || used[i] && ["ujutro", "navecer"].contains(&w(i))) {
            out.every = 0x7f;
            let a = if i > 0 { i - 1 } else { i };
            mark(&mut out, &mut used, a, i + 1);
        }
    }
    for (row, days) in [("radnim danom", 0x3eu8), ("radnim danima", 0x3e), ("svaki radni dan", 0x3e), ("weekdays", 0x3e), ("on weekdays", 0x3e), ("every weekday", 0x3e), ("vikendom", 0x41), ("vikendima", 0x41), ("on weekends", 0x41), ("weekends", 0x41)] {
        if let Some((a, b)) = find_row(t, row) {
            out.every = days;
            mark(&mut out, &mut used, a, b);
        }
    }
    if out.day.is_none() {
        if let Some((m, d, y, a, b)) = date(t).filter(|x| !used[x.3]) {
            // "u 7.30" is a time, "24.12." a day
            let timely = a > 0 && ["u", "at", "oko"].contains(&w(a - 1)) && !t[a..b].iter().any(|x| month_of(&x.w).is_some()) && bare;
            if !timely {
                let (ty, _, _) = date_of(today);
                let mut k = days_of(y.unwrap_or(ty), m, d) - today;
                if k < 0 && y.is_none() {
                    k = days_of(ty + 1, m, d) - today;
                }
                out.day = Some(k);
                mark(&mut out, &mut used, a, b);
            }
        }
    }
    // the time
    for i in 0..t.len() {
        if used[i] {
            continue;
        }
        let b = if i > 0 { w(i - 1) } else { "" };
        let lead = ["u", "at", "oko", "around", "by", "do", "till", "until", "za", "for", "na", "prije", "before", "poslije", "after", "tocno", "exactly", "to", "od", "from"].contains(&b);
        let Some((m, n, sure)) = clock_at(t, i, lead || bare) else { continue };
        if used[i..n.min(t.len())].iter().any(|u| *u) {
            continue;
        }
        let strong = lead && !["za", "for", "na", "to", "od", "from"].contains(&b) || sure || half != 0;
        if !(strong || bare) {
            continue;
        }
        out.min = Some(m);
        out.sure = sure;
        let mut e = n;
        while matches!(w(e), "sati" | "sat" | "sata" | "h" | "oclock" | "o" | "clock" | "ura" | "sharp" | "tocno") {
            e += 1;
        }
        mark(&mut out, &mut used, if lead { i - 1 } else { i }, e);
        break;
    }
    if let Some(m) = out.min.as_mut() {
        if half == 1 {
            *m %= 720;
            out.sure = true;
        } else if half == 2 {
            if *m < 720 {
                *m += 720;
            }
            out.sure = true;
        }
    } else if let Some(p) = part {
        out.min = Some(p);
        out.sure = true;
    }
    (out.min.is_some() || out.day.is_some() || out.every != 0).then_some(out)
}

/// A time of day at word i: minutes, the word after it, and whether its half of the day is plain.
fn clock_at(t: &[Tok], i: usize, lead: bool) -> Option<(i64, usize, bool)> {
    let w = |k: usize| t.get(k).map(|t| t.w.as_str()).unwrap_or("");
    let hour = |k: usize| num_at(t, k).filter(|(v, _)| v.fract() == 0.0 && *v <= 24.0).map(|(v, n)| (v as i64, n));
    let plain = |h: i64| h > 12 || h == 0;
    match w(i) {
        "podne" | "noon" | "midday" => return Some((720, i + 1, true)),
        "ponoc" | "ponoci" | "midnight" => return Some((0, i + 1, true)),
        // pola osam = 7:30; half past seven = 7:30
        "pola" | "pol" | "po" => {
            let (h, n) = hour(i + 1)?;
            return (1..=24).contains(&h).then(|| ((h * 60 - 30).rem_euclid(1440), n, h > 13));
        }
        "half" if w(i + 1) == "past" => {
            let (h, n) = hour(i + 2)?;
            return Some((h % 24 * 60 + 30, n, plain(h)));
        }
        "half" => {
            let (h, n) = hour(i + 1)?;
            return Some((h % 24 * 60 + 30, n, plain(h)));
        }
        "frtalj" => {
            let (h, n) = hour(i + 1)?;
            return Some(((h * 60 - 45).rem_euclid(1440), n, h > 13));
        }
        "tri" if w(i + 1) == "frtalj" || w(i + 1) == "frtalja" => {
            let (h, n) = hour(i + 2)?;
            return Some(((h * 60 - 15).rem_euclid(1440), n, h > 13));
        }
        _ => {}
    }
    // 7:30, and 7.30 where a time is expected
    if let Some((h, m)) = w(i).split_once(':').or(if lead { w(i).split_once('.') } else { None }) {
        if let (Ok(h), Ok(m)) = (h.parse::<i64>(), m.parse::<i64>()) {
            if h <= 24 && m < 60 && w(i).len() <= 5 {
                return Some((h % 24 * 60 + m, i + 1, plain(h) || w(i).starts_with('0')));
            }
        }
        return None;
    }
    // quarter to eight, petnaest do osam, ten past six
    let (n0, j) = match w(i) {
        "quarter" | "cetvrt" => (15, i + 1),
        "a" if w(i + 1) == "quarter" => (15, i + 2),
        _ => {
            let (v, j) = num_at(t, i)?;
            if v.fract() == 0.5 && v < 24.0 {
                return Some((v as i64 * 60 + 30, j, plain(v as i64)));
            }
            if v.fract() != 0.0 {
                return None;
            }
            (v as i64, j)
        }
    };
    let j1 = j + matches!(w(j), "minutes" | "minuta" | "min") as usize;
    if n0 < 60 && matches!(w(j1), "do" | "to") {
        if let Some((h, n)) = hour(j1 + 1) {
            return Some(((h * 60 - n0).rem_euclid(1440), n, h > 13));
        }
    }
    if n0 < 60 && matches!(w(j1), "past" | "after" | "iza") {
        if let Some((h, n)) = hour(j1 + 1) {
            return Some((h % 24 * 60 + n0, n, plain(h)));
        }
    }
    if !(0..=24).contains(&n0) || w(i) == "quarter" || w(i) == "cetvrt" {
        return None;
    }
    let h = n0;
    let mut k = j;
    let mut said = false;
    while matches!(w(k), "sati" | "sat" | "sata" | "h" | "oclock") {
        k += 1;
        said = true;
    }
    // 7 i 30, 7 30, seven thirty, osam i cetvrt, 8 and 15
    let k2 = if matches!(w(k), "i" | "and") { k + 1 } else { k };
    if matches!(w(k2), "cetvrt" | "frtalj") && k2 > k {
        return Some((h % 24 * 60 + 15, k2 + 1, plain(h)));
    }
    if let Some((m, n)) = num_at(t, k2) {
        let digits2 = w(k2).len() == 2 || !w(k2).starts_with(|c: char| c.is_ascii_digit());
        let unit = unit_secs(w(n)).is_some_and(|u| u != 60.0) || PERCENT.contains(&w(n));
        if m.fract() == 0.0 && m < 60.0 && !unit && (k2 > k || digits2 && m >= 5.0 || w(k2) == "oh") {
            let (m, n) = if m == 0.0 && w(k2) == "oh" { num_at(t, n).unwrap_or((0.0, n)) } else { (m, n) };
            let n = n + matches!(w(n), "min" | "minuta") as usize;
            return Some((h % 24 * 60 + m as i64, n, plain(h)));
        }
    }
    if !lead && !said {
        let ampm = matches!(w(k), "am" | "pm" | "ujutro" | "navecer" | "popodne" | "ujutru" | "uvecer") || (matches!(w(k), "a" | "p") && w(k + 1) == "m");
        if !ampm {
            return None;
        }
    }
    Some((h % 24 * 60, j, plain(h)))
}

// ------------------------------------------------------------------ apps
#[derive(Clone, Debug, PartialEq, Default)]
pub struct App {
    pub id: String,
    pub name: String,
}

/// What an app may be called on the disk | what people call it. The first is a piece of its name.
const NICK: &[(&str, &str)] = &[
    ("chrome", "krom|hrom|crom|kroum|chorme|crome|guglov preglednik|hromce"),
    ("firefox", "fajerfoks|firefoks|fajrfoks|mozilla|mozila|ff|lisica"),
    ("edge", "edz|edj"),
    ("opera", "opera gx|gx"),
    ("brave", "brejv"),
    ("discord", "diskord|dc|disc|diskord|disco rd|diskort"),
    ("spotify", "spotifaj|spotifai|spoti|spotifi|spotifay|spotfy|spotifu|spotifajem"),
    ("steam", "stim|steem|stem|stima"),
    ("whatsapp", "vocap|votsap|wacap|whatsap|whats app|wapp|vacap|vatsap|wup|vocapp|wats app|watsap"),
    ("viber", "vajber|vibr|vajbr"),
    ("telegram", "tg|telegrem"),
    ("messenger", "mesindzer|messinger|mesendzer|mesinger"),
    ("instagram", "insta|instac|ig|instagrem"),
    ("tiktok", "tik tok|tikitok"),
    ("netflix", "netfliks|netfliksa"),
    ("vlc", "ve el ce|vlc player|player za filmove"),
    ("obs", "obs studio|o b s|obies"),
    ("photoshop", "fotosop|ps|fotoshop|fotosopa|photosop"),
    ("premiere", "premijer|premiere pro"),
    ("after effects", "afterefects|ae|after efekts"),
    ("illustrator", "ilustrator|ai program"),
    ("lightroom", "lightrum|lajtrum"),
    ("word", "vord|word dokument|ms word"),
    ("excel", "eksel|exel|eksl|ms excel|tablice|excell"),
    ("powerpoint", "power point|pauer point|ppt|pauerpoint|prezentacije|powerpojnt"),
    ("outlook", "autluk|aut luk|outluk"),
    ("teams", "tims|timsi|tims app"),
    ("onenote", "one note|van nout"),
    ("notepad|blok za pisanje", "notpad|noutped|biljeznica|biljeznicu|notepad|blok za pisanje|text editor|tekst editor|editor teksta|blokic"),
    ("notepad++", "notepad plus plus|notepad plus|npp"),
    ("calculator|kalkulator", "digitron|kalkulator|calc|calculator|kalkulatorom|kalkulatr|racunalicu|digitronu"),
    ("paint|bojanje", "pejnt|mspaint|bojanje|paint|pejint"),
    ("file explorer|eksplorer za datoteke|explorer|finder", "eksplorer|datoteke|explorer|file explorer|windows explorer|finder|fajnder|istrazivac|file manager|mape i datoteke"),
    ("visual studio code", "vs code|vscode|ve es kod|vs kod|vsc|visual code|code"),
    ("visual studio", "vs|vizual studio"),
    ("terminal|command prompt|naredbeni redak", "cmd|command prompt|naredbeni redak|terminal|konzola|konzolu|komandna linija|command line|komandnu liniju"),
    ("powershell", "pauersel|power shell|pauer sel"),
    ("task manager|upravitelj zadataka|upravitelj zadacima", "task menadzer|upravitelj zadataka|taskmanager|upravitelj zadacima|task manager|taskmgr|menadzer zadataka"),
    ("zoom", "zum|zoom meeting"),
    ("skype", "skajp"),
    ("minecraft", "majnkraft|majnkreft|mc|majnkrafta|minekraft"),
    ("fortnite", "fortnajt|fortnait|fortnit"),
    ("roblox", "robloks|roblks"),
    ("grand theft auto|gta", "gta|gta 5|gta v|dzi ti ej|gta5"),
    ("counter strike|counter-strike", "cs|cs2|cs go|csgo|counter|kaunter|kaunter strajk|cs 2"),
    ("league of legends", "lol|league|lolic|ligu legendi|ligu"),
    ("valorant", "valo|valoran"),
    ("rocket league", "rocket lig|roket lig|rocket"),
    ("kerbal", "ksp|kerbal space program"),
    ("euro truck", "ets|ets2|kamione|euro truck simulator"),
    ("epic games", "epic|epik|epik gejms|epic games launcher"),
    ("battle.net", "battle net|blizzard|battlenet"),
    ("ubisoft", "uplay"),
    ("xbox", "iksboks"),
    ("nvidia|geforce", "geforce|dzifors|geforce experience|nvidia app"),
    ("lm studio", "lmstudio|el em studio"),
    ("chatgpt", "chat gpt|gpt|cet dzi pi ti|cat gpt|chat dzi pi ti"),
    ("claude", "klod"),
    ("clock|sat|alarmi i sat|alarms", "sat|clock|budilica app"),
    ("calendar|kalendar", "kalendar|calendar"),
    ("camera|kamera", "kamera|kameru|camera"),
    ("photos|fotografije", "galerija|galeriju|fotografije|fotke|photos|slike app|gallery"),
    ("mail|posta|outlook", "mail|mejl|email|e mail|postu|mailove"),
    ("maps|karte", "karte app|maps app"),
    ("media player|glazba|music", "media player|glazba app|groove"),
    ("microsoft store|trgovina|store", "store|trgovina|trgovinu|windows store|app store|appstore|ducan aplikacija"),
    ("snipping|izrezivanje", "alat za izrezivanje|snipping|snip"),
    ("sticky notes|ljepljive", "sticky notes|ljepljive biljeske|ljepilice"),
    ("control panel|upravljacka ploca", "upravljacka ploca|upravljacku plocu"),
    ("adobe acrobat|acrobat reader|reader", "acrobat|pdf reader|akrobat|adobe reader|pdf citac"),
    ("davinci resolve", "davinci|da vinci|resolve|davinci resolv"),
    ("winrar", "win rar|vinrar"),
    ("7-zip|7zip", "7zip|seven zip|7 zip"),
    ("audacity", "audasiti"),
    ("blender", "blendr"),
    ("qbittorrent|utorrent|bittorrent", "torrent|torrente|utorrent|qbit"),
    ("teamviewer", "team viewer|timvjuer"),
    ("wallpaper engine", "wallpaper endzin"),
    ("geogebra", "geo gebra"),
    ("slack", "slek"),
    ("signal", "signl"),
];

/// Makers people leave out.
const MAKERS: [&str; 12] = ["google", "microsoft", "adobe", "mozilla", "ms", "windows", "corsair", "logitech", "razer", "autodesk", "jetbrains", "the"];

/// As it sounds, roughly the Croatian way: chrome -> krom, steam -> stim, photoshop -> fotosop.
fn sound(s: &str) -> String {
    let mut s: String = s.chars().filter(|c| c.is_alphanumeric()).collect();
    for (a, b) in [("tch", "c"), ("sch", "s"), ("ch", "k"), ("ph", "f"), ("sh", "s"), ("th", "t"), ("ck", "k"), ("cc", "k"), ("ce", "se"), ("ci", "si"), ("cy", "si"), ("c", "k"), ("q", "k"), ("x", "ks"), ("w", "v"), ("ee", "i"), ("ea", "i"), ("oo", "u"), ("ou", "u"), ("ay", "ej"), ("y", "i"), ("gh", "g"), ("dj", "d")] {
        s = s.replace(a, b);
    }
    let mut o = String::new();
    for c in s.chars() {
        if !o.ends_with(c) {
            o.push(c);
        }
    }
    if o.len() > 3 && o.ends_with('e') {
        o.pop();
    }
    o
}

/// The word without a Croatian case ending, the ways it can be cut.
fn stems(w: &str) -> Vec<String> {
    let mut v = vec![];
    for e in ["om", "em", "ima", "ama", "ove", "ovi", "jem", "jom", "ja", "ju", "je", "a", "u", "e", "i"] {
        if let Some(s) = w.strip_suffix(e) {
            if s.len() >= 3 {
                v.push(s.to_string());
                // igra -> igru, kamera -> kameru
                v.push(format!("{s}a"));
                v.push(format!("{s}e"));
            }
        }
    }
    v
}

fn squeeze(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric() || *c == '+').collect()
}

/// A name, joined, with what comparing it needs: how it sounds and which letters are in it.
struct Key {
    s: String,
    sound: String,
    bits: u32,
}
impl Key {
    fn new(s: String) -> Key {
        let bits = s.bytes().fold(0, |b, c| b | 1 << (c & 31));
        Key { sound: sound(&s), s, bits }
    }
    /// Too many other letters in it for a slip or two.
    fn far(&self, o: &Key) -> bool {
        (self.bits ^ o.bits).count_ones() > 4
    }
}
/// What was said, joined, first as it is and then without the endings it may have.
fn said(q: String) -> Vec<Key> {
    let st = stems(&q);
    std::iter::once(q).chain(st).map(Key::new).collect()
}

/// 0..100: how well what was said names this.
fn alike(said: &[Key], k: &Key) -> i32 {
    let q = &said[0];
    if q.s.is_empty() || k.s.is_empty() {
        return 0;
    }
    if q.s == k.s {
        return 100;
    }
    let st = &said[1..];
    if k.s.len() >= 3 && st.iter().any(|s| s.s == k.s) {
        return 96;
    }
    let n = q.s.len().min(k.s.len());
    if n >= 4 {
        if said.iter().any(|s| s.sound == k.sound) {
            return 93;
        }
        let allowed = if n >= 8 { 2 } else { 1 };
        let d = said.iter().filter(|s| s.s.len().abs_diff(k.s.len()) <= allowed && !s.far(k)).map(|s| slips(&s.s, &k.s)).min().unwrap_or(9);
        if d <= allowed && q.s.as_bytes()[0] == k.s.as_bytes()[0] {
            return 88 - 6 * d as i32;
        }
        if n >= 5 && d <= allowed {
            return 80 - 6 * d as i32;
        }
        if n >= 6 && q.sound.len().abs_diff(k.sound.len()) <= 1 && slips(&q.sound, &k.sound) <= 1 {
            return 78;
        }
    }
    if q.s.len() >= 4 && k.s.starts_with(&q.s) {
        return 84 - (k.s.len() - q.s.len()).min(12) as i32;
    }
    0
}

/// The nicknames, ready to compare.
fn nicks() -> &'static [(Vec<Key>, Vec<String>)] {
    static N: std::sync::OnceLock<Vec<(Vec<Key>, Vec<String>)>> = std::sync::OnceLock::new();
    N.get_or_init(|| NICK.iter().map(|(names, nick)| (nick.split('|').map(|x| Key::new(squeeze(x))).collect(), names.split('|').map(squeeze).collect())).collect())
}

/// The names an app goes by, joined: whole, without its maker, without a version.
fn keys(name: &str) -> Vec<String> {
    let p = plain(name);
    let ws: Vec<&str> = p.split(|c: char| !(c.is_alphanumeric() || c == '+' || c == '.' || c == '-')).filter(|w| !w.is_empty()).collect();
    let mut v = vec![squeeze(&p)];
    let no_maker: Vec<&str> = ws.iter().copied().skip_while(|w| MAKERS.contains(w)).collect();
    if !no_maker.is_empty() && no_maker.len() < ws.len() {
        v.push(squeeze(&no_maker.concat()));
    }
    let bare: Vec<&str> = no_maker.iter().copied().filter(|w| !w.chars().all(|c| c.is_ascii_digit() || c == '.') && !["cc", "x64", "64-bit", "desktop", "launcher", "app", "beta", "studio"].contains(w)).collect();
    if !bare.is_empty() && bare.len() < no_maker.len() {
        v.push(squeeze(&bare.concat()));
    }
    // the first word, if it says something
    if let Some(f) = no_maker.first().filter(|f| f.len() >= 3 && no_maker.len() > 1) {
        v.push(squeeze(f));
    }
    v.dedup();
    v
}

/// Words that are never an app by themselves.
pub const NOT_APPS: &[&str] = &[
    "otvori", "pokreni", "upali", "startaj", "ukljuci", "zatvori", "ugasi", "iskljuci", "sakrij", "skrij", "mi", "me", "te", "se", "ga", "ju", "ih", "molim", "daj", "ajde", "hej", "ej", "bagley", "i", "na", "u", "s", "sa", "iz", "za", "da", "li", "je", "to", "ovo", "ovaj", "ovu", "onaj", "taj", "tu", "tu", "onu", "program", "aplikaciju", "aplikacija", "igru", "igricu", "prozor", "novi", "jedan", "neki", "neku", "opet", "sad", "sada", "odmah", "brzo", "treba", "trebam", "hocu", "zelim", "mozes", "moze", "idi", "odi", "prebaci", "vrati", "stavi", "baci", "pali", "gasi", "makni", "skloni", "minimiziraj", "spusti", "rasiri", "lijevo", "desno", "pola", "strana", "stranu", "ekran", "ekrana", "polovicu", "preko", "cijelog", "cijeli", "sve", "osim", "molim", "pliz", "brate", "stari", "gdje", "di", "sam", "gotov", "ne",
    "open", "launch", "start", "run", "close", "quit", "exit", "kill", "hide", "show", "switch", "go", "the", "a", "an", "my", "up", "down", "to", "for", "please", "can", "you", "could", "would", "want", "need", "i", "it", "this", "that", "window", "app", "application", "program", "game", "now", "again", "new", "another", "back", "off", "on", "put", "move", "snap", "left", "right", "side", "half", "of", "screen", "full", "maximize", "minimize", "make", "get", "bring", "me", "all", "except", "but", "everything", "stop", "shut", "turn", "hey", "and", "with", "im", "done", "is", "not", "responding", "lets", "play", "fire", "load", "jump", "take", "end", "task", "force", "out", "rid",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub i: usize,
    pub score: i32,
    pub from: usize,
    pub to: usize,
}

/// The app a sentence names, among these: the longest and best fitting run of words.
pub fn find_app(t: &[Tok], apps: &[App]) -> Option<Named> {
    let all: Vec<Vec<Key>> = apps.iter().map(|a| keys(&a.name).into_iter().map(Key::new).collect()).collect();
    let edge = ["mi", "molim", "te", "na", "u", "iz", "the", "a", "please", "i", "and"];
    let mut best: Option<(i32, Named)> = None;
    for from in 0..t.len() {
        for n in (1..=4).rev() {
            let to = from + n;
            if to > t.len() {
                continue;
            }
            let run = &t[from..to];
            let (head, tail) = (run[0].w.as_str(), run[n - 1].w.as_str());
            if n == 1 && NOT_APPS.contains(&head) || n > 1 && (edge.contains(&head) || ["up", "my"].contains(&head) || edge.contains(&tail) || tail == "to") {
                continue;
            }
            let q: String = run.iter().map(|t| squeeze(&t.w)).collect();
            if q.len() < 2 || n > 1 && run.iter().all(|t| NOT_APPS.contains(&t.w.as_str())) {
                continue;
            }
            let len = q.len();
            let q = said(q);
            // a nickname leads to names, any of which may be installed
            let names: Vec<&String> = nicks().iter().filter(|(nick, _)| nick.iter().any(|x| alike(&q, x) >= if x.s.len() < 4 { 100 } else { 82 })).flat_map(|x| x.1.iter()).collect();
            for (i, ks) in all.iter().enumerate() {
                let mut s = ks.iter().enumerate().map(|(j, k)| if len < 3 && k.s != q[0].s { 0 } else { alike(&q, k) - (j as i32).min(2) * 2 }).max().unwrap_or(0);
                for k in &names {
                    if ks.iter().any(|x| x.s == **k) {
                        s = s.max(97);
                    } else if k.len() >= 4 && ks[0].s.contains(k.as_str()) {
                        s = s.max(90 - (ks[0].s.len() - k.len()).min(12) as i32);
                    }
                }
                if s < 72 {
                    continue;
                }
                let rank = s * 10 + len as i32 * 6 - ks[0].s.len().min(40) as i32;
                if best.as_ref().is_none_or(|b| rank > b.0) {
                    best = Some((rank, Named { i, score: s, from, to }));
                }
            }
        }
    }
    best.map(|b| b.1)
}

/// The app it seems to mean, by its nickname, when nothing like it is installed.
pub fn known_app(t: &[Tok]) -> Option<&'static str> {
    (0..t.len()).flat_map(|a| (1..=3).map(move |n| (a, a + n))).filter(|r| r.1 <= t.len()).find_map(|(a, b)| {
        let q: String = t[a..b].iter().map(|t| squeeze(&t.w)).collect();
        if q.len() < 3 {
            return None;
        }
        NICK.iter().find(|(names, nick)| names.split('|').chain(nick.split('|')).any(|x| squeeze(x) == q)).map(|x| x.0.split('|').next().unwrap_or(x.0))
    })
}

// ------------------------------------------------------------------ towns
/// nominative | genitive | locative
const TOWNS: &[(&str, &str, &str)] = &[
    ("Zagreb", "Zagreba", "Zagrebu"), ("Split", "Splita", "Splitu"), ("Rijeka", "Rijeke", "Rijeci"), ("Osijek", "Osijeka", "Osijeku"), ("Zadar", "Zadra", "Zadru"), ("Pula", "Pule", "Puli"), ("Dubrovnik", "Dubrovnika", "Dubrovniku"), ("Šibenik", "Šibenika", "Šibeniku"), ("Varaždin", "Varaždina", "Varaždinu"), ("Karlovac", "Karlovca", "Karlovcu"), ("Slavonski Brod", "Slavonskog Broda", "Slavonskom Brodu"), ("Sisak", "Siska", "Sisku"), ("Vinkovci", "Vinkovaca", "Vinkovcima"), ("Vukovar", "Vukovara", "Vukovaru"), ("Bjelovar", "Bjelovara", "Bjelovaru"), ("Čakovec", "Čakovca", "Čakovcu"), ("Makarska", "Makarske", "Makarskoj"), ("Rovinj", "Rovinja", "Rovinju"), ("Poreč", "Poreča", "Poreču"), ("Trogir", "Trogira", "Trogiru"), ("Velika Gorica", "Velike Gorice", "Velikoj Gorici"), ("Samobor", "Samobora", "Samoboru"), ("Gospić", "Gospića", "Gospiću"), ("Knin", "Knina", "Kninu"), ("Sinj", "Sinja", "Sinju"), ("Koprivnica", "Koprivnice", "Koprivnici"), ("Križevci", "Križevaca", "Križevcima"), ("Požega", "Požege", "Požegi"), ("Virovitica", "Virovitice", "Virovitici"), ("Đakovo", "Đakova", "Đakovu"), ("Petrinja", "Petrinje", "Petrinji"), ("Kutina", "Kutine", "Kutini"), ("Zaprešić", "Zaprešića", "Zaprešiću"), ("Opatija", "Opatije", "Opatiji"), ("Umag", "Umaga", "Umagu"), ("Hvar", "Hvara", "Hvaru"), ("Krk", "Krka", "Krku"), ("Brač", "Brača", "Braču"), ("Omiš", "Omiša", "Omišu"), ("Metković", "Metkovića", "Metkoviću"), ("Imotski", "Imotskog", "Imotskom"), ("Ogulin", "Ogulina", "Ogulinu"), ("Krapina", "Krapine", "Krapini"),
    ("Mostar", "Mostara", "Mostaru"), ("Sarajevo", "Sarajeva", "Sarajevu"), ("Banja Luka", "Banje Luke", "Banjoj Luci"), ("Tuzla", "Tuzle", "Tuzli"), ("Zenica", "Zenice", "Zenici"), ("Beograd", "Beograda", "Beogradu"), ("Novi Sad", "Novog Sada", "Novom Sadu"), ("Niš", "Niša", "Nišu"), ("Podgorica", "Podgorice", "Podgorici"), ("Ljubljana", "Ljubljane", "Ljubljani"), ("Maribor", "Maribora", "Mariboru"), ("Skopje", "Skopja", "Skopju"),
    ("Beč", "Beča", "Beču"), ("Graz", "Graza", "Grazu"), ("Budimpešta", "Budimpešte", "Budimpešti"), ("Prag", "Praga", "Pragu"), ("Trst", "Trsta", "Trstu"), ("Venecija", "Venecije", "Veneciji"), ("Rim", "Rima", "Rimu"), ("Milano", "Milana", "Milanu"), ("Napulj", "Napulja", "Napulju"), ("München", "Münchena", "Münchenu"), ("Berlin", "Berlina", "Berlinu"), ("Hamburg", "Hamburga", "Hamburgu"), ("Frankfurt", "Frankfurta", "Frankfurtu"), ("Stuttgart", "Stuttgarta", "Stuttgartu"), ("Pariz", "Pariza", "Parizu"), ("London", "Londona", "Londonu"), ("Dublin", "Dublina", "Dublinu"), ("Madrid", "Madrida", "Madridu"), ("Barcelona", "Barcelone", "Barceloni"), ("Lisabon", "Lisabona", "Lisabonu"), ("Amsterdam", "Amsterdama", "Amsterdamu"), ("Bruxelles", "Bruxellesa", "Bruxellesu"), ("Zürich", "Züricha", "Zürichu"), ("Istanbul", "Istanbula", "Istanbulu"), ("Atena", "Atene", "Ateni"), ("Varšava", "Varšave", "Varšavi"), ("Moskva", "Moskve", "Moskvi"), ("Kijev", "Kijeva", "Kijevu"), ("Stockholm", "Stockholma", "Stockholmu"), ("Oslo", "Osla", "Oslu"), ("Kopenhagen", "Kopenhagena", "Kopenhagenu"), ("Helsinki", "Helsinkija", "Helsinkiju"),
    ("New York", "New Yorka", "New Yorku"), ("Los Angeles", "Los Angelesa", "Los Angelesu"), ("Chicago", "Chicaga", "Chicagu"), ("Miami", "Miamija", "Miamiju"), ("San Francisco", "San Francisca", "San Franciscu"), ("Toronto", "Toronta", "Torontu"), ("Tokio", "Tokija", "Tokiju"), ("Peking", "Pekinga", "Pekingu"), ("Dubai", "Dubaija", "Dubaiju"), ("Sydney", "Sydneyja", "Sydneyju"), ("Kairo", "Kaira", "Kairu"),
];

/// Hours from UTC in winter, and whether the clocks move in summer (the EU way), for "koliko je sati u ..".
pub const ZONES: &[(&str, i32, u8)] = &[
    ("London", 0, 1), ("Dublin", 0, 1), ("Lisabon", 0, 1), ("New York", -5, 2), ("Chicago", -6, 2), ("Miami", -5, 2), ("Toronto", -5, 2), ("Los Angeles", -8, 2), ("San Francisco", -8, 2), ("Tokio", 9, 0), ("Peking", 8, 0), ("Dubai", 4, 0), ("Moskva", 3, 0), ("Istanbul", 3, 0), ("Atena", 2, 1), ("Helsinki", 2, 1), ("Kijev", 2, 1), ("Sydney", 10, 3), ("Kairo", 2, 0),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Town {
    /// to look it up by
    pub name: String,
    /// "u Zagrebu", if known
    pub locative: Option<String>,
    pub from: usize,
    pub to: usize,
}

pub fn town_named(name: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    let p = plain(name);
    TOWNS.iter().find(|t| plain(t.0) == p)
}

/// English names that differ from ours.
const ENGLISH: [(&str, &str); 22] = [("vienna", "Beč"), ("prague", "Prag"), ("budapest", "Budimpešta"), ("venice", "Venecija"), ("rome", "Rim"), ("milan", "Milano"), ("munich", "München"), ("paris", "Pariz"), ("lisbon", "Lisabon"), ("athens", "Atena"), ("warsaw", "Varšava"), ("moscow", "Moskva"), ("kyiv", "Kijev"), ("tokyo", "Tokio"), ("beijing", "Peking"), ("cairo", "Kairo"), ("belgrade", "Beograd"), ("brussels", "Bruxelles"), ("copenhagen", "Kopenhagen"), ("naples", "Napulj"), ("trieste", "Trst"), ("zurich", "Zürich")];

/// The town a sentence is about: a known one anywhere in it, or whatever follows "u", "in", "for".
pub fn town(t: &[Tok], hr: bool) -> Option<Town> {
    let join = |a: usize, b: usize| t[a..b].iter().map(|t| t.w.as_str()).collect::<Vec<_>>().join(" ");
    for n in (1..=2).rev() {
        for a in 0..t.len() {
            if a + n > t.len() {
                break;
            }
            let q = join(a, a + n);
            if q.len() < 3 || ["split", "sat", "rim", "brod"].contains(&q.as_str()) && a > 0 && !["u", "in", "za", "for"].contains(&t[a - 1].w.as_str()) && t.len() > 2 {
                continue;
            }
            let prep = a > 0 && ["u", "in", "za", "for", "iz", "do", "kod", "of"].contains(&t[a - 1].w.as_str());
            let hit = TOWNS.iter().find(|x| [x.0, x.1, x.2].iter().any(|f| { let f = plain(f); f == q || prep && q.len() >= 6 && slips(&f, &q) <= 1 }));
            if let Some(x) = hit {
                return Some(Town { name: x.0.into(), locative: Some(x.2.into()), from: a, to: a + n });
            }
            if let Some(x) = ENGLISH.iter().find(|x| x.0 == q).and_then(|x| town_named(x.1)) {
                return Some(Town { name: if hr { x.0.into() } else { capital(&q) }, locative: Some(x.2.into()), from: a, to: a + n });
            }
        }
    }
    // not one we know: what comes after the preposition
    let stop = ["sutra", "danas", "veceras", "prekosutra", "today", "tomorrow", "tonight", "vikend", "weekend", "now", "sad", "sada", "molim", "please", "pls", "bagley", "right", "this", "ovaj", "the", "a", "an", "general", "utorak", "srijedu", "cetvrtak", "petak", "subotu", "nedjelju", "ponedjeljak", "ujutro", "navecer", "popodne", "podne", "morning", "afternoon", "evening", "next", "iduci", "sljedeci", "za", "u", "in", "on", "hour", "week", "tjedan", "jedan", "five", "sedam", "osam", "kino", "ducan", "skolu", "grad"];
    for a in 1..t.len() {
        if !["u", "in", "for"].contains(&t[a - 1].w.as_str()) {
            continue;
        }
        let mut b = a;
        while b < t.len() && b < a + 3 && !stop.contains(&t[b].w.as_str()) && t[b].w.chars().all(|c| c.is_ascii_lowercase()) && weekday_of(&t[b].w).is_none() {
            b += 1;
        }
        if b > a && t[a].w.len() > 2 {
            let q = join(a, b);
            // Novska -> u Novskoj, Pazin -> u Pazinu
            let name = if hr && b == a + 1 {
                if let Some(s) = q.strip_suffix("skoj") {
                    format!("{s}ska")
                } else if let Some(s) = q.strip_suffix("ici") {
                    format!("{s}ica")
                } else if let Some(s) = q.strip_suffix('u') {
                    s.to_string()
                } else if let Some(s) = q.strip_suffix('i') {
                    format!("{s}a")
                } else {
                    q
                }
            } else {
                q
            };
            return Some(Town { name: name.split(' ').map(capital).collect::<Vec<_>>().join(" "), locative: None, from: a, to: b });
        }
    }
    None
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

// ------------------------------------------------------------------ sums
/// "pet puta (3 + 2)", "20 posto od 150", "korijen iz 81", as one for spotlight::calc.
pub fn sum(t: &[Tok]) -> Option<String> {
    let w = |k: usize| t.get(k).map(|t| t.w.as_str()).unwrap_or("");
    let show = |v: f64| if v.fract() == 0.0 && v.abs() < 1e15 { format!("{}", v as i64) } else { format!("{v}") };
    let add = has(t, &["zbroji", "saberi", "zbroj", "sum", "add", "total"]);
    let mul = has(t, &["pomnozi", "multiply", "umnozak", "product"]);
    let div = has(t, &["podijeli", "divide"]);
    // subtract 5 from 20, oduzmi 5 od 20
    if has(t, &["oduzmi", "subtract", "oduzeto"]) {
        let ns = numbers(t);
        if ns.len() == 2 {
            return Some(format!("{}-{}", show(ns[1].v), show(ns[0].v)));
        }
    }
    let mut out = String::new();
    let mut open = 0;
    let (mut i, mut nums, mut ops) = (0, 0, 0);
    let ends = |o: &str| o.ends_with(|c: char| c.is_ascii_digit() || c == ')');
    while i < t.len() {
        let two = format!("{} {}", w(i), w(i + 1));
        // x% of y, x% off y, y + x%
        let part = matches!(two.as_str(), "tri cetvrtine" | "three quarters" | "dvije trecine" | "two thirds");
        if let Some((v, j)) = num_at(t, i).filter(|_| !part && !["pol", "a"].contains(&w(i))) {
            if ends(&out) {
                return None;
            }
            if PERCENT.contains(&w(j)) {
                let mut k = j + 1;
                if matches!(w(k), "od" | "of" | "popusta" | "pdva" | "tip" | "napojnice") || matches!(w(k), "off" | "popust" | "discount") {
                    let off = matches!(w(k), "off" | "popusta" | "popust" | "discount");
                    k += 1;
                    while matches!(w(k), "na" | "od" | "of" | "on" | "the") {
                        k += 1;
                    }
                    if let Some((y, e)) = num_at(t, k) {
                        let less = off || has(t, &["popust", "discount"]);
                        out += &if less { format!("{}*(1-{}/100)", show(y), show(v)) } else { format!("{}/100*{}", show(v), show(y)) };
                        nums += 2;
                        ops += 1;
                        i = e;
                        continue;
                    }
                }
                if out.ends_with(['+', '-']) && nums == 1 {
                    let op = out.pop()?;
                    out = format!("{out}*(1{op}{}/100)", show(v));
                    ops += 1;
                    nums += 1;
                    i = j + 1;
                    continue;
                }
                if w(j) == "%" && num_at(t, j + 1).is_some() {
                    out += &format!("{}%", show(v));
                    ops += 1;
                    nums += 1;
                    i = j + 1;
                    continue;
                }
                // popust od 20 posto na 80
                if let Some((y, e)) = (matches!(w(j + 1), "na" | "on")).then(|| num_at(t, j + 2)).flatten() {
                    let off = has(t, &["popust", "discount", "off", "sniženje"]);
                    let tip = has(t, &["napojnica", "napojnicu", "tip", "pdv"]);
                    out += &if off { format!("{}*(1-{}/100)", show(y), show(v)) } else if tip { format!("{}/100*{}", show(v), show(y)) } else { format!("{}*(1+{}/100)", show(y), show(v)) };
                    nums += 2;
                    ops += 1;
                    i = e;
                    continue;
                }
                out += &format!("{}/100", show(v));
                ops += 1;
                nums += 1;
                i = j + 1;
                continue;
            }
            out += &show(v);
            nums += 1;
            i = j;
            continue;
        }
        let (op, n) = match w(i) {
            "+" | "plus" => ("+", 1),
            "-" | "minus" => ("-", 1),
            "*" | "x" | "puta" | "times" => ("*", 1),
            "/" | "kroz" | "over" => ("/", 1),
            "podijeljeno" | "dijeljeno" | "divided" => ("/", if matches!(w(i + 1), "s" | "sa" | "by" | "na") { 2 } else { 1 }),
            "pomnozeno" | "multiplied" => ("*", if matches!(w(i + 1), "s" | "sa" | "by") { 2 } else { 1 }),
            "uvecano" | "increased" => ("+", 2),
            "umanjeno" | "decreased" | "reduced" => ("-", 2),
            "manje" | "less" if ends(&out) => ("-", 1),
            "vise" if ends(&out) => ("+", 1),
            "mod" | "modulo" => ("%", 1),
            "%" => ("%", 1),
            "^" => ("^", 1),
            "na" | "to" if ends(&out) => match w(i + 1) {
                "kvadrat" | "drugu" => ("^2", 2),
                "kub" | "trecu" | "treću" => ("^3", 2),
                "cetvrtu" => ("^4", 2),
                "the" if w(i + 2) == "power" => ("^", if w(i + 3) == "of" { 4 } else { 3 }),
                "the" => match (w(i + 2), ordinal(w(i + 2))) {
                    (_, Some(_)) => ("", 0),
                    _ => ("", 0),
                },
                _ if div => ("/", 1),
                _ if num_at(t, i + 1).is_some() => ("^", 1),
                _ => ("", 0),
            },
            "squared" => ("^2", 1),
            "cubed" => ("^3", 1),
            "i" | "and" | "to" | "by" | "s" | "sa" | "with" if ends(&out) => {
                if add {
                    ("+", 1)
                } else if mul {
                    ("*", 1)
                } else if div {
                    ("/", 1)
                } else if matches!(w(i), "i" | "and") && num_at(t, i + 1).is_some() {
                    ("+", 1)
                } else {
                    ("", 0)
                }
            }
            "(" => {
                out.push('(');
                open += 1;
                i += 1;
                continue;
            }
            ")" => {
                if open > 0 {
                    out.push(')');
                    open -= 1;
                }
                i += 1;
                continue;
            }
            _ => ("", 0),
        };
        if n > 0 {
            if (op == "-" && !ends(&out)) || ends(&out) {
                out += op;
                ops += 1;
                i += n;
                if op == "^2" || op == "^3" || op == "^4" {
                    nums += 1;
                }
                continue;
            }
            i += n;
            continue;
        }
        // korijen iz x, kvadrat od x, pola od x
        let head = match w(i) {
            "korijen" | "korjen" | "root" | "sqrt" => Some(("(", ")^0.5")),
            "kvadrat" if matches!(w(i + 1), "od" | "broja") => Some(("(", ")^2")),
            "kub" if w(i + 1) == "od" => Some(("(", ")^3")),
            "pola" | "polovica" | "polovina" | "half" => Some(("0.5*", "")),
            "trecina" | "third" => Some(("1/3*", "")),
            "cetvrtina" | "quarter" => Some(("0.25*", "")),
            "petina" | "fifth" => Some(("0.2*", "")),
            "desetina" | "tenth" => Some(("0.1*", "")),
            "dvostruko" | "duplo" | "double" | "twice" => Some(("2*", "")),
            _ if two == "tri cetvrtine" || two == "three quarters" => Some(("0.75*", "")),
            _ if two == "dvije trecine" || two == "two thirds" => Some(("2/3*", "")),
            _ => None,
        };
        if let Some((a, b)) = head.filter(|_| !ends(&out)) {
            let mut k = i + 1 + part as usize;
            while matches!(w(k), "iz" | "od" | "of" | "broja" | "the" | "a" | "square") {
                k += 1;
            }
            if let Some((v, e)) = num_at(t, k) {
                out += &format!("{a}{}{b}", show(v));
                nums += 1;
                ops += 1;
                i = e;
                continue;
            }
        }
        i += 1;
    }
    for _ in 0..open {
        out.push(')');
    }
    while out.ends_with(['+', '-', '*', '/', '^', '%']) {
        out.pop();
    }
    (ops > 0 && nums >= 1 && out.chars().any(|c| "+-*/^%".contains(c)) && out.starts_with(|c: char| c.is_ascii_digit() || c == '(' || c == '-')).then_some(out)
}

// ------------------------------------------------------------------ units
/// what it measures, how many of the base unit, sign, words (one | few or after a number | ...)
struct Unit(u8, f64, &'static str, &'static str);
const UNITS: &[Unit] = &[
    Unit(1, 1000.0, "km", "km|kilometar|kilometara|kilometre|kilometra|kilometers|kilometer|kilometres|kms|kilometrima"),
    Unit(1, 1.0, "m", "m|metar|metara|metre|metra|meters|meter|metres|metrima"),
    Unit(1, 0.01, "cm", "cm|centimetar|centimetara|centimetre|centimetra|centimeters|centimeter|centimetres|centi|centimetrima"),
    Unit(1, 0.001, "mm", "mm|milimetar|milimetara|milimetre|milimetra|millimeters|millimeter|millimetres"),
    Unit(1, 0.1, "dm", "dm|decimetar|decimetara|decimetre"),
    Unit(1, 1609.344, "mi", "mi|milja|milje|milju|miles|mile|miljama"),
    Unit(1, 1852.0, "nmi", "nauticka|nautickih|nautical"),
    Unit(1, 0.0254, "in", "in|inc|inca|ince|incha|inches|inch|incima|palac|palaca|cola"),
    Unit(1, 0.3048, "ft", "ft|stopa|stope|stopu|feet|foot|stopama"),
    Unit(1, 0.9144, "yd", "yd|jard|jardi|jarde|jarda|yards|yard"),
    Unit(2, 1.0, "kg", "kg|kilogram|kilograma|kilograme|kilograms|kilo|kila|kile|kilos|kilogramima"),
    Unit(2, 0.001, "g", "g|gram|grama|grame|grams|gr|gramima"),
    Unit(2, 0.01, "dag", "dkg|dag|dekagram|dekagrama|deka|deke"),
    Unit(2, 1000.0, "t", "t|tona|tone|tonu|tons|ton|tonnes|tonne"),
    Unit(2, 0.45359237, "lb", "lb|lbs|funta|funti|funte|funtu|pounds|pound|funtama"),
    Unit(2, 0.028349523125, "oz", "oz|unca|unci|unce|uncu|ounces|ounce"),
    Unit(2, 6.35029318, "st", "stone|stones"),
    Unit(3, 1.0, "L", "l|litra|litara|litre|litru|liters|liter|litres|litrama"),
    Unit(3, 0.1, "dL", "dl|decilitar|decilitara|decilitre|deci|deca"),
    Unit(3, 0.001, "mL", "ml|mililitar|mililitara|mililitre|milliliters|milliliter"),
    Unit(3, 3.785411784, "gal", "gal|galon|galona|galone|gallons|gallon"),
    Unit(3, 0.2365882365, "cups", "salica|salice|solja|solje|soljica|cups|cup|soljice"),
    Unit(3, 0.01478676478125, "tbsp", "zlica|zlice|zlicu|tablespoons|tablespoon|tbsp"),
    Unit(3, 0.00492892159375, "tsp", "zlicica|zlicice|zlicicu|teaspoons|teaspoon|tsp"),
    Unit(3, 0.473176473, "pt", "pints|pint|pinta|pinti|pinte"),
    Unit(4, 1.0, "s", "s|sekunda|sekundi|sekunde|sekundu|seconds|second|sec|sek"),
    Unit(4, 60.0, "min", "min|minuta|minute|minutu|minutes"),
    Unit(4, 3600.0, "h", "h|sat|sati|sata|sate|hours|hour|satima"),
    Unit(4, 86400.0, "d", "dan|dana|dane|days|day|danima"),
    Unit(4, 604800.0, "tj.", "tjedan|tjedana|tjedna|tjedne|weeks|week|tjednima"),
    Unit(4, 31557600.0, "god.", "godina|godine|godinu|years|year|godinama"),
    Unit(5, 1.0, "°C", "c|celzij|celzija|celzije|celzijusa|celzijuse|celzijus|celsius|celzijevih|celziuse"),
    Unit(5, 2.0, "°F", "f|fahrenheit|fahrenheita|farenhajt|farenhajta|farenhajte|farenhajtima|farenheit|farenheita|farenhajti|fahrenheite"),
    Unit(5, 3.0, "K", "kelvin|kelvina|kelvine|kelvins"),
    Unit(6, 1.0, "B", "bajt|bajta|bajtova|bajtove|bytes|byte"),
    Unit(6, 1024.0, "KB", "kb|kilobajt|kilobajta|kilobajte|kilobytes|kilobyte"),
    Unit(6, 1048576.0, "MB", "mb|megabajt|megabajta|megabajte|megabytes|megabyte|mega|mega"),
    Unit(6, 1073741824.0, "GB", "gb|gigabajt|gigabajta|gigabajte|gigabytes|gigabyte|giga|giga"),
    Unit(6, 1099511627776.0, "TB", "tb|terabajt|terabajta|terabajte|terabytes|terabyte|tera"),
    Unit(7, 1.0, "m²", "kvadrat|kvadrata|kvadrate|kvadratnih|m2"),
    Unit(7, 10000.0, "ha", "ha|hektar|hektara|hektare|hectares|hectare"),
    Unit(7, 4046.8564224, "ac", "akr|akra|akri|acres|acre"),
    Unit(7, 1000000.0, "km²", "km2"),
    Unit(8, 1.0, "km/h", "kmh|kph|km/h"),
    Unit(8, 1.609344, "mph", "mph"),
    Unit(9, 1.0, "kW", "kw|kilovat|kilovata|kilovate|kilowatts|kilowatt"),
    Unit(9, 0.73549875, "KS", "ks|hp|konj|konja|konje|konjskih|horsepower"),
    Unit(10, 1.0, "kcal", "kcal|kalorija|kalorije|kaloriju|calories|calorie|kilokalorija"),
    Unit(10, 0.2390057361, "kJ", "kj|dzul|dzula|dzule|joules|kilodzula|kilojoules"),
];

fn unit_at(t: &[Tok], i: usize) -> Option<(usize, usize)> {
    let w = |k: usize| t.get(k).map(|t| t.w.as_str()).unwrap_or("");
    let two = format!("{} {} {}", w(i), w(i + 1), w(i + 2));
    // kilometara na sat, miles per hour, km / h
    if let Some(sp) = UNITS.iter().position(|u| u.2 == if w(i).starts_with("mi") { "mph" } else { "km/h" }) {
        if (w(i).starts_with("kilomet") || w(i) == "km" || w(i).starts_with("mil")) && (two.ends_with("na sat") || two.ends_with("per hour") || two.ends_with("/ h") || two.ends_with("u sat")) {
            return Some((sp, i + 3));
        }
    }
    let k = if matches!(w(i), "stupnjeva" | "stupanj" | "stupnja" | "degrees" | "degree" | "stepeni") { i + 1 } else { i };
    if k > i {
        return UNITS.iter().position(|u| u.0 == 5 && u.3.split('|').any(|x| x == w(k))).map(|u| (u, k + 1));
    }
    let i0 = UNITS.iter().position(|u| u.3.split('|').any(|x| x == w(i)))?;
    let square = matches!(UNITS[i0].2, "m²") && matches!(w(i + 1), "metara" | "metra" | "meters");
    Some((i0, i + 1 + square as usize))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Convert {
    pub v: f64,
    pub from: &'static str,
    pub out: f64,
    pub to: &'static str,
}

/// "5 milja u kilometrima", "how many inches in a foot".
pub fn convert(t: &[Tok]) -> Option<Convert> {
    let mut found: Vec<(usize, usize, Option<f64>)> = vec![]; // unit, word, number before it
    let mut i = 0;
    while i < t.len() {
        if let Some((v, j)) = num_at(t, i) {
            if let Some((u, e)) = unit_at(t, j) {
                found.push((u, i, Some(v)));
                i = e;
                continue;
            }
            i = j.max(i + 1);
            continue;
        }
        // one letter is a unit only after a number or after "u", "in", "to"
        let ok = t[i].w.len() > 1 && !["in", "deca", "mega", "giga"].contains(&t[i].w.as_str()) || i > 0 && ["u", "to", "in", "into"].contains(&t[i - 1].w.as_str());
        if let Some((u, e)) = unit_at(t, i).filter(|_| ok) {
            let one = i > 0 && ["jedan", "jedna", "jednu", "jednom", "one", "a", "an"].contains(&t[i - 1].w.as_str());
            found.push((u, i, one.then_some(1.0)));
            i = e;
            continue;
        }
        i += 1;
    }
    let (a, b) = match found[..] {
        [x, y, ..] => (x, y),
        _ => return None,
    };
    // "koliko metara ima milja": the one without a number is wanted; none has one: the last is it
    let asks = |f: &(usize, usize, Option<f64>)| f.1 > 0 && ["koliko", "kolko", "many", "much"].contains(&t[f.1 - 1].w.as_str());
    let (from, to) = if b.2.is_some() && a.2.is_none() || asks(&a) && a.2.is_none() { (b, a) } else { (a, b) };
    let (u, w) = (&UNITS[from.0], &UNITS[to.0]);
    if u.0 != w.0 || from.0 == to.0 {
        return None;
    }
    let v = from.2.unwrap_or(1.0);
    let out = if u.0 == 5 {
        let c = match u.2 {
            "°F" => (v - 32.0) / 1.8,
            "K" => v - 273.15,
            _ => v,
        };
        match w.2 {
            "°F" => c * 1.8 + 32.0,
            "K" => c + 273.15,
            _ => c,
        }
    } else {
        v * u.1 / w.1
    };
    Some(Convert { v, from: u.2, out, to: w.2 })
}

// ------------------------------------------------------------------ the rest of a sentence
/// The text between the first word that is not one of `lead` and the last that is not one of `tail`.
pub fn rest(text: &str, t: &[Tok], lead: &[&str], tail: &[&str]) -> String {
    let mut a = 0;
    while a < t.len() && lead.contains(&t[a].w.as_str()) {
        a += 1;
    }
    let mut b = t.len();
    while b > a && tail.contains(&t[b - 1].w.as_str()) {
        b -= 1;
    }
    if a >= b {
        return String::new();
    }
    let end = if b == t.len() { text.trim_end_matches(|c: char| c.is_whitespace() || ".!?".contains(c)).len().max(t[b - 1].end) } else { t[b - 1].end };
    text[t[a].at..end].trim().to_string()
}

/// A web address in the sentence.
pub fn domain(text: &str) -> Option<String> {
    const TLD: [&str; 48] = ["com", "hr", "org", "net", "io", "ai", "de", "at", "it", "si", "ba", "rs", "me", "eu", "uk", "us", "co", "tv", "gg", "app", "dev", "info", "edu", "gov", "fr", "es", "nl", "ch", "pl", "cz", "hu", "se", "no", "fi", "ru", "jp", "cn", "in", "br", "ca", "au", "xyz", "online", "site", "tech", "news", "blog", "fm"];
    text.split_whitespace().map(|w| w.trim_matches(|c: char| ",;!?()\"'".contains(c)).trim_end_matches('.')).find_map(|w| {
        let l = w.to_lowercase();
        if l.starts_with("http://") || l.starts_with("https://") {
            return (l.len() > 9).then(|| w.to_string());
        }
        let host = l.split(['/', ':', '?']).next().unwrap_or("");
        let p: Vec<&str> = host.split('.').collect();
        let good = p.len() >= 2 && p.iter().all(|x| !x.is_empty() && x.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) && !p[0].chars().all(|c| c.is_ascii_digit());
        // "index.hr-u" hangs a case ending on it
        let end = p.last().map(|e| e.split('-').next().unwrap_or(e)).unwrap_or("");
        (good && TLD.contains(&end) || host == "localhost" && l.len() > 9).then(|| {
            let w = if end.len() < p.last().map(|x| x.len()).unwrap_or(0) { &w[..host.len() - p.last().unwrap_or(&"").len() + end.len()] } else { w };
            format!("{}{w}", if host == "localhost" { "http://" } else { "https://" })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Option<i64> {
        duration(&toks(s)).map(|d| d.secs as i64)
    }
    // Thursday, 31 December 2026
    const TODAY: i64 = 20818;
    fn w(s: &str, now_h: f64, early: bool) -> Option<(i64, i64)> {
        let now = TODAY * 86400 + (now_h * 3600.0) as i64;
        when(&toks(s), TODAY, true)?.at(now, early).map(|a| (a.div_euclid(86400) - TODAY, a.rem_euclid(86400) / 60))
    }

    #[test]
    fn it_counts() {
        for (s, v) in [("30", 30.0), ("pedeset", 50.0), ("dvadeset pet", 25.0), ("dvadeset i pet", 25.0), ("sto dvadeset i tri", 123.0), ("twenty five", 25.0), ("a hundred and five", 105.0), ("two hundred fifty", 250.0), ("3,5", 3.5), ("1.000", 1000.0), ("1.234,5", 1234.5), ("dvije tisuce", 2000.0), ("tri zarez pet", 3.5), ("dva i pol", 2.5), ("pedset", 50.0), ("two and a half", 2.5), ("sedamdeset", 70.0)] {
            assert_eq!(numbers(&toks(s)).first().map(|n| n.v), Some(v), "{s}");
        }
        assert!(numbers(&toks("sto je ovo")).is_empty() && numbers(&toks("što svira")).is_empty());
        assert_eq!(numbers(&toks("zvuk na sto"))[0].v, 100.0);
        assert_eq!(numbers(&toks("zvuk na sto posto"))[0], Num { v: 100.0, from: 2, to: 4, percent: true });
    }

    #[test]
    fn it_knows_how_loud() {
        let l = |s: &str, d| level(&toks(s), d);
        assert_eq!(l("stavi zvuk na 30", 0), Some(Level::To(30.0)));
        assert_eq!(l("zvuk na pola", 0), Some(Level::To(50.0)));
        assert_eq!(l("pojacaj do kraja", 1), Some(Level::To(100.0)));
        assert_eq!(l("stisaj do kraja", -1), Some(Level::To(0.0)));
        assert_eq!(l("pojacaj za 15", 1), Some(Level::By(15.0)));
        assert_eq!(l("turn it down by ten", -1), Some(Level::By(-10.0)));
        assert_eq!(l("stisaj malo", -1), Some(Level::By(-6.0)));
        assert_eq!(l("pojacaj na 80", 1), Some(Level::To(80.0)));
        assert_eq!(l("pojacaj", 1), None);
        assert_eq!(l("svjetlinu na tri cetvrtine", 0), Some(Level::To(75.0)));
        assert_eq!(l("cut the volume in half", 0), Some(Level::Half));
        assert_eq!(l("volume to fifty percent", 0), Some(Level::To(50.0)));
        assert_eq!(l("turn it all the way down", -1), Some(Level::To(0.0)));
        assert_eq!(l("zvuk na max", 0), Some(Level::To(100.0)));
    }

    #[test]
    fn it_measures_time() {
        for (s, v) in [
            ("timer na 5 minuta", 300),
            ("pola sata", 1800),
            ("sat i pol", 5400),
            ("sat vremena", 3600),
            ("za sat i 15 minuta", 4500),
            ("1h 20min", 4800),
            ("dva i pol sata", 9000),
            ("half an hour", 1800),
            ("an hour and a half", 5400),
            ("90 seconds", 90),
            ("pet minuta i 30 sekundi", 330),
            ("cetvrt sata", 900),
            ("tri cetvrt sata", 2700),
            ("ten minute timer", 600),
            ("5min", 300),
            ("za sat i 15", 4500),
            ("one and a half hours", 5400),
            ("za tjedan dana", 604800),
            ("2 minute", 120),
            ("a quarter of an hour", 900),
            ("za 7 sati", 25200),
        ] {
            assert_eq!(d(s), Some(v), "{s}");
        }
        assert_eq!(d("probudi me u 7 sati"), None);
        assert_eq!(d("otvori chrome"), None);
    }

    #[test]
    fn it_reads_the_clock() {
        // said at 14:00
        for (s, day, min) in [
            ("u 7", 1, 420),
            ("u pola osam", 1, 450),
            ("u 7:30", 1, 450),
            ("sutra u 7", 1, 420),
            ("u 15 do 8", 1, 465),
            ("u 8 i 15", 1, 495),
            ("sutra ujutro u 6", 1, 360),
            ("u 7 navecer", 0, 1140),
            ("at 7:30 pm", 0, 1170),
            ("half past seven", 1, 450),
            ("quarter to eight", 1, 465),
            ("tomorrow at noon", 1, 720),
            ("u petak u 9", 1, 540),
            ("u subotu u 10", 2, 600),
            ("prekosutra u pola 7", 2, 390),
            ("at seven thirty", 1, 450),
            ("19:00", 0, 1140),
            ("6 am", 1, 360),
            ("u 7 i pol", 1, 450),
            ("frtalj osam", 1, 435),
            ("tri frtalj osam", 1, 465),
            ("u 17h", 0, 1020),
        ] {
            assert_eq!(w(s, 14.0, true), Some((day, min)), "{s}");
        }
        // a reminder at five, said at two, is for this afternoon
        assert_eq!(w("u 5", 14.0, false), Some((0, 1020)));
        assert_eq!(w("u 9", 14.0, false), Some((0, 1260)));
        assert_eq!(w("sutra u 5", 14.0, false), Some((1, 1020)));
        assert_eq!(w("sutra", 14.0, false), Some((1, 540)));
        assert_eq!(w("veceras", 14.0, false), Some((0, 1200)));
        assert_eq!(when(&toks("svaki dan u 7"), TODAY, true).unwrap().every, 0x7f);
        assert_eq!(when(&toks("radnim danom u 6:45"), TODAY, true).unwrap().every, 0x3e);
        assert_eq!(when(&toks("every friday at 8"), TODAY, true).unwrap().every, 1 << 5);
        assert_eq!(when(&toks("24.12. u 18:00"), TODAY, true).unwrap().day, Some(358));
        assert_eq!(when(&toks("otvori chrome"), TODAY, false), None);
    }

    #[test]
    fn it_reads_dates() {
        assert_eq!(days_of(2026, 12, 31), TODAY);
        assert_eq!(date_of(TODAY), (2026, 12, 31));
        assert_eq!(weekday(TODAY), 4);
        let f = |s: &str| date(&toks(s)).map(|x| (x.0, x.1));
        assert_eq!(f("24.12."), Some((12, 24)));
        assert_eq!(f("do 1. svibnja"), Some((5, 1)));
        assert_eq!(f("prvog svibnja"), Some((5, 1)));
        assert_eq!(f("december 24th"), Some((12, 24)));
        assert_eq!(f("the 3rd of may"), Some((5, 3)));
        assert_eq!(f("dvadeset pet prosinca"), Some((12, 25)));
    }

    fn apps() -> Vec<App> {
        ["Google Chrome", "Discord", "Spotify", "Steam", "WhatsApp", "Adobe Photoshop 2025", "Visual Studio Code", "Visual Studio 2022", "Notepad", "Notepad++", "Kalkulator", "Word", "Excel", "File Explorer", "Minecraft Launcher", "Counter-Strike 2", "OBS Studio", "VLC media player", "Epic Games Launcher", "7-Zip File Manager", "Microsoft Edge", "Firefox", "LM Studio", "Postavke", "Terminal", "Blender 4.2", "Kerbal Space Program"].iter().map(|n| App { id: n.to_lowercase(), name: n.to_string() }).collect()
    }

    #[test]
    fn it_finds_the_app() {
        let a = apps();
        for (s, n) in [
            ("otvori chrome", "Google Chrome"),
            ("otvori mi krom", "Google Chrome"),
            ("zatvori chrome-a", "Google Chrome"),
            ("ugasi chromea", "Google Chrome"),
            ("pokreni diskord", "Discord"),
            ("otvori discorda", "Discord"),
            ("upali spotifaj", "Spotify"),
            ("spotfy", "Spotify"),
            ("open vs code", "Visual Studio Code"),
            ("otvori visual studio", "Visual Studio 2022"),
            ("photoshop molim", "Adobe Photoshop 2025"),
            ("fotosop", "Adobe Photoshop 2025"),
            ("otvori kalkulator", "Kalkulator"),
            ("treba mi digitron", "Kalkulator"),
            ("open the calculator", "Kalkulator"),
            ("upali cs", "Counter-Strike 2"),
            ("pokreni majnkraft", "Minecraft Launcher"),
            ("otvori vocap", "WhatsApp"),
            ("otvori datoteke", "File Explorer"),
            ("stim", "Steam"),
            ("upali obs", "OBS Studio"),
            ("ugasi vlc", "VLC media player"),
            ("open notepad", "Notepad"),
            ("open notepad plus plus", "Notepad++"),
            ("otvori ksp", "Kerbal Space Program"),
            ("otvori vord", "Word"),
            ("epic games", "Epic Games Launcher"),
        ] {
            let got = find_app(&toks(s), &a).map(|f| a[f.i].name.as_str());
            assert_eq!(got, Some(n), "{s}");
        }
        for s in ["otvori prozor", "otvori mi vrata", "ugasi svjetlo", "zatvori sve", "kako si", "pusti glazbu"] {
            assert_eq!(find_app(&toks(s), &a).map(|f| a[f.i].name.clone()), None, "{s}");
        }
        assert_eq!(known_app(&toks("otvori viber")), Some("viber"));
    }

    #[test]
    fn it_finds_the_town() {
        let f = |s: &str, hr| town(&toks(s), hr).map(|t| t.name);
        assert_eq!(f("kakvo je vrijeme u zagrebu", true).as_deref(), Some("Zagreb"));
        assert_eq!(f("vrijeme sutra u rijeci", true).as_deref(), Some("Rijeka"));
        assert_eq!(f("vrijeme u slavonskom brodu", true).as_deref(), Some("Slavonski Brod"));
        assert_eq!(f("weather in london", false).as_deref(), Some("London"));
        assert_eq!(f("weather in vienna tomorrow", false).as_deref(), Some("Vienna"));
        assert_eq!(f("vrijeme u pazinu", true).as_deref(), Some("Pazin"));
        assert_eq!(f("weather in cape town", false).as_deref(), Some("Cape Town"));
        assert_eq!(f("kakvo je vrijeme sutra", true), None);
        assert_eq!(f("hoce li padati kisa u petak", true), None);
        assert_eq!(f("vrijeme u splitu", true).as_deref(), Some("Split"));
    }

    #[test]
    fn it_does_sums() {
        use crate::ui::spotlight::calc;
        for (s, v) in [
            ("koliko je 5 plus 3", 8.0),
            ("pet puta osam", 40.0),
            ("sto podijeljeno s 4", 25.0),
            ("20 posto od 150", 30.0),
            ("15% of 80", 12.0),
            ("what is 12*(3+4)", 84.0),
            ("korijen iz 81", 9.0),
            ("square root of 144", 12.0),
            ("7 na kvadrat", 49.0),
            ("2 na 10", 1024.0),
            ("2 to the power of 8", 256.0),
            ("podijeli 90 sa 4", 22.5),
            ("divide 90 by 4", 22.5),
            ("zbroji 20 i 22", 42.0),
            ("oduzmi 5 od 20", 15.0),
            ("subtract 5 from 20", 15.0),
            ("pola od 90", 45.0),
            ("100 plus 25 posto", 125.0),
            ("80 minus 10%", 72.0),
            ("20% off 50", 40.0),
            ("popust od 20 posto na 80", 64.0),
            ("sto puta trideset", 3000.0),
            ("5 x 3,5", 17.5),
            ("dvije trecine od 90", 60.0),
        ] {
            let e = sum(&toks(s));
            let got = e.as_deref().and_then(calc);
            assert!(got.is_some_and(|g| (g - v).abs() < 1e-6), "{s}: {e:?} = {got:?}");
        }
        assert_eq!(sum(&toks("koliko je sati")), None);
        assert_eq!(sum(&toks("stavi zvuk na 30")), None);
    }

    #[test]
    fn it_converts() {
        for (s, v, to) in [
            ("koliko je 5 milja u kilometrima", 8.04672, "km"),
            ("180 pounds to kilos", 81.6466266, "kg"),
            ("koliko metara ima milja", 1609.344, "m"),
            ("koliko centimetara ima 5 inca", 12.7, "cm"),
            ("how many inches in a foot", 12.0, "in"),
            ("100 farenhajta u celzije", 37.7777777, "°C"),
            ("30 stupnjeva celzijusa u fahrenheit", 86.0, "°F"),
            ("2 gb in mb", 2048.0, "MB"),
            ("what is 5 feet in meters", 1.524, "m"),
            ("koliko sekundi ima sat", 3600.0, "s"),
            ("100 kilometara na sat u milje na sat", 62.1371192, "mph"),
        ] {
            let c = convert(&toks(s)).unwrap_or_else(|| panic!("{s}"));
            assert!((c.out - v).abs() < 1e-4 && c.to == to, "{s}: {c:?}");
        }
        assert_eq!(convert(&toks("5 kila u metre")), None);
    }

    #[test]
    fn it_leaves_the_rest() {
        let s = "Guglaj mi recept za palačinke, molim te";
        assert_eq!(rest(s, &toks(s), &["guglaj", "mi"], &["molim", "te"]), "recept za palačinke");
        assert_eq!(domain("otvori www.Index.hr molim te").as_deref(), Some("https://www.Index.hr"));
        assert_eq!(domain("idi na index.hr."), Some("https://index.hr".into()));
        assert_eq!(domain("tocka na kraju. Nova"), None);
        assert_eq!(domain("7.30 ujutro"), None);
        assert_eq!(domain("https://a.b/c?d=1").as_deref(), Some("https://a.b/c?d=1"));
    }
}
