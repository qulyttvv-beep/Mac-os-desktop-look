// The names of things that are no programs: sites, folders, pages of the Windows settings,
// wallpapers, equalizer presets, days of the year; and the words that hold a command together.
use super::parse::{days_of, has, has_row, slips, weekday, Tok};

/// Words that begin a command.
pub const VERBS: &[&str] = &[
    "otvori", "otvaraj", "otvorit", "pokreni", "upali", "ukljuci", "startaj", "zatvori", "ugasi", "iskljuci", "sakrij", "skrij", "stavi", "postavi", "namjesti", "podesi", "pojacaj", "stisaj", "smanji", "utisaj", "utisi", "podigni", "spusti", "povecaj", "pusti", "pauziraj", "zaustavi", "stopiraj", "stopaj", "preskoci", "vrati", "prebaci", "baci", "zakljucaj", "lockaj", "restartaj", "resetiraj", "isprazni", "uslikaj", "slikaj", "snimi",
    "zapisi", "zabiljezi", "dodaj", "podsjeti", "probudi", "digni", "izracunaj", "reci", "kazi", "pokazi", "nadi", "potrazi", "pronadi", "trazi", "proguglaj", "guglaj", "googlaj", "promijeni", "mijenjaj", "aktiviraj", "deaktiviraj", "minimiziraj", "maksimiziraj", "rasiri", "ocisti", "makni", "skloni", "mutaj", "odmutaj", "ukini", "povezi", "spoji", "odspoji", "konektaj", "diskonektaj", "otkazi", "ponisti", "izbrisi",
    "obrisi", "izaberi", "odaberi", "ispricaj", "idi", "odi", "daj", "napravi", "pali", "gasi", "pogasi", "pozatvaraj", "zatvaraj", "sviraj", "nastavi", "posvijetli", "zatamni", "potamni", "suti", "javi", "okreni", "kopni", "izlogiraj", "odjavi",
    "open", "launch", "start", "run", "close", "quit", "exit", "kill", "hide", "set", "turn", "put", "raise", "lower", "increase", "decrease", "mute", "unmute", "play", "pause", "stop", "resume", "skip", "go", "switch", "show", "lock", "restart", "reboot", "shut", "empty", "take", "note", "add", "remind", "wake", "search", "google", "find", "look", "change", "enable", "disable", "minimize", "minimise", "maximize", "maximise", "snap", "move", "clear", "connect", "disconnect", "cancel", "delete", "tell", "calculate", "convert", "make", "dim", "brighten", "toss", "flip", "roll", "pick", "choose", "dock", "bring", "give", "get", "crank", "sleep", "power", "sign", "log",
];
/// What may stand between two commands.
pub const JOINTS: &[&str] = &["i", "pa", "onda", "zatim", "te", "and", "then", "a", "plus", "also", "nakon", "tako", "ali"];
pub const YES: &[&str] = &["da", "moze", "naravno", "aha", "ajde", "ok", "okej", "oke", "yes", "yeah", "yep", "yup", "sure", "potvrdi", "potvrdujem", "sigurno", "jasno", "jesam", "hocu", "tako", "dakako", "svakako", "slobodno", "y", "please", "absolutely", "definitely", "jep", "mhm", "vazi"];
pub const NO: &[&str] = &["ne", "nemoj", "nikako", "odustani", "odustajem", "cancel", "stop", "no", "nope", "nah", "nevermind", "pusti", "zaboravi", "nista", "nee", "neee", "never", "prekini", "dont", "stani", "n", "nema"];
/// Words that begin a question.
pub const ASKS: &[&str] = &["sto", "sta", "tko", "ko", "koji", "koja", "koje", "kako", "zasto", "gdje", "di", "kada", "kad", "koliko", "kolko", "kolika", "koliki", "kakav", "kakva", "kakvo", "ciji", "jel", "je", "jeli", "ima", "imas", "znas", "zna", "what", "whats", "who", "whos", "why", "how", "where", "when", "which", "whose", "is", "are", "do", "does", "did", "can", "was", "will"];

