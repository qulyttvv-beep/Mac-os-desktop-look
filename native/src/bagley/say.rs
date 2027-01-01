// How it is said: numbers, times, days, names and the weather in good Croatian and English, what
// a reminder is called, and the lines that have nothing to do with work.
use super::model::plain;
use super::parse::{capital, date_of, weekday, Tok};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    Hr,
    En,
}
impl Lang {
    pub fn hr(self) -> bool {
        self == Lang::Hr
    }
    pub fn of<'a>(self, hr: &'a str, en: &'a str) -> &'a str {
        if self.hr() {
            hr
        } else {
            en
        }
    }
}

// ------------------------------------------------------------------ numbers
/// 1 minuta, 2 minute, 5 minuta, 21 minuta, 11 minuta.
pub fn plural<'a>(n: i64, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    let (a, b) = (n.abs() % 10, n.abs() % 100);
    if a == 1 && b != 11 {
        one
    } else if (2..=4).contains(&a) && !(12..=14).contains(&b) {
        few
    } else {
        many
    }
}

/// 1.234,5 in Croatian, 1,234.5 in English; no more digits than make sense.
pub fn num(v: f64, l: Lang) -> String {
    let (dot, sep) = if l.hr() { (',', '.') } else { ('.', ',') };
    if v != 0.0 && (v.abs() >= 1e15 || v.abs() < 1e-6) {
        let s = format!("{:.3e}", v.abs());
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let e: String = e.chars().map(|c| if c == '-' { '⁻' } else { "⁰¹²³⁴⁵⁶⁷⁸⁹".chars().nth(c as usize - 48).unwrap_or(c) }).collect();
        return format!("{}{} × 10{e}", if v < 0.0 { "−" } else { "" }, m.trim_end_matches('0').trim_end_matches('.').replace('.', &dot.to_string()));
    }
    let places = if v.abs() >= 1000.0 { 2 } else if v.abs() >= 1.0 { 4 } else { 6 };
    let s = format!("{:.*}", places, v.abs());
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let frac = frac.trim_end_matches('0');
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 && int.len() > 4 {
            out.push(sep);
        }
        out.push(c);
    }
    if !frac.is_empty() {
        out.push(dot);
        out.push_str(frac);
    }
    if v < 0.0 && out.chars().any(|c| ('1'..='9').contains(&c)) {
        out.insert(0, '−');
    }
    out
}

/// Croatian sets a space before the sign, English none.
pub fn percent(v: f64, l: Lang) -> String {
    format!("{}{}%", num(v, l), if l.hr() { "\u{a0}" } else { "" })
}

pub fn degrees(t: f32, l: Lang) -> String {
    let n = t.round() as i64;
    let s = if n < 0 { format!("−{}", -n) } else { n.to_string() };
    if l.hr() {
        format!("{s}\u{a0}°C")
    } else {
        format!("{s}°")
    }
}

pub fn list(v: &[String], l: Lang) -> String {
    match v {
        [] => String::new(),
        [a] => a.clone(),
        [h @ .., z] => format!("{} {} {z}", h.join(", "), l.of("i", "and")),
    }
}

// ------------------------------------------------------------------ time
/// "1 sat i 30 minuta", "an hour" is "1 hour". Croatian in the accusative, as after "za".
pub fn span(secs: i64, l: Lang) -> String {
    let secs = secs.max(0);
    let (d, h, m, s) = (secs / 86400, secs % 86400 / 3600, secs % 3600 / 60, secs % 60);
    let mut v: Vec<String> = vec![];
    let mut put = |n: i64, hr: [&str; 3], en: &str| {
        if n > 0 {
            v.push(if l.hr() { format!("{n}\u{a0}{}", plural(n, hr[0], hr[1], hr[2])) } else { format!("{n} {en}{}", if n == 1 { "" } else { "s" }) });
        }
    };
    put(d, ["dan", "dana", "dana"], "day");
    put(h, ["sat", "sata", "sati"], "hour");
    // the minutes of three days are nobody's business
    if d < 3 {
        put(m, ["minutu", "minute", "minuta"], "minute");
    }
    if d == 0 && h == 0 {
        put(s, ["sekundu", "sekunde", "sekundi"], "second");
    }
    if v.is_empty() {
        return l.of("0\u{a0}sekundi", "0 seconds").into();
    }
    list(&v, l)
}