/// The table's row that one of its words is in; a word of several must stand as it is.
fn row<'a, T>(t: &[Tok], rows: &'a [T], words: impl Fn(&T) -> &'static str) -> Option<&'a T> {
    // longer names first: "google karte" before "google"
    let mut best: Option<(usize, &T)> = None;
    for r in rows {
        for w in words(r).split('|') {
            let hit = if w.contains(' ') { has_row(t, w) } else { has(t, &[w]) };
            if hit && best.as_ref().is_none_or(|b| w.len() > b.0) {
                best = Some((w.len(), r));
            }
        }
    }
    if best.is_none() {
        // one slip in a long word
        for r in rows {
            if words(r).split('|').any(|w| w.len() >= 6 && !w.contains(' ') && t.iter().any(|t| t.w.len() >= 6 && slips(&t.w, w) <= 1)) {
                return Some(r);
            }
        }
    }
    best.map(|b| b.1)
}

/// address | name | what it is called
const SITES: &[(&str, &str, &str)] = &[
    ("https://www.youtube.com", "YouTube", "youtube|jutub|jutjub|yt|youtub|jutubu|youtubea|utube|yutub"),
    ("https://www.facebook.com", "Facebook", "facebook|fejs|fejsbuk|fb|face|facebuk|fejsa"),
    ("https://www.instagram.com", "Instagram", "instagram|insta|ig|instac|instagrama"),
    ("https://mail.google.com", "Gmail", "gmail|gmejl|google mail|guglov mail|dzimejl"),
    ("https://www.google.com/maps", "Google Maps", "google maps|google karte|gugl karte|gugl maps|google mape"),
    ("https://translate.google.com", "Google Translate", "translate|google translate|prevoditelj|google prevoditelj|translator"),
    ("https://drive.google.com", "Google Drive", "google drive|google disk|gdrive|google drajv"),
    ("https://docs.google.com", "Google Docs", "google docs|google dokumenti|google dokumente"),
    ("https://calendar.google.com", "Google Calendar", "google kalendar|google calendar"),
    ("https://www.google.com", "Google", "google|gugl|guglu|gugla|googlu"),
    ("https://www.netflix.com", "Netflix", "netflix|netfliks|netflixa"),
    ("https://www.tiktok.com", "TikTok", "tiktok|tik tok|tiktoka"),
    ("https://www.twitch.tv", "Twitch", "twitch|tvic|tvich|twicha"),
    ("https://x.com", "X", "twitter|tviter|x com"),
    ("https://www.reddit.com", "Reddit", "reddit|redit|reddita"),
    ("https://github.com", "GitHub", "github|githab|git hub"),
    ("https://web.whatsapp.com", "WhatsApp", "whatsapp|vocap|whatsapp web|whats app|vocapp|watsap"),
    ("https://www.messenger.com", "Messenger", "messenger|mesindzer|mesendzer"),
    ("https://web.telegram.org", "Telegram", "telegram"),
    ("https://discord.com/app", "Discord", "discord|diskord"),
    ("https://open.spotify.com", "Spotify", "spotify|spotifaj|spotifi"),
    ("https://chatgpt.com", "ChatGPT", "chatgpt|chat gpt|cet dzi pi ti|gpt"),
    ("https://claude.ai", "Claude", "claude|klod"),
    ("https://gemini.google.com", "Gemini", "gemini"),
    ("https://www.wikipedia.org", "Wikipedia", "wikipedia|wikipedija|wikipediju|wiki"),
    ("https://www.amazon.com", "Amazon", "amazon|amazona"),
    ("https://www.ebay.com", "eBay", "ebay|ibej"),
    ("https://www.aliexpress.com", "AliExpress", "aliexpress|ali express|aliekspres"),
    ("https://www.linkedin.com", "LinkedIn", "linkedin|linkedina"),
    ("https://www.pinterest.com", "Pinterest", "pinterest"),
    ("https://www.canva.com", "Canva", "canva|canvu|kanva|kanvu"),
    ("https://www.booking.com", "Booking", "booking|buking"),
    ("https://www.airbnb.com", "Airbnb", "airbnb"),
    ("https://www.disneyplus.com", "Disney+", "disney|disney plus|dizni"),
    ("https://www.hbomax.com", "HBO Max", "hbo|hbo max"),
    ("https://www.index.hr", "Index", "index|indeks|index hr"),
    ("https://www.24sata.hr", "24sata", "24sata|24 sata"),
    ("https://www.jutarnji.hr", "Jutarnji list", "jutarnji|jutarnji list"),
    ("https://www.vecernji.hr", "Večernji list", "vecernji|vecernji list"),
    ("https://net.hr", "Net.hr", "net hr"),
    ("https://www.tportal.hr", "tportal", "tportal"),
    ("https://dnevnik.hr", "Dnevnik.hr", "dnevnik hr|dnevnik nove tv"),
    ("https://www.hrt.hr", "HRT", "hrt|hrti"),
    ("https://www.njuskalo.hr", "Njuškalo", "njuskalo"),
    ("https://ocjene.skole.hr", "e-Dnevnik", "e dnevnik|ednevnik|e dnevnika|ednevnika|ocjene"),
    ("https://loomen.carnet.hr", "Loomen", "loomen|lumen"),
    ("https://gov.hr", "e-Građani", "e gradani|egradani"),
    ("https://store.steampowered.com", "Steam", "steam store|steam trgovina"),
    ("https://www.roblox.com", "Roblox", "roblox|robloks"),
    ("https://www.bing.com", "Bing", "bing"),
];
pub fn site(t: &[Tok]) -> Option<(&'static str, &'static str)> {
    row(t, SITES, |r| r.2).map(|r| (r.0, r.1))
}

/// id, Croatian, English
const FOLDERS: &[(&str, &str, &str, &str)] = &[
    ("downloads", "Preuzimanja", "Downloads", "preuzimanja|preuzimanje|preuzimanjima|preuzeto|preuzete|preuzeo|skinuto|skinute|skidanja|skinuo|skinula|skinem|skinuta|download|downloads|downloadano|downloadane|downloada"),
    ("documents", "Dokumenti", "Documents", "dokument|dokumente|dokumenti|dokumenata|dokumentima|dokumenta|documents|document|docs"),
    ("pictures", "Slike", "Pictures", "slike|slika|slikama|fotke|fotka|fotografije|fotografija|fotkama|pictures|picture|photos|images|pics"),
    ("music", "Glazba", "Music", "glazba|glazbu|glazbe|glazbom|muzika|muziku|muzike|music|songs"),
    ("videos", "Videozapisi", "Videos", "video|videe|videi|videa|videozapise|videozapisi|videozapisa|filmove|filmovi|filmova|snimke|snimki|videos|movies|films"),
    ("desktop", "Radna površina", "Desktop", "radna povrsina|radnu povrsinu|radnoj povrsini|desktop|desktopu|desktopa"),
    ("trash", "Koš za smeće", "Trash", "kos|kosa|kosu|smece|trash|recycle|recycle bin|bin|rubbish"),
    ("home", "Korisnička mapa", "Home", "korisnicku|korisnicka|korisnicki|moj folder|moju mapu|home|home folder|user folder"),
    ("pc", "Ovo računalo", "This PC", "ovo racunalo|moje racunalo|moj komp|this pc|my computer|my pc|disk c|disk|diskove|drive c|c disk"),
];
pub fn folder(t: &[Tok]) -> Option<(&'static str, &'static str, &'static str)> {
    row(t, FOLDERS, |r| r.3).map(|r| (r.0, r.1, r.2))
}