/// 1:30:05, 4:09.
pub fn running(secs: i64) -> String {
    let s = secs.max(0);
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Minutes after midnight as a time: 7:05, 7:05 pm.
pub fn clock(min: i64, l: Lang, h24: bool) -> String {
    let (h, m) = (min.rem_euclid(1440) / 60, min.rem_euclid(60));
    if l.hr() || h24 {
        format!("{h}:{m:02}")
    } else {
        format!("{}:{m:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "am" } else { "pm" })
    }
}

const DAYS_HR: [&str; 7] = ["nedjelja", "ponedjeljak", "utorak", "srijeda", "četvrtak", "petak", "subota"];
const DAYS_EN: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS_HR: [&str; 12] = ["siječnja", "veljače", "ožujka", "travnja", "svibnja", "lipnja", "srpnja", "kolovoza", "rujna", "listopada", "studenoga", "prosinca"];
const MONTHS_EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

pub fn day_name(wd: i64, l: Lang) -> &'static str {
    let i = wd.rem_euclid(7) as usize;
    if l.hr() {
        DAYS_HR[i]
    } else {
        DAYS_EN[i]
    }
}
/// u srijedu, on Wednesday
pub fn on_day(wd: i64, l: Lang) -> String {
    let n = day_name(wd, l);
    if l.hr() {
        format!("u {}", n.strip_suffix('a').map(|s| format!("{s}u")).unwrap_or(n.into()))
    } else {
        format!("on {n}")
    }
}
/// "31. prosinca 2026.", "December 31, 2026"
pub fn date_long(days: i64, l: Lang, year: bool) -> String {
    let (y, m, d) = date_of(days);
    let i = (m - 1) as usize;
    match (l.hr(), year) {
        (true, true) => format!("{d}. {} {y}.", MONTHS_HR[i]),
        (true, false) => format!("{d}. {}", MONTHS_HR[i]),
        (false, true) => format!("{} {d}, {y}", MONTHS_EN[i]),
        (false, false) => format!("{} {d}", MONTHS_EN[i]),
    }
}
/// danas, sutra, prekosutra, u petak, 24. prosinca
pub fn day_word(day: i64, today: i64, l: Lang) -> String {
    match day - today {
        0 => l.of("danas", "today").into(),
        1 => l.of("sutra", "tomorrow").into(),
        2 if l.hr() => "prekosutra".into(),
        2..=6 => on_day(weekday(day), l),
        _ => {
            if l.hr() {
                date_long(day, l, false)
            } else {
                format!("on {}", date_long(day, l, false))
            }
        }
    }
}
/// "sutra u 7:00": a local time seen from now.
pub fn moment(at: i64, now: i64, l: Lang, h24: bool) -> String {
    let (day, today) = (at.div_euclid(86400), now.div_euclid(86400));
    let t = clock(at.rem_euclid(86400) / 60, l, h24);
    let at = l.of("u", "at");
    if day == today {
        format!("{at} {t}")
    } else {
        format!("{} {at} {t}", day_word(day, today, l))
    }
}
/// The days an alarm comes back on.
pub fn every(mask: u8, l: Lang) -> String {
    match mask & 0x7f {
        0x7f => l.of("svaki dan", "every day").into(),
        0x3e => l.of("radnim danom", "on weekdays").into(),
        0x41 => l.of("vikendom", "at weekends").into(),
        m => {
            // Monday first, the way a week goes
            let v: Vec<String> = (1..=7).filter(|d| m >> (d % 7) & 1 != 0).map(|d| on_day(d, l).split_once(' ').map(|x| x.1.to_string()).unwrap_or_default()).collect();
            if l.hr() {
                let all = if v.len() == 1 && !v[0].ends_with('u') { "svaki" } else if v.len() == 1 { "svaku" } else { "u" };
                format!("{all} {}", list(&v, l))
            } else {
                format!("every {}", list(&v, l))
            }
        }
    }
}

// ------------------------------------------------------------------ names
/// A name as the object of a sentence: Opera -> Operu, Upravljačka ploča -> Upravljačku ploču.
pub fn acc(name: &str) -> String {
    let ws: Vec<&str> = name.split(' ').collect();
    let ours = |w: &str| w.ends_with('a') && w.chars().count() > 3;
    if ws.len() <= 2 && ws.iter().all(|w| ours(w)) {
        return ws.iter().map(|w| format!("{}u", &w[..w.len() - 1])).collect::<Vec<_>>().join(" ");
    }
    name.into()
}
/// How people call it: without its maker and its year.
pub fn brief(name: &str) -> String {
    let mut s = name.trim();
    for m in ["Google ", "Microsoft ", "Adobe ", "Mozilla "] {
        s = s.strip_prefix(m).filter(|r| r.chars().count() > 2 && !["Store", "Play"].contains(r)).unwrap_or(s);
    }
    while let Some((a, b)) = s.rsplit_once(' ') {
        if b.len() >= 2 && b.chars().all(|c| c.is_ascii_digit() || c == '.') && (b.len() == 4 || b.contains('.')) {
            s = a;
        } else {
            break;
        }
    }
    s.into()
}
/// A name made longer than a line is no use to anybody.
pub fn short(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= n {
        return s.into();
    }
    let t: String = s.chars().take(n - 1).collect();
    let t = t.rsplit_once(' ').filter(|x| x.0.chars().count() > n / 2).map(|x| x.0.to_string()).unwrap_or(t);
    format!("{}…", t.trim_end_matches([',', ' ', '.', '-']))
}

// ------------------------------------------------------------------ what a reminder is called
const CLITICS: [&str; 19] = ["se", "mu", "joj", "ga", "ju", "je", "ih", "im", "ti", "te", "mi", "me", "si", "vam", "vas", "nam", "nas", "još", "jos"];

/// nazovem -> nazovi, pogledam -> pogledaj, popijem -> popij; None if it is no such verb.
fn imperative(w: &str) -> Option<String> {
    let odd = [("odem", "otiđi"), ("idem", "idi"), ("dam", "daj"), ("budem", "budi"), ("kažem", "reci"), ("kazem", "reci"), ("jedem", "jedi"), ("spavam", "spavaj"), ("uzmem", "uzmi"), ("legnem", "lezi"), ("pojedem", "pojedi")];
    if let Some(x) = odd.iter().find(|x| x.0 == w) {
        return Some(x.1.into());
    }
    if w.chars().count() < 5 || ["mogu", "moram", "trebam", "imam", "nemam", "smijem", "znam", "sam", "nisam"].contains(&w) {
        return None;
    }
    let stem = &w[..w.len() - 2];
    if w.ends_with("im") {
        return Some(format!("{stem}i"));
    }
    if w.ends_with("am") {
        return Some(format!("{stem}aj"));
    }
    if w.ends_with("em") {
        let vowel = stem.strip_suffix('j').is_some_and(|s| s.ends_with(['a', 'e', 'i', 'o', 'u']));
        return Some(if vowel { stem.into() } else { format!("{stem}i") });
    }
    None
}

/// What people write without its hooks, in the words they use for errands.
const HOOKS: &str = "bozic božić|bozicne božićne|caj čaj|case čaše|ceka čeka|cekaju čekaju|cekaonici čekaonici|cekaonicu čekaonicu|cekic čekić|cestitaj čestitaj|cestitam čestitam|cestitke čestitke|cestitku čestitku|cetkicu četkicu|cetvrtak četvrtak|cistacica čistačica|cistacu čistaču|cistim čistim|cistiti čistiti|cizme čizme|cvijece cvijeće|danasnji današnji|dodem dođem|dodi dođi|dorucak doručak|drzim držim|gacice gaćice|hlace hlače|hoces hoćeš|iskljucim isključim|iskljuciti isključiti|ispricam ispričam|izracunam izračunam|izvucem izvučem|jos još|jucer jučer|kazem kažem|kisobran kišobran|kljuc ključ|kljuca ključa|kljuceve ključeve|knjiznica knjižnica|knjiznicu knjižnicu|kolac kolač|kolace kolače|kosarku košarku|kosulju košulju|kuci kući|kucni kućni|kucnu kućnu|lece leće|lezaj ležaj|lijecnik liječnik|lijecnika liječnika|lijecniku liječniku|ljecnika liječnika|macka mačka|macki mački|macku mačku|masina mašina|masinu mašinu|matematicki matematički|mjesecnu mjesečnu|mozes možeš|nadem nađem|nadi nađi|nalicje naličje|naocale naočale|napisem napišem|napisi napiši|naruci naruči|narucim naručim|naucim naučim|nocnu noćnu|obrisem obrišem|obuci obući|ocisti očisti|ocistim očistim|ocistiti očistiti|odjecu odjeću|odlucim odlučim|otkazem otkažem|pecnica pećnica|pecnice pećnice|pecnicu pećnicu|pilece pileće|pisem pišem|placam plaćam|pocinje počinje|pocne počne|posalje pošalje|posaljem pošaljem|posalji pošalji|posta pošta|postu poštu|potrazim potražim|povrce povrće|prosetam prošetam|racun račun|racuna računa|racunalo računalo|racune račune|rezem režem|rodendan rođendan|rodjendan rođendan|rucak ručak|rucka ručka|ruze ruže|ruzu ružu|sanduce sanduče|sanducic sandučić|secer šećer|sef šef|sefa šefa|sefu šefu|sesir šešir|sesti šesti|setam šetam|setnja šetnja|setnju šetnju|sibice šibice|skola škola|skoli školi|skolu školu|sljedeceg sljedećeg|sljedeci sljedeći|slusalice slušalice|smece smeće|spricu špricu|sta šta|stize stiže|susilicu sušilicu|susim sušim|svjece svijeće|tecaj tečaj|trazim tražim|trazit tražit|trcanje trčanje|trcim trčim|ucenika učenika|ucenje učenje|ucim učim|ucitelj učitelj|ukljucim uključim|ukljuciti uključiti|uzivam uživam|vecera večera|vecere večere|veceru večeru|ves veš|vise više|vjezbam vježbam|vjezbe vježbe|vjezbu vježbu|voce voće|vocu voću|vozac vozač|vozacku vozačku|voznju vožnju|vracam vraćam|vrecice vrećice|vrecicu vrećicu|vrtic vrtić|vrtica vrtića|zadaca zadaća|zadace zadaće|zadacu zadaću|zakljucam zaključam|zakljucati zaključati|zavrsi završi|zavrsim završim|zdrijelo ždrijelo|zelim želim|zene žene|zeni ženi|zenu ženu|zivce živce|zivot život|zivotinje životinje";

/// The user's own words with their hooks, where there is only one way to write them.
pub fn hooks(s: &str) -> String {
    s.split(' ')
        .map(|w| {
            let core = w.trim_matches(|c: char| !c.is_alphanumeric());
            let low = core.to_lowercase();
            if core.is_empty() || !low.is_ascii() {
                return w.to_string();
            }
            match HOOKS.split('|').find_map(|p| p.split_once(' ').filter(|x| x.0 == low)) {
                Some((_, good)) => w.replace(core, &if core.chars().next().is_some_and(|c| c.is_uppercase()) { capital(good) } else { good.into() }),
                None => w.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// "da nazovem mamu" -> "nazovi mamu", "da joj ne kažem" -> "ne reci joj", "na sastanak" ->
/// "sastanak"; "to call my mum" -> "call your mum".
pub fn errand(text: &str, l: Lang) -> String {
    let text = text.trim().trim_end_matches(['.', '!', ',']).trim();
    if !l.hr() {
        let t = ["to ", "that ", "about ", "of ", "for "].iter().find_map(|p| strip(text, p)).unwrap_or(text);
        return t
            .split(' ')
            .map(|w| match w.to_lowercase().as_str() {
                "my" => "your".to_string(),
                "me" => "you".into(),
                "i" => "you".into(),
                "im" | "i'm" => "you're".into(),
                "mine" => "yours".into(),
                "myself" => "yourself".into(),
                _ => w.to_string(),
            })
            .collect::<Vec<_>>()
            .join(" ");
    }
    let text = hooks(text);
    let Some(rest) = strip(&text, "da ") else {
        return ["na ", "za ", "o ", "u vezi ", "oko "].iter().find_map(|p| strip(&text, p)).unwrap_or(&text).trim().to_string();
    };
    // "da" and every verb after an "i": [clitics] [ne] verb -> [ne] verb [clitics]
    let ws: Vec<&str> = rest.split_whitespace().collect();
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    let mut start = true;
    while i < ws.len() {
        if start {
            start = false;
            let mut j = i;
            while j < ws.len() && CLITICS.contains(&ws[j].to_lowercase().as_str()) {
                j += 1;
            }
            let not = ws.get(j).is_some_and(|w| w.eq_ignore_ascii_case("ne")) as usize;
            if let Some(v) = ws.get(j + not).and_then(|w| imperative(&w.to_lowercase())) {
                if not == 1 {
                    out.push("ne".into());
                }
                out.push(v);
                out.extend(ws[i..j].iter().map(|w| w.to_string()));
                i = j + not + 1;
                continue;
            }
        }
        let w = ws[i];
        let low = w.to_lowercase();
        start = matches!(low.as_str(), "i" | "pa" | "onda" | "te") || w.ends_with(',');
        out.push(match low.as_str() {
            "moj" | "svoj" => "svoj".into(),
            "moju" | "svoju" => "svoju".into(),
            "moje" => "svoje".into(),
            "mojoj" => "svojoj".into(),
            "mog" | "mojeg" => "svojeg".into(),
            _ => w.to_string(),
        });
        i += 1;
    }
    out.join(" ")
}

fn strip<'a>(s: &'a str, p: &str) -> Option<&'a str> {
    (s.len() > p.len() && s.is_char_boundary(p.len()) && s[..p.len()].eq_ignore_ascii_case(p)).then(|| &s[p.len()..])
}

// ------------------------------------------------------------------ the weather
pub fn sky_words(code: i32, l: Lang) -> &'static str {
    let (hr, en) = match code {
        0 => ("vedro", "clear"),
        1 => ("pretežno vedro", "mostly clear"),
        2 => ("djelomično oblačno", "partly cloudy"),
        3 => ("oblačno", "cloudy"),
        45 | 48 => ("maglovito", "foggy"),
        51..=57 => ("rosulja", "drizzle"),
        61 | 80 => ("slaba kiša", "light rain"),
        63 | 81 => ("kiša", "rain"),
        65 | 82 => ("jaka kiša", "heavy rain"),
        66 | 67 => ("ledena kiša", "freezing rain"),
        71 | 85 => ("slab snijeg", "light snow"),
        73 | 77 => ("snijeg", "snow"),
        75 | 86 => ("jak snijeg", "heavy snow"),
        95 => ("grmljavina", "thunderstorms"),
        96 | 99 => ("grmljavina s tučom", "thunderstorms with hail"),
        _ => ("nešto između", "something in between"),
    };
    l.of(hr, en)
}
pub fn wet(code: i32) -> bool {
    matches!(code, 51..=67 | 80..=82 | 95..=99)
}
pub fn snowy(code: i32) -> bool {
    matches!(code, 71..=77 | 85 | 86)
}

// ------------------------------------------------------------------ talk
pub const JOKES_HR: [&str; 14] = [
    "Pitao sam računalo zašto je sporo. Još razmišlja o odgovoru.",
    "Wi-Fi je ostavio Bluetooth. Kaže da mu treba netko s većim dometom.",
    "Koš za smeće i ja radimo isti posao: čuvamo stvari koje ćeš tražiti natrag za pet minuta.",
    "Nadogradnja je rekla da će trajati pet minuta. Nije rekla čijih.",
    "Uđe kabel u kafić, a konobar uzdahne: „Opet ti? Prošli put smo te raspetljavali do fajrunta.”",
    "Bio sam na dijeti pa sam izbacio sve kolačiće. Web-stranice su neutješne.",
    "Budilica je jedini program koji svi mrze zato što radi točno ono što su tražili.",
    "Zvao je pisač. Kaže da je spreman. Nismo mu povjerovali ni on ni ja.",
    "Tipkovnica ima sve argumente, ali miš uvijek ima zadnji klik.",
    "Koliko programera treba da promijene žarulju? Nijedan. Čekaju da netko prijavi mrak kao grešku.",
    "Baterija na jedan posto i ja imamo nešto zajedničko: oboje obećavamo svašta.",
    "Imam fotografsko pamćenje. Samo je u jako niskoj rezoluciji.",
    "Pitali su me jesam li pametan ili umjetan. Rekao sam da se to ne mora isključivati.",
    "Moj krug prijatelja je mali. Zapravo je to petlja.",
];
pub const JOKES_EN: [&str; 14] = [
    "I asked the PC why it is slow. It is still thinking about the answer.",
    "Wi-Fi left Bluetooth. Said it needed someone with more range.",
    "The Trash and I have the same job: keeping things you will want back in five minutes.",
    "The update said it would take five minutes. It never said whose.",
    "A cable walks into a pub. The barman sighs: not you again, it took us all night to untangle you.",
    "I went on a diet and cut out the cookies. The websites are inconsolable.",
    "An alarm clock is the only app people hate for doing exactly what they asked.",
    "The printer rang. It says it is ready. Neither of us believed it.",
    "The keyboard has all the arguments, but the mouse always gets the last click.",
    "How many programmers does it take to change a light bulb? None. They are waiting for someone to report the dark as a bug.",
    "A battery at one percent and I have something in common: we both make promises.",
    "I have a photographic memory. It is just very low resolution.",
    "People ask if I am intelligent or artificial. I keep telling them it is not an either-or.",
    "I have a small circle of friends. Technically it is a loop.",
];

/// What to say to it, for the list of what it can do, for the chips, and when it did not
/// understand: Croatian, English.
pub const TRY: [(&str, &str); 18] = [
    ("Otvori Chrome", "Open Chrome"),
    ("Stavi zvuk na 30", "Set the volume to 30"),
    ("Timer 10 minuta", "Set a timer for 10 minutes"),
    ("Kakvo je vrijeme?", "What's the weather like?"),
    ("Probudi me sutra u 7", "Wake me up tomorrow at 7"),
    ("Podsjeti me u 18 h da nazovem mamu", "Remind me at 6 pm to call mum"),
    ("Koliko je 15 % od 240?", "What's 15% of 240?"),
    ("Tamni način", "Dark mode"),
    ("Stavi prozor lijevo", "Put the window on the left"),
    ("Sljedeća pjesma", "Next song"),
    ("Pusti jazz na YouTubeu", "Play some jazz on YouTube"),
    ("5 milja u kilometrima", "5 miles in kilometres"),
    ("Zapiši kupiti kruh", "Take a note: buy bread"),
    ("Promijeni pozadinu", "Change the wallpaper"),
    ("Koliko ima do Božića?", "How long until Christmas?"),
    ("Poveži slušalice", "Connect my headphones"),
    ("Zaključaj računalo", "Lock the PC"),
    ("Ispričaj vic", "Tell me a joke"),
];

/// Two names that sound alike to a person: for "is this the same thing".
pub fn same(a: &str, b: &str) -> bool {
    plain(a).trim() == plain(b).trim()
}

/// What something is called, from how it is said after "za": "pizzu" → "pizza", "crnu kavu" →
/// "crna kava"; what comes after another preposition stays ("odlazak u školu").
pub fn nominative(s: &str) -> String {
    const STAY: [&str; 9] = ["intervju", "menu", "tabu", "tofu", "ragu", "iglu", "kakadu", "emu", "gnu"];
    let mut on = true;
    s.split(' ')
        .map(|w| {
            let low = w.to_lowercase();
            on &= !matches!(low.as_str(), "u" | "na" | "o" | "po" | "pri" | "kroz" | "niz" | "uz" | "pred" | "za" | "s" | "sa" | "od" | "do" | "iz");
            match w.strip_suffix('u') {
                Some(r) if on && r.chars().count() > 2 && !STAY.contains(&low.as_str()) => format!("{r}a"),
                _ => w.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The words of a sentence without those at `spans`.
pub fn without(text: &str, t: &[Tok], spans: &[(usize, usize)]) -> String {
    let mut out: Vec<&str> = vec![];
    let mut i = 0;
    while i < t.len() {
        if let Some(s) = spans.iter().find(|s| i >= s.0 && i < s.1) {
            i = s.1;
            continue;
        }
        // to the next word, so that the signs between them stay
        let next = t.get(i + 1);
        let end = match next {
            Some(n) if !spans.iter().any(|s| i + 1 >= s.0 && i + 1 < s.1) => n.at,
            Some(_) => t[i].end,
            None => text.len(),
        };
        out.push(text[t[i].at..end].trim());
        i += 1;
    }
    out.retain(|s| !s.is_empty());
    out.join(" ").trim_matches(|c: char| c.is_whitespace() || ",.;:!?-–".contains(c)).to_string()
}

#[cfg(test)]
mod tests {
    use super::super::parse::toks;
    use super::*;
    use Lang::*;

    #[test]
    fn what_it_is_called() {
        for (a, b) in [("pizzu", "pizza"), ("crnu kavu", "crna kava"), ("jaja", "jaja"), ("kruh", "kruh"), ("odlazak u školu", "odlazak u školu"), ("intervju", "intervju"), ("kavu za mamu", "kava za mamu")] {
            assert_eq!(nominative(a), b);
        }
    }

    #[test]
    fn it_speaks_croatian() {
        for (s, v) in [(60, "1 minutu"), (120, "2 minute"), (300, "5 minuta"), (5400, "1 sat i 30 minuta"), (7200, "2 sata"), (18000, "5 sati"), (75600, "21 sat"), (1, "1 sekundu"), (22, "22 sekunde"), (90, "1 minutu i 30 sekundi"), (3661, "1 sat i 1 minutu"), (0, "0 sekundi"), (90061, "1 dan, 1 sat i 1 minutu"), (259_200, "3 dana")] {
            assert_eq!(span(s, Hr).replace('\u{a0}', " "), v);
        }
        assert_eq!(span(5400, En), "1 hour and 30 minutes");
        assert_eq!((num(1234.5, Hr), num(1234.5, En), num(12345.678, Hr), num(12345.678, En)), ("1234,5".into(), "1234.5".into(), "12.345,68".into(), "12,345.68".into()));
        assert_eq!((num(0.1 + 0.2, Hr), num(-3.0, En), num(1.0 / 3.0, En), num(0.0, Hr), num(-1.25e-8, Hr)), ("0,3".into(), "−3".into(), "0.333333".into(), "0".into(), "−1,25 × 10⁻⁸".into()));
        assert_eq!(percent(30.0, Hr), "30\u{a0}%");
        assert_eq!(on_day(3, Hr), "u srijedu");
        assert_eq!(on_day(2, Hr), "u utorak");
        assert_eq!(date_long(20818, Hr, true), "31. prosinca 2026.");
        assert_eq!(date_long(20818, En, true), "December 31, 2026");
        assert_eq!((day_word(20819, 20818, Hr), day_word(20820, 20818, Hr), day_word(20820, 20818, En), day_word(20830, 20818, Hr)), ("sutra".into(), "prekosutra".into(), "on Saturday".into(), "12. siječnja".into()));
        assert_eq!(moment(20819 * 86400 + 7 * 3600, 20818 * 86400, Hr, false), "sutra u 7:00");
        assert_eq!(moment(20818 * 86400 + 19 * 3600, 20818 * 86400, En, false), "at 7:00 pm");
        assert_eq!((every(0x7f, Hr), every(0x3e, Hr), every(0b10, Hr), every(0b1000, Hr), every(0b10010, Hr), every(0b10010, En)), ("svaki dan".into(), "radnim danom".into(), "svaki ponedjeljak".into(), "svaku srijedu".into(), "u ponedjeljak i četvrtak".into(), "every Monday and Thursday".into()));
        assert_eq!((acc("Opera"), acc("Chrome"), acc("Upravljačka ploča"), acc("Opera GX"), acc("Dota")), ("Operu".into(), "Chrome".into(), "Upravljačku ploču".into(), "Opera GX".into(), "Dotu".into()));
        assert_eq!((brief("Google Chrome"), brief("Adobe Photoshop 2026"), brief("Counter-Strike 2"), brief("Microsoft Store"), brief("Word")), ("Chrome".into(), "Photoshop".into(), "Counter-Strike 2".into(), "Microsoft Store".into(), "Word".into()));
    }

    #[test]
    fn a_reminder_gets_a_name() {
        for (a, b) in [
            ("da nazovem mamu", "nazovi mamu"),
            ("da kupim kruh i mlijeko", "kupi kruh i mlijeko"),
            ("da kupim kruh i nazovem zubara", "kupi kruh i nazovi zubara"),
            ("da joj posaljem poruku", "pošalji joj poruku"),
            ("da ne zaboravim kljuceve", "ne zaboravi ključeve"),
            ("da zalijem cvijece", "zalij cvijeće"),
            ("da popijem tabletu", "popij tabletu"),
            ("da pogledam utakmicu", "pogledaj utakmicu"),
            ("da se naspavam", "naspavaj se"),
            ("da odem po djecu", "otiđi po djecu"),
            ("da imam sastanak", "imam sastanak"),
            ("na sastanak", "sastanak"),
            ("zubar", "zubar"),
            ("da izvadim pizzu iz pecnice", "izvadi pizzu iz pećnice"),
        ] {
            assert_eq!(errand(a, Hr), b);
        }
        assert_eq!(errand("to call my mum", En), "call your mum");
        assert_eq!(errand("that I have a meeting", En), "you have a meeting");
        assert_eq!(errand("about the dentist", En), "the dentist");
    }

    #[test]
    fn it_cuts_and_joins() {
        let s = "podsjeti me sutra u 5 da nazovem mamu.";
        let t = toks(s);
        assert_eq!(without(s, &t, &[(0, 2), (2, 3), (3, 5)]), "da nazovem mamu");
        let s = "podsjeti me da kupim kruh, mlijeko i jaja u 5";
        let t = toks(s);
        assert_eq!(without(s, &t, &[(0, 2), (t.len() - 2, t.len())]), "da kupim kruh, mlijeko i jaja");
        assert_eq!(short("Neka jako duga pjesma koja nikad ne završava", 20), "Neka jako duga…");
        assert_eq!(short("Kratko", 20), "Kratko");
        assert_eq!(list(&["a".into(), "b".into(), "c".into()], Hr), "a, b i c");
        assert_eq!((clock(0, En, false), clock(725, En, false), clock(1439, Hr, false)), ("12:00 am".into(), "12:05 pm".into(), "23:59".into()));
        assert_eq!((running(65), running(3605)), ("1:05".into(), "1:00:05".into()));
    }

    #[test]
    fn the_jokes_are_different_ones() {
        for (a, b) in [(&JOKES_HR, &JOKES_EN)] {
            for v in [a, b] {
                let mut w: Vec<&str> = v.to_vec();
                w.sort();
                w.dedup();
                assert_eq!(w.len(), v.len());
            }
        }
    }
}