/// The pages of the Windows settings: address, Croatian, English, words.
const PAGES: &[(&str, &str, &str, &str)] = &[
    ("ms-settings:bluetooth", "Bluetooth", "Bluetooth", "bluetooth|blutut|blututa|bluetooth-a|bluetootha|uredaji|uredaje|uredaja|devices"),
    ("ms-settings:network", "mreža i internet", "network", "wifi|wi fi|wifija|mreza|mrezu|mreze|mrezne|internet|interneta|network|lan|ethernet|vpn|vaj faj"),
    ("ms-settings:sound", "zvuk", "sound", "zvuk|zvuka|zvucne|zvucnik|zvucnike|audio|sound|speakers|mikrofon|mikrofona|microphone"),
    ("ms-settings:display", "zaslon", "display", "ekran|ekrana|ekranu|zaslon|zaslona|monitor|monitora|monitore|rezolucija|rezoluciju|rezolucije|display|resolution|screen|skaliranje|hz|hertz|osvjezavanje|refresh rate"),
    ("ms-settings:nightlight", "noćno svjetlo", "night light", "nocno svjetlo|night light|plavo svjetlo|blue light"),
    ("ms-settings:windowsupdate", "ažuriranje", "Windows Update", "azuriranje|azuriranja|azuriranjima|update|updates|updejt|apdejt|updejte|nadogradnja|nadogradnje|nadogradnju|windows update"),
    ("ms-settings:regionlanguage", "jezik i tipkovnica", "language and keyboard", "tipkovnica|tipkovnice|tipkovnicu|jezik|jezika|jezike|keyboard|language|region|regija|regije"),
    ("ms-settings:mousetouchpad", "miš", "mouse", "mis|misa|misem|misu|mouse|touchpad|kursor|kursora|pointer|brzina misa"),
    ("ms-settings:appsfeatures", "aplikacije", "apps", "aplikacije|aplikacija|programi|programe|programa|apps|applications|deinstalacija|deinstalirat|deinstaliranje|uninstall|instalirani|instalirane"),
    ("ms-settings:startupapps", "programi pri pokretanju", "startup apps", "startup|autostart|pri pokretanju|startup apps|pokretanje programa"),
    ("ms-settings:defaultapps", "zadane aplikacije", "default apps", "zadani|zadane|zadana|default|default apps|zadani preglednik|default browser"),
    ("ms-settings:personalization-background", "pozadina", "background", "pozadina|pozadine|pozadinu|wallpaper|background"),
    ("ms-settings:lockscreen", "zaključani zaslon", "lock screen", "zakljucani zaslon|zakljucani ekran|lock screen|lockscreen|zakljucavanje"),
    ("ms-settings:themes", "teme", "themes", "tema|teme|temu|themes|theme"),
    ("ms-settings:colors", "boje", "colours", "boje|boja|boju|colors|colours|color"),
    ("ms-settings:personalization", "personalizacija", "personalisation", "personalizacija|personalizacije|personalizaciju|personalization|personalisation|izgled"),
    ("ms-settings:notifications", "obavijesti", "notifications", "obavijesti|obavijest|notifikacije|notifikacija|notifications|ne ometaj|do not disturb|focus"),
    ("ms-settings:powersleep", "napajanje", "power", "baterija|bateriju|baterije|battery|napajanje|napajanja|power|spavanje|sleep|stednja"),
    ("ms-settings:storagesense", "pohrana", "storage", "disk|diska|pohrana|pohrane|pohranu|storage|prostor|prostora|memorija|memoriju"),
    ("ms-settings:dateandtime", "datum i vrijeme", "date and time", "datum|datuma|vrijeme|vremena|sat|sata|time|date|clock|vremenska zona|time zone"),
    ("ms-settings:signinoptions", "prijava", "sign-in", "lozinka|lozinku|lozinke|password|pin|pina|prijava|prijavu|prijave|sign in|signin|otisak|hello|face id"),
    ("ms-settings:yourinfo", "račun", "account", "racun|racuna|racune|account|accounts|korisnik|korisnicki|profil|profila|profile"),
    ("ms-settings:privacy", "privatnost", "privacy", "privatnost|privatnosti|privacy|lokacija|lokacije|location|dozvole|permissions"),
    ("ms-settings:printers", "pisači", "printers", "printer|printera|printeri|printere|pisac|pisace|pisaca|pisaci|skener|scanner|printers"),
    ("ms-settings:gaming-gamebar", "igre", "gaming", "igre|igra|igranje|gaming|game mode|game bar|gamebar"),
    ("ms-settings:easeofaccess", "pristupačnost", "accessibility", "pristupacnost|pristupacnosti|accessibility|ease of access|povecalo|magnifier|narator|narrator"),
    ("ms-settings:about", "o računalu", "about this PC", "o racunalu|about|specifikacije|sustav|sustava|system|ime racunala"),
    ("ms-settings:windowsdefender", "sigurnost", "security", "sigurnost|sigurnosti|antivirus|antivirusa|defender|security|firewall|vatrozid|zastita"),
    ("ms-settings:fonts", "fontovi", "fonts", "font|fontovi|fontove|fonts|slova"),
    ("ms-settings:clipboard", "međuspremnik", "clipboard", "clipboard|meduspremnik|medjuspremnik|klipbord"),
    ("ms-settings:mobile-devices", "mobitel", "phone", "mobitel|mobitela|telefon|phone|iphone|android"),
    ("control", "upravljačka ploča", "Control Panel", "upravljacka ploca|upravljacku plocu|control panel|kontrol panel|kontrolna ploca"),
];
pub fn page(t: &[Tok]) -> Option<(&'static str, &'static str, &'static str)> {
    row(t, PAGES, |r| r.3).map(|r| (r.0, r.1, r.2))
}

/// id, Croatian, English, words
pub const PRESETS: [(&str, &str, &str, &str); 8] = [
    ("flat", "ravno", "flat", "flat|ravno|ravan|ravni|neutralno|normalno|normalan|obicno|neutral|normal|reset|resetiraj|nula|default"),
    ("bass", "više basa", "bass", "bass|bas|basa|basove|basovi|bass boost"),
    ("bassplus", "puno basa", "bass plus", "bass plus|bas plus|bassplus|puno basa|jaki bas|mega bass|extra bass|super bass|bass max"),
    ("vocal", "vokali", "vocal", "vocal|vokal|vokali|vokale|vocals|glas|glasovi|govor|voice|speech|podcast"),
    ("treble", "visoki tonovi", "treble", "treble|trebl|visoki|visoke|visokih|visoki tonovi|highs"),
    ("loudness", "glasnoća", "loudness", "loudness|glasnoca|lautness"),
    ("rock", "rock", "rock", "rock|rok|metal|rocka"),
    ("electronic", "elektronika", "electronic", "electronic|elektronika|elektronsku|elektronska|elektronicku|techno|tehno|edm|house|dance|electro"),
];
pub fn preset(t: &[Tok]) -> Option<(&'static str, &'static str, &'static str)> {
    row(t, &PRESETS, |r| r.3).map(|r| (r.0, r.1, r.2))
}

const SCENE_WORDS: [(&str, &str); 7] = [
    ("flux", "flux|fluks|fluksa|fluxa|uzorci|patterns"),
    ("dancers", "dancers|dancer|plesaci|plesace|plesaca|plesacice|neon dancers|neonske plesace|neonski plesaci|ples"),
    ("space", "space|svemir|svemira|svemirom|svemirsku|svemirska|zvijezde|zvijezda|zvijezdama|galaksija|galaksiju|planeti|planete|kozmos|stars|galaxy|planets"),
    ("islands", "islands|island|otoci|otoke|otocima|otok|otoka|floating islands|lebdece otoke"),
    ("city", "city|neon city|grad|gradom|grada|neonski grad|neonski|neonsku|cyberpunk|kiberpank"),
    ("cave", "cave|crystal cave|spilja|spilju|spilje|spiljom|pecina|pecinu|pecinom|kristali|kristale|kristalna|kristalnu|crystals|crystal"),
    ("ocean", "ocean|oceana|oceanom|more|mora|morem|sea|podmorje|valovi|valove|valovima|waves|underwater|pod morem"),
];
/// A wallpaper by its name, or by what is on it.
pub fn scene(t: &[Tok], scenes: &[(String, String)]) -> Option<usize> {
    if let Some(i) = scenes.iter().position(|s| has_row(t, &super::model::plain(&s.1))) {
        return Some(i);
    }
    let id = row(t, &SCENE_WORDS, |r| r.1)?.0;
    scenes.iter().position(|s| s.0 == id)
}

/// Easter Sunday (Gauss' way, as days since 1970).
pub fn easter(y: i64) -> i64 {
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let n = h + l - 7 * m + 114;
    days_of(y, n / 31, n % 31 + 1)
}

/// A day of the year with a name: when it comes next, in the genitive ("do Božića"), in English.
pub fn event(t: &[Tok], today: i64) -> Option<(i64, &'static str, &'static str)> {
    // month, day; or 0 and what to work out
    const DAYS: &[(i64, i64, &str, &str, &str)] = &[
        (12, 24, "Badnjaka", "Christmas Eve", "badnjak|badnjaka|badnju vecer|christmas eve|xmas eve"),
        (12, 25, "Božića", "Christmas", "bozic|bozica|bozicu|bozicnih|bozica|christmas|xmas"),
        (12, 31, "Silvestrova", "New Year's Eve", "silvestrovo|silvestrova|stara godina|staru godinu|stare godine|docek|doceka|new years eve|new year s eve"),
        (1, 1, "Nove godine", "New Year", "nova godina|novu godinu|nove godine|novoj godini|new year|new years|new years day"),
        (1, 6, "Sveta tri kralja", "Epiphany", "tri kralja|epiphany"),
        (2, 14, "Valentinova", "Valentine's Day", "valentinovo|valentinova|valentine|valentines|valentines day"),
        (3, 8, "Dana žena", "Women's Day", "dan zena|dana zena|womens day"),
        (4, 1, "prvog travnja", "April Fools' Day", "april fools|prvi april|prvog aprila"),
        (5, 1, "Praznika rada", "Labour Day", "praznik rada|praznika rada|prvi maj|prvog maja|labour day|labor day"),
        (5, 30, "Dana državnosti", "Statehood Day", "dan drzavnosti|dana drzavnosti"),
        (6, 22, "Dana antifašističke borbe", "Anti-Fascist Struggle Day", "antifasisticke|antifasisticke borbe"),
        (8, 5, "Dana pobjede", "Victory Day", "dan pobjede|dana pobjede|oluja|oluje"),
        (8, 15, "Velike Gospe", "Assumption", "velika gospa|velike gospe|assumption"),
        (10, 31, "Noći vještica", "Halloween", "halloween|noc vjestica|noci vjestica"),
        (11, 1, "Svih svetih", "All Saints' Day", "svi sveti|svih svetih|sisvete|all saints"),
        (12, 6, "Svetog Nikole", "Saint Nicholas Day", "sveti nikola|svetog nikole|nikolinje|saint nicholas"),
        (6, 21, "ljeta", "summer", "ljeto|ljeta|summer"),
        (9, 23, "jeseni", "autumn", "jesen|jeseni|autumn|fall"),
        (12, 21, "zime", "winter", "zima|zime|zimu|winter"),
        (3, 20, "proljeća", "spring", "proljece|proljeca|spring"),
        (0, 0, "Uskrsa", "Easter", "uskrs|uskrsa|uskrsu|easter"),
        (0, 60, "Tijelova", "Corpus Christi", "tijelovo|tijelova"),
        (0, 1, "Uskrsnog ponedjeljka", "Easter Monday", "uskrsni ponedjeljak|uskrsnog ponedjeljka|easter monday"),
        (0, -47, "poklada", "Shrove Tuesday", "poklade|poklada|fasnik|fasnika|karneval|karnevala|maskare|maskara|shrove tuesday|pancake day"),
        (-1, 6, "vikenda", "the weekend", "vikend|vikenda|weekend"),
    ];
    let r = row(t, DAYS, |r| r.4)?;
    let (y, _, _) = super::parse::date_of(today);
    let day = match r.0 {
        0 => [y, y + 1].iter().map(|y| easter(*y) + r.1).find(|d| *d >= today)?,
        -1 => today + (r.1 - weekday(today)).rem_euclid(7),
        m => [y, y + 1].iter().map(|y| days_of(*y, m, r.1)).find(|d| *d >= today)?,
    };
    Some((day, r.2, r.3))
}

/// What stands around the thing that is looked for.
pub fn query_words(intent: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match intent {
        "youtube" => (
            &["pusti", "pustaj", "stavi", "daj", "mi", "nam", "na", "youtubeu", "youtube", "youtubea", "jutubu", "jutub", "yt", "ytu", "jutjubu", "nadi", "pronadi", "trazi", "potrazi", "hocu", "zelim", "slusat", "slusati", "gledat", "gledati", "poslusat", "poslusati", "pogledat", "pogledati", "cut", "cuti", "neku", "neki", "neke", "nesto", "od", "pokazi", "otvori", "i", "pjesmu", "video", "videe", "snimku", "molim", "te", "bagley", "hej", "ajde", "ej", "zasviraj", "sviraj", "vrti", "zavrti", "s", "sa",
              "play", "some", "me", "put", "on", "watch", "find", "search", "for", "look", "up", "show", "i", "want", "to", "listen", "hear", "a", "the", "song", "videos", "please", "hey", "youtube", "of", "by", "can", "you", "could", "wanna", "lets", "clip", "music"],
            &["na", "youtubeu", "youtube", "youtubea", "jutubu", "jutub", "yt", "ytu", "jutjubu", "molim", "te", "on", "please", "pls", "bagley", "for", "me", "ajde", "hvala", "thanks", "sa", "s"],
        ),
        "wikipedia" => (
            &["potrazi", "trazi", "nadi", "pronadi", "otvori", "pokazi", "na", "wikipediji", "wikipedija", "wikipediju", "wikipedia", "wiki", "clanak", "o", "sto", "sta", "kaze", "pise", "mi", "molim", "te", "bagley", "hej", "daj", "za", "i",
              "search", "look", "up", "find", "open", "show", "me", "the", "article", "about", "on", "for", "page", "of", "what", "does", "say", "please", "hey", "an", "a"],
            &["na", "wikipediji", "wikipedija", "wikipedia", "wiki", "on", "in", "molim", "te", "please", "bagley", "s", "sa", "from", "clanak", "article", "page"],
        ),
        "maps" => (
            &["pokazi", "nadi", "pronadi", "trazi", "potrazi", "otvori", "mi", "nam", "na", "karti", "kartu", "karta", "karte", "kartama", "mapi", "mapu", "google", "maps", "mapsu", "put", "do", "putanju", "rutu", "ruta", "navigiraj", "navigacija", "navigaciju", "kako", "doci", "dodem", "da", "stici", "stignem", "gdje", "di", "je", "se", "nalazi", "daj", "molim", "te", "bagley", "vozi", "me", "ima", "u", "stavi", "hej", "za", "ima",
              "show", "find", "open", "map", "the", "of", "directions", "to", "route", "navigate", "how", "i", "get", "where", "is", "whats", "a", "way", "drive", "take", "me", "please", "locate", "can", "you", "give", "on", "are", "there", "any", "hey", "for", "search"],
            &["na", "karti", "karte", "google", "maps", "mapsu", "kartama", "mapi", "on", "the", "map", "in", "molim", "te", "please", "bagley", "nalazi"],
        ),
        _ => (
            &["potrazi", "potrazite", "trazi", "nadi", "pronadi", "proguglaj", "guglaj", "googlaj", "izguglaj", "googleaj", "pogledaj", "pretrazi", "provjeri", "mi", "nam", "na", "netu", "internetu", "internet", "web", "webu", "googleu", "guglu", "google", "gugl", "molim", "te", "bagley", "hej", "ajde", "daj", "ej", "nesto", "o", "za", "po", "informacije", "sto", "je", "to", "u", "i", "preko", "online", "pretragu", "pretrazuj",
              "search", "for", "the", "google", "look", "up", "online", "find", "me", "some", "please", "hey", "can", "you", "on", "web", "internet", "info", "information", "about", "do", "a", "run", "quick", "of", "net", "it"],
            &["na", "netu", "internetu", "webu", "googleu", "guglu", "google", "online", "on", "the", "web", "internet", "molim", "te", "please", "pls", "bagley", "for", "me", "net", "in"],
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse::{date_of, toks};
    use super::*;

    #[test]
    fn it_knows_the_names() {
        for (s, v) in [("otvori fejs", "https://www.facebook.com"), ("google karte", "https://www.google.com/maps"), ("idi na jutub", "https://www.youtube.com"), ("otvori e dnevnik", "https://ocjene.skole.hr"), ("otvori njuskalo", "https://www.njuskalo.hr")] {
            assert_eq!(site(&toks(s)).map(|x| x.0), Some(v), "{s}");
        }
        assert!(site(&toks("otvori vrata")).is_none());
        for (s, v) in [("pokazi mi sto sam skinuo", "downloads"), ("otvori dokumente", "documents"), ("isprazni recycle bin", "trash"), ("otvori mapu sa slikama", "pictures"), ("my computer", "pc")] {
            assert_eq!(folder(&toks(s)).map(|x| x.0), Some(v), "{s}");
        }
        for (s, v) in [("gdje se mijenja jezik tipkovnice", "ms-settings:regionlanguage"), ("otvori bluetooth postavke", "ms-settings:bluetooth"), ("open the control panel", "control"), ("sound settings", "ms-settings:sound"), ("postavke windows updatea", "ms-settings:windowsupdate"), ("postavke", "")] {
            assert_eq!(page(&toks(s)).map(|x| x.0).unwrap_or(""), v, "{s}");
        }
        let sc: Vec<(String, String)> = [("flux", "Flux"), ("space", "Space"), ("islands", "Islands"), ("ocean", "Ocean"), ("city", "Neon City")].iter().map(|x| (x.0.into(), x.1.into())).collect();
        for (s, v) in [("daj onu pozadinu s otocima", 2), ("i want the ocean wallpaper", 3), ("stavi neon city", 4), ("stavi zvijezde", 1)] {
            assert_eq!(scene(&toks(s), &sc), Some(v), "{s}");
        }
        assert_eq!(scene(&toks("stavi spilju"), &sc), None);
        assert_eq!(preset(&toks("stavi treble na ekvilajzeru")).unwrap().0, "treble");
    }

    #[test]
    fn it_knows_the_holidays() {
        for (y, m, d) in [(2024, 3, 31), (2025, 4, 20), (2026, 4, 5), (2027, 3, 28), (2028, 4, 16), (2038, 4, 25)] {
            assert_eq!(date_of(easter(y)), (y, m, d));
        }
        let today = days_of(2026, 12, 31);
        let e = |s: &str| event(&toks(s), today).map(|x| (date_of(x.0), x.1));
        assert_eq!(e("koliko ima do bozica"), Some(((2027, 12, 25), "Božića")));
        assert_eq!(e("kad je uskrs"), Some(((2027, 3, 28), "Uskrsa")));
        assert_eq!(e("days left until new year"), Some(((2027, 1, 1), "Nove godine")));
        assert_eq!(e("kad je docek"), Some(((2026, 12, 31), "Silvestrova")));
        assert_eq!(e("koliko do vikenda"), Some(((2027, 1, 2), "vikenda")));
        assert_eq!(e("koliko do place"), None);
    }
}
