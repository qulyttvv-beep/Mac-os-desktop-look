# The lists that the templates (hr.txt, en.txt ..) leave to the generator: apps and what people
# call them, numbers, times, places, things to look up, things to remember. No diacritics.
import random

R = random.Random(1)


def pick(xs):
    return xs[int(R.random() * len(xs))]


# ---------- apps: everything people call them ----------
APPS = """chrome|chrome|chrome|google chrome|krom|hrom|crom|kroum|chorme|chromium
firefox|firefox|fajerfoks|firefoks|mozilla|mozilla firefox|fajrfoks|ff
edge|microsoft edge|edz|edge browser
opera|opera gx|operu|gx
brave|brave browser|brejv
discord|discord|discord|diskord|dc|disc|discorda|disk ord
spotify|spotify|spotify|spotifaj|spotifai|spoti|spotifi|spotifay|spotifaja
steam|steam|steam|stim|steem|stem
whatsapp|whatsapp|vocap|votsap|wacap|whatsap|whats app|wapp|vacap
telegram|telegram|tg|telegram desktop
viber|viber|vajber|vibr
messenger|mesindzer|messinger|facebook messenger
instagram|insta|instac|ig|instagram app
tiktok|tik tok|tiktok app
netflix|netfliks|netflix app
vlc|vlc|vlc player|vlc media player|ve el ce
obs|obs|obs studio|o b s|obs a
photoshop|photoshop|fotosop|ps|adobe photoshop|fotoshop|photosop
illustrator|adobe illustrator|ilustrator
premiere|premiere pro|premijer|adobe premiere
after effects|afterefects|ae
lightroom|lightrum|adobe lightroom
word|word|vord|microsoft word|ms word
excel|excel|eksel|microsoft excel|exel|eksl
powerpoint|power point|pauer point|ppt|pauerpoint|microsoft powerpoint
outlook|autluk|aut luk|microsoft outlook
teams|teams|tims|microsoft teams|ms teams
onenote|one note|van nout
access|microsoft access
notepad|notepad|notpad|noutped|notepad plus plus|notepad++|blok za pisanje
calculator|kalkulator|kalkulator|digitron|calc|kalkulator app
paint|paint|pejnt|mspaint|paint 3d|bojanje
explorer|file explorer|windows explorer|eksplorer|datoteke
vs code|vs code|vscode|visual studio code|ve es kod|code
visual studio|vizual studio|vs
blender|blender|blender 3d
unity|unity hub|juniti
unreal engine|unreal|unreal editor
fl studio|fl|fruity loops|ef el studio
ableton|ableton live
audacity|audasiti
winrar|win rar|vinrar
7zip|7 zip|seven zip
task manager|task manager|task menadzer|upravitelj zadataka|taskmanager|upravitelj zadacima
cmd|command prompt|naredbeni redak|terminal|terminal|windows terminal|konzolu
powershell|pauersel|power shell
docker|docker desktop
postman|postmen
figma|figma
slack|slek
zoom|zoom|zum|zoom meetings
skype|skajp
minecraft|minecraft|majnkraft|minecraft launcher|majnkreft|majnkrafta|mc
fortnite|fortnite|fortnajt|fortnait
roblox|roblox|robloks
gta|gta|gta 5|gta v|gta san andreas|dzi ti ej|gta online
counter strike|cs|cs2|cs go|csgo|counter|kaunter|kaunter strajk
valorant|valorant|valo|valoran
league of legends|lol|league|lolic|ligu legendi
dota|dota 2
rocket league|rocket lig|roket lig
fifa|ea fc|fifu|fc 25|eafc
euro truck|euro truck simulator|ets|ets2|truck simulator
kerbal space program|ksp|kerbal
the sims|sims|sims 4|simse
hogwarts legacy|hogwarts
elden ring|eldn ring
cyberpunk|cyberpunk 2077
forza|forza horizon
rust|rust
apex|apex legends
overwatch|overvoc
among us|among as
stardew valley|stardew
terraria|terariju
witcher|vjesca|the witcher 3
red dead|red dead redemption|rdr2
resident evil|re4
epic games|epic|epik|epic games launcher|epik gejms
battle net|blizzard|battlenet
ubisoft connect|uplay|ubisoft
gog galaxy|gog
xbox|xbox app|iksboks
geforce experience|nvidia|nvidia app|dzifors
lm studio|el em studio|lmstudio
chatgpt|chat gpt|gpt|cet dzi pi ti|cat gpt
claude|claude|klod|claude desktop
github desktop|github
android studio|android studijo
intellij|pycharm|webstorm|idea
arduino|arduino ide
cura|ultimaker cura|kuru
prusa slicer|prusaslicer|prusa
bambu studio|bambu
autocad|auto cad|autokad
fusion 360|fusion|fjuzn
sketchup|skecap
solidworks|solid vorks
matlab|matlab
geogebra|geogebru
calendar|kalendar|kalendar app
mail|mejl|mail app
camera|kamera app
notes|biljeske app|notes app
launchpad|lanc ped
finder|fajnder
safari|safari
tor|tor browser
qbittorrent|utorrent|torrent|bittorrent
itunes|ajtjuns|apple music
adobe reader|acrobat|adobe acrobat|acrobat reader|pdf reader
davinci resolve|davinci|da vinci|resolve
capcut|cap cut|kepkat
canva|kanva
handbrake|hendbrejk
gimp|gimp
krita|kritu
inkscape|inkskejp
libreoffice|libre office|libre writer
photos|fotografije|galeriju
microsoft store|store|windows store
voicemeeter|vojsmiter
rainmeter|rejnmiter
teamviewer|team viewer|timvjuer
anydesk|eni desk
putty|puti
filezilla|fajlzila
virtualbox|virtual box|vmware
winamp|vinemp
thunderbird|tanderbird
signal|signal app
twitch|tvic
soundcloud|saundklaud
deezer|dizer
tidal|tajdal
kindle|kindl
bitwarden|lastpass|keepass|1password
malwarebytes|avast|antivirus|windows defender
hwinfo|cpu z|msi afterburner|afterburner|gpu z
logitech g hub|g hub|ghub
razer synapse|synapse|razer
corsair icue|icue
signalrgb|signal rgb
wallpaper engine|wallpaper endzin
streamlabs|strim labs
sublime text|sublime
eclipse|eklips
unity editor|godot|godot engine
kodi|plex|stremio|jellyfin
nordvpn|nord vpn|proton vpn|vpn
ccleaner|si kliner
everything|total commander
obsidian|notion|todoist|trello|evernote
miro|loom|webex|google meet
simplenote|sticky notes|ljepljive biljeske
snipping tool|alat za izrezivanje""".split("\n")
APPS = [a.split("|") for a in APPS]

GAMES = """minecraft fortnite roblox valorant fifa lol dota rust apex terraria tetris pacman|gta|gta 5|gta san andreas|cs|cs2|counter strike|league of legends|rocket league|euro truck|ksp|kerbal|sims 4|the sims|hogwarts legacy|elden ring|cyberpunk|forza|overwatch|among us|stardew valley|witcher|red dead|resident evil|sah|soliter|pasijans|assassins creed|god of war|spiderman|hitman|far cry|call of duty|cod|warzone|battlefield|civilization|football manager|nba 2k|need for speed|nfs|mafiju|diablo|world of warcraft|wow|satisfactory|factorio|subnautica|portal|half life|left 4 dead|phasmophobia|dead by daylight|genshin|palworld|baldurs gate|helldivers|the forest|raft|garrys mod|geometry dash|brawl stars|clash royale|beamng|assetto corsa|f1|gran turismo|tekken|mortal kombat|doom|skyrim|fallout|heroes 3|age of empires|warcraft 3|crash bandicoot|igru|majnkraft|fortnajt"""
GAMES = [g for part in GAMES.split("|") for g in (part.split() if part.startswith("minecraft") else [part])]

SYL = "ba be bi bo bu ca ce co da de di do fa fe fi fo ga ge go gu ha he ja jo ka ke ki ko ku la le li lo lu ma me mi mo mu na ne ni no nu pa pe pi po ra re ri ro ru sa se si so su ta te ti to tu va ve vi vo za ze zi zo tra pro kra ste plu sto dex lix max ron tek vox zen nix lab hub ify app ble cat flo gen ion jet lum neo orb pix qu rex syn ter ul ver win xen yo zap ster net soft ware mark point base link view craft land mind quest storm".split()


def newapp():
    """An app nobody has heard of: "otvori X" must still mean opening it."""
    r = R.random()
    if r < 0.45:
        w = "".join(pick(SYL) for _ in range(R.randint(2, 3)))
    elif r < 0.65:
        w = "".join(pick(SYL) for _ in range(2)) + " " + pick(["studio", "pro", "launcher", "player", "editor", "manager", "tool", "client", "desktop", "app", "3d", "ide", "viewer", "maker", "cleaner", "remote", "converter", "2", "x", "suite"])
    elif r < 0.85:
        w = pick(["sound", "photo", "video", "file", "disk", "code", "net", "cloud", "game", "mind", "sky", "star", "fire", "air", "blue", "dark", "fast", "easy", "smart", "super", "open", "free", "auto", "team", "task", "paper", "pixel", "robo", "mega", "micro"]) + pick([" ", ""]) + pick(["forge", "studio", "box", "flow", "craft", "works", "hub", "lab", "drive", "cast", "wave", "desk", "pad", "tube", "sync", "scan", "burn", "view", "edit", "mix", "zilla", "maker", "master", "point", "space", "shot"])
    else:
        w = pick(SYL) + pick(SYL) + str(R.randint(1, 9))
    return w


def app():
    a = pick(APPS)
    return a[0] if R.random() < 0.4 else pick(a)


VOW = "aeiou"


def acc(w):
    """What Croatian does with it after "otvori": mostly nothing, a name in -a gets -u."""
    r = R.random()
    if w.endswith("a") and len(w) > 3 and r < 0.6:
        return w[:-1] + "u"
    if r < 0.12 and w[-1] not in VOW and w[-1].isalpha():
        return w + "a"
    return w


def gen_(w):
    if w.endswith("a") and len(w) > 3:
        return w[:-1] + "e"
    if w[-1] in "eiou":
        return w + pick(["a", "ja", " a"]) if w[-1] != "e" else pick([w[:-1] + "a", w + "a", w + " a"])
    if w.endswith("y"):
        return pick([w + "ja", w[:-1] + "ija", w + "a", w + " a"])
    if not w[-1].isalpha():
        return pick([w + "ice", w + " a", w])
    return pick([w + "a", w + "a", w + "a", w + " a"])


def loc_(w):
    if w.endswith("a") and len(w) > 3:
        return w[:-1] + "i"
    if w[-1] == "e":
        return pick([w[:-1] + "u", w + "u"])
    return pick([w + "u", w + "u", w + " u", w])


def ins_(w):
    if w.endswith("a") and len(w) > 3:
        return w[:-1] + "om"
    if w[-1] == "e":
        return pick([w[:-1] + "om", w + "om"])
    return pick([w + "om", w + "om", w + "em", w + " om"])


# ---------- numbers ----------
HR1 = "nula jedan dva tri cetiri pet sest sedam osam devet deset jedanaest dvanaest trinaest cetrnaest petnaest sesnaest sedamnaest osamnaest devetnaest".split()
HR10 = "x x dvadeset trideset cetrdeset pedeset sezdeset sedamdeset osamdeset devedeset".split()
EN1 = "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen".split()
EN10 = "x x twenty thirty forty fifty sixty seventy eighty ninety".split()


def words(n, lang):
    one, ten, h = (HR1, HR10, "sto") if lang == "hr" else (EN1, EN10, "a hundred")
    if n < 20:
        return one[n]
    if n < 100:
        t, o = ten[n // 10], n % 10
        if not o:
            return t
        return t + ((pick([" ", " i "])) if lang == "hr" else " ") + one[o]
    if n == 100:
        return h if R.random() < 0.7 else "sto" if lang == "hr" else "one hundred"
    if n < 200 and lang == "hr":
        return "sto " + words(n - 100, lang)
    return str(n)


def num():
    r = R.random()
    if r < 0.35:
        return str(R.randint(0, 10) * 10)
    if r < 0.6:
        return str(R.randint(0, 20) * 5)
    if r < 0.95:
        return str(R.randint(1, 100))
    return pick(["0", "100", "1", "3.5", "2,5", "12.5"])


def numw(lang):
    r = R.random()
    if r < 0.5:
        return words(R.randint(0, 10) * 10, lang)
    if r < 0.75:
        return words(R.randint(1, 20) * 5, lang)
    return words(R.randint(1, 100), lang)


def n10(lang):
    n = pick([5, 10, 10, 10, 20, 15, 2, 3, 5, 25, 30, 1])
    return words(n, lang) if R.random() < 0.4 else str(n)


def big():
    r = R.random()
    if r < 0.4:
        return str(R.randint(2, 100))
    if r < 0.75:
        return str(R.randint(100, 1000))
    if r < 0.9:
        return str(R.randint(1, 50) * 100)
    return pick([str(R.randint(1000, 99999)), "12.5", "3,14", "0.5", "99,9", "1000000"])


def expr(lang):
    n = lambda: str(R.randint(1, 99)) if R.random() < 0.6 else big()
    w = lambda: words(R.randint(1, 30), lang) if R.random() < 0.4 else n()
    if lang == "hr":
        ops = ["plus", "plus", "minus", "puta", "puta", "podijeljeno s", "podijeljeno sa", "kroz", "i", "na", "x", "posto od"]
    else:
        ops = ["plus", "plus", "minus", "times", "times", "divided by", "over", "x", "multiplied by", "and", "percent of", "mod"]
    r = R.random()
    if r < 0.35:
        o = pick(["+", "-", "*", "/", "x", "+", "*"])
        sp = pick(["", "", " "])
        return n() + sp + o + sp + n()
    if r < 0.45:
        o, q = pick("+-*/"), pick("+-*/")
        sp = pick(["", " "])
        return pick([f"{n()}{sp}{o}{sp}{n()}{sp}{q}{sp}{n()}", f"({n()}{sp}{o}{sp}{n()}){sp}{q}{sp}{n()}", f"{n()}{sp}{o}{sp}({n()}{sp}{q}{sp}{n()})"])
    if r < 0.5:
        return pick([f"{n()}^2", f"{n()} ^ 3", f"{n()}%", f"{n()} % {n()}", f"sqrt {n()}", f"{n()}! "])
    if r < 0.6:
        return f"{w()} {pick(ops)} {w()} {pick(ops)} {w()}"
    return f"{w()} {pick(ops)} {w()}"


# ---------- units: one, after a number, plural accusative, genitive plural ----------
UNITS_HR = """kilometar|kilometara|kilometre|kilometara|km
metar|metara|metre|metara|m
centimetar|centimetara|centimetre|centimetara|cm
milimetar|milimetara|milimetre|milimetara|mm
milja|milja|milje|milja|mi
inc|inca|ince|inca|incha|inches
stopa|stopa|stope|stopa|ft
jard|jardi|jarde|jardi|yd
kilogram|kilograma|kilograme|kilograma|kg|kila|kile
gram|grama|grame|grama|g
dekagram|dekagrama|deke|deka|dkg
tona|tona|tone|tona|t
funta|funti|funte|funti|lb|lbs
unca|unci|unce|unci|oz
litra|litara|litre|litara|l
decilitar|decilitara|decilitre|decilitara|dl
mililitar|mililitara|mililitre|mililitara|ml
galon|galona|galone|galona|gal
sat|sati|sate|sati|h
minuta|minuta|minute|minuta|min
sekunda|sekundi|sekunde|sekundi|s|sek
dan|dana|dane|dana
tjedan|tjedana|tjedne|tjedana
godina|godina|godine|godina
stupanj celzijusa|stupnjeva celzijusa|celzijuse|celzijusa|celzija|c
farenhajt|farenhajta|farenhajte|farenhajta|fahrenheita|f
gigabajt|gigabajta|gigabajte|gigabajta|gb
megabajt|megabajta|megabajte|megabajta|mb
terabajt|terabajta|terabajte|terabajta|tb
kilobajt|kilobajta|kilobajte|kilobajta|kb
hektar|hektara|hektare|hektara|ha
kilometar na sat|kilometara na sat|milje na sat|milja na sat|km h|mph
konj|konja|kilovate|kilovata|kw|ks
kalorija|kalorija|kalorije|kalorija|kcal|dzule|dzula
zlica|zlica|zlice|zlica
solja|solja|salice|salica""".split("\n")
UNITS_HR = [u.split("|") for u in UNITS_HR]
UNITS_EN = """kilometer|kilometers|km|kilometres|kms
meter|meters|m|metres
centimeter|centimeters|cm|centimetres
millimeter|millimeters|mm
mile|miles|mi
inch|inches|in
foot|feet|ft
yard|yards|yd
kilogram|kilograms|kg|kilos|kilo
gram|grams|g
pound|pounds|lbs|lb
ounce|ounces|oz
stone|stones
ton|tons|tonnes
liter|liters|l|litres
milliliter|milliliters|ml
gallon|gallons|gal
cup|cups
tablespoon|tablespoons|tbsp
teaspoon|teaspoons|tsp
pint|pints
hour|hours|h
minute|minutes|min
second|seconds|sec
day|days
week|weeks
year|years
degree celsius|degrees celsius|celsius|c
degree fahrenheit|degrees fahrenheit|fahrenheit|f
gigabyte|gigabytes|gb
megabyte|megabytes|mb
terabyte|terabytes|tb
kilobyte|kilobytes|kb
acre|acres|hectares
mile per hour|miles per hour|mph|kph|kmh
horsepower|horsepower|kilowatts|hp|kw
calorie|calories|kcal|joules""".split("\n")
UNITS_EN = [u.split("|") for u in UNITS_EN]


def unit(kind, lang):
    if lang == "hr":
        u = pick(UNITS_HR)
        if kind == "un":
            return u[0]
        if kind == "ua":
            return pick([u[1], u[1]] + u[4:])
        if kind == "ub":
            return pick([u[2], u[2]] + u[4:])
        return pick([u[3], u[3], u[3]] + u[4:])
    u = pick(UNITS_EN)
    return u[0] if kind == "un" else pick([u[1], u[1]] + u[2:])


# ---------- durations and times ----------
def dur(lang):
    r = R.random()
    if lang == "hr":
        if r < 0.45:
            n = pick([1, 2, 3, 4, 5, 5, 5, 6, 7, 8, 9, 10, 10, 10, 12, 15, 15, 20, 20, 25, 30, 30, 40, 45, 45, 50, 60, 90])
            s = words(n, lang) if R.random() < 0.35 else str(n)
            if s == "jedan":
                s = "jednu"
            if s == "dva":
                s = "dvije"
            u = "minutu" if n == 1 else "minute" if n in (2, 3, 4) else "minuta"
            return s + pick([" ", " ", " ", ""] if s.isdigit() else [" "]) + pick([u, u, u, "min", "min", "minuta", "m"])
        if r < 0.55:
            n = pick([10, 20, 30, 30, 45, 60, 90, 15, 5])
            return (words(n, lang) if R.random() < 0.3 else str(n)) + " " + pick(["sekundi", "sekundi", "sek", "s", "sekunde"])
        if r < 0.75:
            return pick(["sat vremena", "sat", "jedan sat", "sat i pol", "sat ipo", "pola sata", "pola sata", "pola sata", "po sata", "pol sata", "pola ure", "cetvrt sata", "tri cetvrt sata", "sat i 15 minuta", "sat i petnaest minuta", "minutu", "minutu i pol", "sat i 20", "dva i pol sata", "pola minute", "sat i deset minuta", "frtalj sata"])
        if r < 0.92:
            n = pick([1, 2, 2, 3, 4, 5, 6, 8, 10, 12, 24])
            s = words(n, lang) if R.random() < 0.4 else str(n)
            u = "sat" if n == 1 else "sata" if n in (2, 3, 4, 24) else "sati"
            return s + " " + pick([u, u, u, "h", "sata"])
        return pick(["2 dana", "tjedan dana", "3 dana", "dva dana", "mjesec dana", "1h 30min", "1h", "5m", "tri i pol minute", "2 sata i 10 minuta", "10 do 15 minuta", "par minuta", "pet minutica", "minutu dvije"])
    if r < 0.5:
        n = pick([1, 2, 3, 4, 5, 5, 5, 6, 7, 8, 9, 10, 10, 10, 12, 15, 15, 20, 20, 25, 30, 30, 40, 45, 45, 50, 60, 90])
        s = words(n, lang) if R.random() < 0.4 else str(n)
        return s + pick([" ", " ", " ", ""] if s.isdigit() else [" "]) + pick(["minute" if n == 1 else "minutes"] * 4 + ["min", "mins", "minute", "m"])
    if r < 0.6:
        n = pick([10, 20, 30, 30, 45, 60, 90, 15, 5])
        return (words(n, lang) if R.random() < 0.3 else str(n)) + " " + pick(["seconds", "seconds", "sec", "secs"])
    if r < 0.78:
        return pick(["an hour", "an hour", "one hour", "half an hour", "half an hour", "an hour and a half", "a half hour", "a quarter of an hour", "three quarters of an hour", "a minute", "a minute and a half", "one and a half hours", "two and a half hours", "half a minute", "an hour and fifteen minutes", "one hour twenty", "a couple of minutes"])
    if r < 0.93:
        n = pick([1, 2, 2, 3, 4, 5, 6, 8, 10, 12, 24])
        s = words(n, lang) if R.random() < 0.4 else str(n)
        return s + " " + pick(["hour" if n == 1 else "hours"] * 4 + ["h", "hrs"])
    return pick(["2 days", "a week", "3 days", "two days", "1h 30min", "1h", "5m", "three and a half minutes", "2 hours and 10 minutes", "a few minutes", "a day", "a month"])


def clock(lang):
    r = R.random()
    h = R.randint(5, 23) if R.random() < 0.6 else R.randint(1, 12)
    m = pick([0, 15, 30, 45, 30, 15, 5, 10, 20, 25, 40, 50, 55, R.randint(0, 59)])
    if lang == "hr":
        hw = words(h, lang) if R.random() < 0.45 else str(h)
        h12 = R.randint(1, 12)
        hw12 = words(h12, lang) if R.random() < 0.6 else str(h12)
        if r < 0.22:
            return f"{h}:{m:02d}"
        if r < 0.27:
            return f"{h}.{m:02d}"
        if r < 0.5:
            return hw + pick(["", "", "", " sati", " sati", "h", " ujutro", " navecer", " popodne", " ujutru", " uvecer"])
        if r < 0.65:
            return "pola " + hw12 + pick(["", "", " ujutro", " navecer"])
        if r < 0.75:
            return f"{words(pick([5, 10, 15, 20]), lang) if R.random() < 0.5 else pick([5, 10, 15, 20])} do {hw12}"
        if r < 0.86:
            return f"{hw} i {words(m, lang) if R.random() < 0.4 else m}"
        if r < 0.92:
            return pick(["podne", "ponoc", "podne", "ponoci"])
        return pick([f"{hw} i pol", f"{h} {m:02d}", f"{h} ujutro", f"{h:02d}:{m:02d}", f"{h}:{m:02d} ujutro", f"frtalj {hw12}", f"tri frtalj {hw12}", f"{h}h", f"{h} i {m} navecer"])
    h12 = R.randint(1, 12)
    hw = words(h12, lang) if R.random() < 0.45 else str(h12)
    if r < 0.2:
        return f"{h}:{m:02d}"
    if r < 0.4:
        return f"{h12}{pick([' ', ''])}{pick(['am', 'pm', 'am', 'pm', 'a m', 'p m', ' oclock', ' oclock'])}".replace("  ", " ")
    if r < 0.5:
        return f"{h12}:{m:02d}{pick([' ', ''])}{pick(['am', 'pm'])}"
    if r < 0.66:
        return hw
    if r < 0.76:
        return f"{hw} {words(pick([15, 20, 30, 40, 45, 50, 10]), lang)}"
    if r < 0.84:
        return f"half past {hw}"
    if r < 0.9:
        return f"{pick(['quarter to', 'quarter past', 'a quarter to', 'ten to', 'five past', 'twenty past', 'ten past'])} {hw}"
    if r < 0.95:
        return pick(["noon", "midnight", "midday"])
    return pick([f"{hw} in the morning", f"{hw} in the evening", f"{hw} oclock", f"{hw} tonight"])


MON_N = "sijecanj veljaca ozujak travanj svibanj lipanj srpanj kolovoz rujan listopad studeni prosinac".split()
MON_G = "sijecnja veljace ozujka travnja svibnja lipnja srpnja kolovoza rujna listopada studenog prosinca".split()
MON_E = "january february march april may june july august september october november december".split()
ORD_HR = "prvi drugi treci cetvrti peti sesti sedmi osmi deveti deseti".split()
ORD_EN = "first second third fourth fifth sixth seventh eighth ninth tenth".split()


def date(kind, lang):
    d, m = R.randint(1, 28), R.randint(1, 12)
    if lang == "hr":
        g = kind == "g"
        r = R.random()
        if r < 0.35:
            return f"{d} {MON_G[m - 1]}" if R.random() < 0.5 else f"{d}. {MON_G[m - 1]}"
        if r < 0.65:
            return pick([f"{d}.{m}.", f"{d}. {m}.", f"{d}.{m}", f"{d} {m}"])
        if r < 0.85:
            o = pick(ORD_HR)
            o = (o[:-1] + ("eg" if o == "treci" else "og")) if g else o
            return f"{o} {MON_G[m - 1]}"
        return pick([f"{words(d, lang)} {MON_G[m - 1]}", MON_G[m - 1] if g else MON_N[m - 1]])
    r = R.random()
    if r < 0.4:
        return f"{MON_E[m - 1]} {d}{pick(['', 'th', 'th'])}"
    if r < 0.6:
        return f"the {d}{pick(['th', 'th', ''])} of {MON_E[m - 1]}"
    if r < 0.8:
        return f"{MON_E[m - 1]} {pick(ORD_EN)}"
    return pick([f"{d}.{m}.", f"{m}/{d}", f"{pick(ORD_EN)} of {MON_E[m - 1]}", MON_E[m - 1]])


# ---------- places ----------
CITIES = """zagreb|zagreba|zagrebu
split|splita|splitu
rijeka|rijeke|rijeci
osijek|osijeka|osijeku
zadar|zadra|zadru
pula|pule|puli
dubrovnik|dubrovnika|dubrovniku
sibenik|sibenika|sibeniku
varazdin|varazdina|varazdinu
karlovac|karlovca|karlovcu
slavonski brod|slavonskog broda|slavonskom brodu
sisak|siska|sisku
vinkovci|vinkovaca|vinkovcima
vukovar|vukovara|vukovaru
bjelovar|bjelovara|bjelovaru
cakovec|cakovca|cakovcu
makarska|makarske|makarskoj
rovinj|rovinja|rovinju
porec|poreca|porecu
trogir|trogira|trogiru
velika gorica|velike gorice|velikoj gorici
samobor|samobora|samoboru
gospic|gospica|gospicu
knin|knina|kninu
sinj|sinja|sinju
mostar|mostara|mostaru
sarajevo|sarajeva|sarajevu
banja luka|banja luke|banja luci
tuzla|tuzle|tuzli
beograd|beograda|beogradu
novi sad|novog sada|novom sadu
ljubljana|ljubljane|ljubljani
maribor|maribora|mariboru
bec|beca|becu
graz|graza|grazu
budimpesta|budimpeste|budimpesti
prag|praga|pragu
trst|trsta|trstu
venecija|venecije|veneciji
rim|rima|rimu
milano|milana|milanu
minhen|minhena|minhenu
berlin|berlina|berlinu
pariz|pariza|parizu
london|londona|londonu
madrid|madrida|madridu
barcelona|barcelone|barceloni
amsterdam|amsterdama|amsterdamu
bruxelles|bruxellesa|bruxellesu
istanbul|istanbula|istanbulu
atena|atene|ateni
new york|new yorka|new yorku
los angeles|los angelesa|los angelesu
tokio|tokija|tokiju
dubai|dubaija|dubaiju
moskva|moskve|moskvi
dublin|dublina|dublinu
hvar|hvara|hvaru
krk|krka|krku
brac|braca|bracu""".split("\n")
CITIES = [c.split("|") for c in CITIES]
CITIES_EN = "london|paris|new york|berlin|rome|madrid|tokyo|dublin|zagreb|split|vienna|prague|los angeles|chicago|boston|seattle|san francisco|sydney|toronto|amsterdam|barcelona|budapest|istanbul|athens|moscow|dubai|manchester|edinburgh|liverpool|munich|venice|milan|lisbon|oslo|stockholm|copenhagen|helsinki|warsaw|belgrade|sarajevo|ljubljana|dubrovnik|rijeka|zadar|miami|texas|singapore|hong kong|cape town|birmingham|bristol|glasgow|denver|atlanta".split("|")
PLACES = CITIES + [p.split("|") for p in """plitvicka jezera|plitvickih jezera
aerodrom|aerodroma
zracna luka|zracne luke
kolodvor|kolodvora
glavni kolodvor|glavnog kolodvora
autobusni kolodvor|autobusnog kolodvora
bolnica|bolnice
trg bana jelacica|trga bana jelacica
ilica|ilice
arena centar|arena centra
maksimir|maksimira
jarun|jaruna
ikea|ikee
westgate|westgatea
velebit|velebita
krapinske toplice|krapinskih toplica
medvednica|medvednice
sljeme|sljemena
eiffelov toranj|eiffelovog tornja
koloseum|koloseuma
bosna|bosne
italija|italije
njemacka|njemacke
slovenija|slovenije
austrija|austrije
madarska|madarske
spanjolska|spanjolske
japan|japana
australija|australije
island|islanda
istra|istre
dalmacija|dalmacije
ulica kralja tomislava|ulice kralja tomislava
vukovarska ulica|vukovarske ulice
savska cesta|savske ceste
trznica|trznice
stadion poljud|stadiona poljud
doma|doma
moja skola|moje skole
granica|granice
more|mora""".split("\n")]
PLACES_EN = CITIES_EN + "the airport|the train station|the bus station|the hospital|the city centre|the nearest beach|heathrow|the eiffel tower|the colosseum|times square|central park|buckingham palace|the louvre|the grand canyon|croatia|italy|germany|france|spain|iceland|japan|australia|the plitvice lakes|baker street|oxford street|221b baker street|the city hall|the main square|the stadium|ikea|the zoo|the museum|the harbour|the old town|niagara falls|mount everest|home|work|my school|the border|disneyland|route 66".split("|")
POI_HR = "ljekarna|apoteka|benzinska|benzinska postaja|pumpa|trgovina|ducan|restoran|bankomat|bolnica|pizzeria|kafic|pekara|parking|autopraonica|hotel|teretana|skola|vrtic|posta|banka|kladionica|kino|bazen|plaza|muzej|konzum|lidl|kaufland|spar|plodine|dm|mcdonalds|kfc|burger king|kebab|cevabdzinica|zubar|doktor|veterinar|frizer|knjiznica|policija|servis za mobitele|autobusna stanica|tramvajska stanica|punionica za elektricna auta|igraliste|park|crkva|trznica|bauhaus|decathlon".split("|")
POI_EN = "pharmacy|gas station|petrol station|supermarket|grocery store|restaurant|atm|cash machine|hospital|pizza place|coffee shop|cafe|bakery|parking lot|car park|car wash|hotel|gym|school|post office|bank|cinema|movie theater|pool|beach|museum|lidl|tesco|walmart|mcdonalds|starbucks|burger king|kfc|sushi restaurant|chinese restaurant|dentist|vet|barber|library|police station|bus stop|subway station|charging station|playground|park|church|hardware store|bookstore|pub|bar|ice cream shop|train station|laundromat".split("|")

# ---------- the web ----------
SITES = "index|index|jutarnji|jutarnji list|24sata|24 sata|net hr|vecernji|slobodna dalmacija|njuskalo|njuskalo|njuskala|reddit|reddit|facebook|facebook|fejs|youtube|youtube|jutub|gmail|gmail|github|twitter|linkedin|twitch|pinterest|booking|airbnb|amazon|ebay|aliexpress|temu|hrt|nova tv|rtl|sofascore|flashscore|rezultati|forum|bug|bug hr|zimo|links|instar|konzum|e dnevnik|ednevnik|e gradani|e banking|internet bankarstvo|loomen|merlin|google|google drive|google docs|google prevoditelj|chatgpt|wikipedia|imdb|netflix|hbo max|disney plus|spotify web|stack overflow|steam store|index oglasi|bolha|oglasnik|klix|b92|blic|telegram hr|dnevnik|tportal|n1|gol hr|sportske novosti|soundcloud|canva|quora|medium|yahoo|bbc|cnn|the guardian|espn|roblox|scribd|coolinarika|recepti|meteo|dhmz|vecernji list".split("|")
SITES_EN = "reddit|reddit|facebook|youtube|youtube|gmail|gmail|github|twitter|linkedin|twitch|pinterest|booking|airbnb|amazon|amazon|ebay|aliexpress|temu|bbc|bbc news|cnn|the guardian|espn|google|google drive|google docs|google translate|google calendar|chatgpt|wikipedia|imdb|netflix|hbo max|disney plus|hulu|stack overflow|steam store|quora|medium|yahoo|yahoo finance|craigslist|etsy|paypal|instagram|tiktok|x|hacker news|the new york times|the verge|nasa|weather channel|soundcloud|canva|outlook web|index|njuskalo|walmart|target|ikea|rightmove|skyscanner|tripadvisor|duolingo|khan academy|coursera|udemy|the onion|w3schools|npm|docs rs|crates io|patreon|kickstarter|bandcamp|archive".split("|")
DOMAINS = "index.hr|youtube.com|www.google.com|google.com|github.com|reddit.com|njuskalo.hr|www.njuskalo.hr|facebook.com|www.facebook.com|24sata.hr|jutarnji.hr|net.hr|hrt.hr|bug.hr|links.hr|amazon.com|amazon.de|ebay.com|twitter.com|x.com|linkedin.com|twitch.tv|wikipedia.org|hr.wikipedia.org|en.wikipedia.org|gmail.com|mail.google.com|drive.google.com|chatgpt.com|claude.ai|stackoverflow.com|rust-lang.org|docs.rs|python.org|bbc.co.uk|cnn.com|e-dnevnik.skole.hr|gov.hr|fer.hr|unizg.hr|carnet.hr|sofascore.com|imdb.com|netflix.com|booking.com|https://index.hr|https://www.youtube.com|http://localhost:3000|localhost:8080|example.com|klix.ba|b92.net|bolha.com|gol.hr|dhmz.hr|konzum.hr|instagram.com|tiktok.com|openai.com|anthropic.com|crates.io|npmjs.com|figma.com|canva.com|spotify.com|steampowered.com|store.steampowered.com|discord.com|web.whatsapp.com|deepl.com|translate.google.com|maps.google.com|meteo.hr".split("|")

Q_HR = """najbolje slusalice do 100 eura|recept za palacinke|recept za stoglavu|kako ispeci kruh|vremenska prognoza za more|jeftine letove za london|hoteli u splitu|novi zakon o radu|cijena zlata|tecaj eura i dolara|rtx 5090 cijena|najbolji laptop za studente|kad je pocinje skola|radno vrijeme konzuma|telefonski broj poste|red voznje autobusa|vozni red vlakova|rezultati utakmice|dinamo hajduk|rezultat hajduka|raspored prvenstva|tko je izmislio internet|simptomi gripe|kako popraviti slavinu|najblizi restoran|popis lektira|rusko ukrajinski rat|vijesti|zadnje vijesti|cijene goriva|kako skinuti mrlju od vina|poklon za curu|ideje za rodendan|polovni bicikl|rabljeni auto|stan za najam zagreb|posao u rijeci|online tecaj engleskog|hrvatsko engleski rjecnik|sinonimi za lijep|kako instalirati linux|rust programiranje|python tutorial|greska 0x80070005|zasto mi laga igra|driver za graficku|nvidia driveri|povijest zagreba|drugi svjetski rat|nikola tesla|horoskop za djevicu|kako smrsavjeti|vjezbe za leda|kalorije u banani|cijena iphonea|usporedba iphone i samsung|nove tenisice|crne cizme|bijela haljina|karte za coldplay|kino program|filmovi u kinu|najbolje serije|glumci iz kuma|tekst pjesme|akordi za gitaru|macke|psi za udomljavanje|kako trenirati psa|kemijski elementi|formula za povrsinu kruga|zadaci iz matematike|pdf udzbenik|lijek za glavobolju|dezurna ljekarna|zubar u zagrebu|sretan bozic slike|kostim za maskenbal|recepti za rucak|brzi kolac|dijeta bez secera|zimske gume|servis auta|kako registrirati auto|cijena struje|solarni paneli|bitcoin cijena|dionice tesle|plaza u blizini|izlet za vikend|plitvice ulaznice|trajekt za hvar|vinjeta za sloveniju|putovnica dokumenti|kako napisati zivotopis|primjer molbe|zivotinje na selu|dinosauri|svemir|crne rupe|kako nastaje duga|covid|pcele|uzgoj rajcica|zuta patka|rubikova kocka rjesenje|kad je dan drzavnosti|neradni dani 2027|najveci otok|glavni grad perua|koliko ljudi zivi u kini|tko je pobijedio na euroviziji|gdje kupiti playstation|stranice za ucenje|glazbeni festivali|exit festival|ultra split""".split("|")
Q_EN = """best headphones under 100|pancake recipe|how to bake bread|cheap flights to london|hotels in rome|the gold price|euro to dollar rate|rtx 5090 price|best laptop for students|opening hours of ikea|bus timetable|train schedule|the score of the game|football results|who invented the internet|flu symptoms|how to fix a tap|news about ukraine|the latest news|gas prices|gift ideas for her|birthday ideas|used bikes|second hand cars|flats for rent|jobs in berlin|english course online|synonyms for beautiful|how to install linux|rust programming|python tutorial|error 0x80070005|why is my game lagging|graphics card drivers|nvidia drivers|history of london|second world war|nikola tesla|virgo horoscope|how to lose weight|back exercises|calories in a banana|iphone price|iphone vs samsung|new sneakers|black boots|white dress|coldplay tickets|cinema listings|movies in theaters|best tv shows|cast of the godfather|song lyrics|guitar chords|cats|dogs for adoption|how to train a dog|periodic table|area of a circle formula|maths exercises|pdf textbook|headache medicine|a dentist in london|happy christmas pictures|halloween costumes|lunch recipes|quick cake|sugar free diet|winter tyres|car service|solar panels|bitcoin price|tesla stock|weekend trips|national park tickets|ferry times|passport documents|how to write a resume|cover letter example|dinosaurs|space|black holes|how rainbows form|bees|growing tomatoes|rubiks cube solution|public holidays|the biggest island|capital of peru|population of china|who won eurovision|where to buy a playstation|music festivals|mechanical keyboards|chicken soup|sourdough|red pandas|the meaning of words|weather radar|cheap monitors|a good vacuum cleaner|running shoes|trail maps|electric cars|vegan recipes|knitting patterns|how to tie a tie|the pythagorean theorem|spanish verbs|moving companies|tax forms|a plumber|gaming chairs""".split("|")
NOUNS_HR = "macka auto kuca knjiga bicikl telefon sunce film posao skola zubar pizza torta ormar stol lampa vrt pas konj avion vlak brod most rijeka planina jezero otok grad selo cesta park klupa drvo cvijet ruza list jabuka kruska sljiva tresnja kava caj mlijeko sir kruh maslac juha riba meso salata krumpir luk sat prsten kaput cipele kapa rukavice torba novac banka karta zid prozor vrata krov pod soba kuhinja kupaona".split()
NOUNS_EN = "cat car house book bike phone sun movie job school dentist pizza cake wardrobe table lamp garden dog horse plane train ship bridge river mountain lake island town village road park bench tree flower rose leaf apple pear plum cherry coffee tea milk cheese bread butter soup fish meat salad potato onion watch ring coat shoes hat gloves bag money bank ticket wall roof floor room kitchen bathroom".split()


def q(lang):
    if R.random() < 0.8:
        return pick(Q_HR if lang == "hr" else Q_EN)
    n = NOUNS_HR if lang == "hr" else NOUNS_EN
    return " ".join(pick(n) for _ in range(R.randint(1, 3)))


ARTISTS = "gibonni|gibonnija|oliver|olivera|oliver dragojevic|severina|severinu|prljavo kazaliste|azra|azru|bijelo dugme|ekv|magazin|dubioza kolektiv|hladno pivo|tbf|edo maajka|vojko v|vojka v|grse|miach|jakov jozinovic|baby lasagna|let 3|crvena jabuka|crvenu jabuku|parni valjak|zabranjeno pusenje|aca lukas|jala brat|buba corelli|rasta|tony cetinski|toni cetinski|massimo|darko rundek|jinx|elemental|daleka obala|arsen dedic|kuku lele|psihomodo pop|opca opasnost|thompson|thompsona|mejasi|lana jurcevic|nina badric|jelena rozga|rozgu|petar graso|grasu|mladen grdovic|klapa intrade|colonia|coloniju|lepa brena|lepu brenu|zdravko colic|colica|desingerica|cobi|voyage|devito|plavi orkestar|riblja corba|goran bregovic|2cellos|eminem|eminema|drake|the weeknd|coldplay|metallica|metallicu|ac dc|acdc|queen|daft punk|billie eilish|taylor swift|rammstein|nirvana|nirvanu|linkin park|imagine dragons|arctic monkeys|hans zimmer|mozart|mozarta|beethoven|beethovena|bach|bacha|vivaldi|chopin|chopina|pink floyd|led zeppelin|the beatles|beatlese|beatles|rolling stones|michael jackson|madonna|madonnu|rihanna|rihannu|adele|bruno mars|ed sheeran|kanye west|travis scott|kendrick lamar|post malone|dua lipa|lady gaga|the cure|depeche mode|radiohead|muse|gorillaz|green day|foo fighters|system of a down|slipknot|iron maiden|guns n roses|bon jovi|abba|bee gees|elvis|elvisa|frank sinatra|bob marley|2pac|tupac|snoop dogg|50 cent|jay z|david guetta|calvin harris|avicii|skrillex|deadmau5|tiesto|armin van buuren|sade|enya|enigma|ludovico einaudi|yiruma|bts|blackpink|shakira|shakiru|lana del rey|sza|hozier|sabrina carpenter|olivia rodrigo|chappell roan|bad bunny|tyler the creator|playboi carti|joji|oasis|blur|the killers|the strokes|tame impala|paramore|evanescence|korn|disturbed|sabaton|nightwish".split("|")
SONGS = "bohemian rhapsody|despacito|billie jean|smells like teen spirit|hotel california|stairway to heaven|africa|africu od tota|rim tim tagi dim|cesarica|cesaricu|tamo da putujem|ruza vjetrova|moja domovina|moju domovinu|marjane marjane|u boj u boj|jedan dan zivota|djurdjevdan|ederlezi|zagreb ima isti pozivni|plava ptica|lijepa nasa|bella ciao|blinding lights|shape of you|numb|in the end|thunderstruck|highway to hell|we will rock you|another one bites the dust|back in black|enter sandman|nothing else matters|wonderwall|creep|zombie|bad guy|levitating|uptown funk|gangnam style|baby shark|let it go|last christmas|jingle bells|fur elise|moonlight sonata|clair de lune|eye of the tiger|sweet child o mine|november rain|imagine|yesterday|hey jude|let it be|rolling in the deep|someone like you|lose yourself|without me|still dre|sandstorm|around the world|get lucky|one more time|take on me|never gonna give you up|toxic|poker face|viva la vida|fix you|yellow|the scientist|clocks|seven nation army|feel good inc|sweet dreams|tainted love|enjoy the silence|personal jesus|mizerja|ako te pitaju|gdje su moji ljudi|lipe cvatu|sve jos mirise na nju|ne mogu ti reci sta je tuga|bacila je sve niz rijeku|digni ruku|balada o pisoneru|godine|snijeg pada|crno bijeli svijet".split("|")
GENRE_HR = "techno|tehno|jazz|dzez|klasiku|klasicnu glazbu|rock|rok|metal|narodnjake|narodne|cajke|cajki|turbofolk|lofi|lo fi|hip hop|rap|repa|trap|house|haus|dubstep|drum and bass|phonk|fonk|chill glazbu|chill muziku|opustajucu glazbu|opustajucu muziku|starogradske|tamburase|klapu|klape|klapske pjesme|domacu glazbu|domace pjesme|dalmatinske pjesme|bozicne pjesme|glazbu za ucenje|muziku za ucenje|muziku za trening|glazbu za spavanje|pop|punk|reggae|rege|blues|bluz|elektronsku glazbu|osamdesete|devedesete|hitove osamdesetih|rock balade|balade|ljubavne pjesme|tuzne pjesme|zvukove kise|sum mora|bijeli sum|zvuk vatre|dance|latino|salsu|samba|filmsku glazbu|instrumentale|instrumental|karaoke|ex yu|yu rock|himnu|party glazbu|ljetne hitove|eurovizijske pjesme|epic glazbu|synthwave|vaporwave|ambijentalnu glazbu|operu|disko|disco|funk|soul|kpop|gaming glazbu".split("|")
GENRE_EN = "techno|jazz|classical music|rock|metal|lofi|lo fi|lofi beats|lofi hip hop|hip hop|rap|trap|house|house music|dubstep|drum and bass|phonk|chill music|relaxing music|study music|workout music|sleep music|pop|pop music|punk|reggae|blues|electronic music|eighties music|80s hits|90s hits|rock ballads|love songs|sad songs|rain sounds|ocean sounds|white noise|dance music|latin music|salsa|film scores|movie soundtracks|instrumental music|karaoke|party music|summer hits|christmas songs|christmas music|epic music|synthwave|vaporwave|ambient music|ambient|opera|disco|funk|soul|country|country music|folk|indie|kpop|gaming music|focus music|coffee shop jazz|meditation music|piano music|guitar music|smooth jazz|gospel|r and b|edm|trance".split("|")
VID_HR = "macke|smijesne macke|psi|kako se veze kravata|kako ispeci pizzu|svemir|dokumentarac|dokumentarac o morskim psima|vijesti|dnevnik|utakmicu|golove hajduka|golove dinama|golove modrica|crtic|crtane|pepu pig|masu i medvjeda|gluposti|vlogove|podcast|joe rogana|mrbeasta|mr beast|pewdiepie|stand up|minecraft|gta 6 trailer|trailer za dune|novi trailer|recenziju iphonea|unboxing|asmr|vjezbe za trbuh|jogu|kuhanje|tutorial za blender|tutorial za photoshop|kako popraviti slavinu|rukomet|formulu 1|f1 sazetak|borbu|ufc|boks|eurovizija|zivotinje|vlakovi|avioni|kamioni|speedrun|fail kompilaciju|smijesne videe|meme|memeove|magiju|eksperimente|timelapse|dron snimke|plitvice|lekciju iz matematike|predavanje o ai|instrukcije iz fizike|film|cijeli film|seriju".split("|")
VID_EN = "cats|funny cats|funny dogs|how to tie a tie|how to make pizza|space|a documentary|sharks|the news|football highlights|messi goals|cartoons|peppa pig|vlogs|a podcast|joe rogan|mrbeast|mr beast|pewdiepie|stand up comedy|minecraft|minecraft builds|the gta 6 trailer|dune trailer|an iphone review|unboxing|asmr|ab workouts|yoga|cooking|a blender tutorial|photoshop tutorials|how to fix a tap|basketball|formula 1|f1 highlights|ufc|boxing|eurovision|animals|trains|planes|speedruns|fail compilation|funny videos|memes|magic tricks|science experiments|timelapse|drone footage|a maths lesson|an ai lecture|physics lessons|a movie|the full movie|chess games|woodworking|lego|car reviews|travel vlogs|the olympics|movie trailers|guitar lessons|makeup tutorials|science|history documentaries".split("|")


def media(lang):
    r = R.random()
    if r < 0.4:
        return pick(ARTISTS)
    if r < 0.55:
        return pick(SONGS)
    if r < 0.7:
        return pick(GENRE_HR if lang == "hr" else GENRE_EN)
    if r < 0.93:
        return pick(VID_HR if lang == "hr" else VID_EN)
    return pick(ARTISTS) + " " + pick(SONGS)


TOPIC_HR = "nikola tesla|nikoli tesli|nikolu teslu|rimsko carstvo|rimskom carstvu|drugi svjetski rat|drugom svjetskom ratu|hrvatska|hrvatskoj|hrvatsku|zagreb|zagrebu|split|splitu|dioklecijan|dioklecijanu|svemir|svemiru|crne rupe|crnim rupama|crne rupe u svemiru|dinosauri|dinosaurima|dinosaure|albert einstein|einsteinu|einsteina|napoleon|napoleonu|kleopatra|kleopatri|kleopatru|egipat|egiptu|piramide|piramidama|kvantna fizika|kvantnoj fizici|umjetna inteligencija|umjetnoj inteligenciji|elon musk|elonu musku|ivan gundulic|ivanu gundulicu|marija juric zagorka|marko marulic|marulicu|domovinski rat|domovinskom ratu|jugoslavija|jugoslaviji|jugoslaviju|tito|titu|tita|austro ugarska|austro ugarskoj|kralj tomislav|kralju tomislavu|jadransko more|jadranskom moru|velebit|velebitu|macke|mackama|vuk|vukovima|medvjed|medvjedima|morski psi|morskim psima|gravitacija|gravitaciji|evolucija|evoluciji|mars|marsu|mjesec|mjesecu|titanic|titanicu|tesla|teslama|shakespeare|shakespeareu|leonardo da vinci|leonardu da vinciju|mona lisa|modric|luki modricu|luku modrica|vatreni|kuga|kugi|korona|vulkani|vulkanima|sumeri|sumeranima|rim|rimu|grcka|grckoj|sparta|sparti|vikinzi|vikinzima|kocka|steve jobs|steveu jobsu|bill gates|linux|linuxu|bitcoin|bitcoinu|fotosinteza|fotosintezi|dna|virusi|virusima|zvijezde|zvijezdama|platon|platonu|renesansa|renesansi|barok|baroku|picasso|picassu|gradska knjiznica|plitvicka jezera|plitvickim jezerima|pcele|pcelama|hitler|hitleru|staljin|staljinu".split("|")
TOPIC_EN = "nikola tesla|the roman empire|world war two|the second world war|croatia|zagreb|space|black holes|dinosaurs|albert einstein|napoleon|cleopatra|ancient egypt|the pyramids|quantum physics|quantum mechanics|artificial intelligence|elon musk|the french revolution|yugoslavia|cats|wolves|bears|sharks|gravity|evolution|mars|the moon|the titanic|shakespeare|leonardo da vinci|the mona lisa|luka modric|the black death|volcanoes|greece|sparta|the vikings|steve jobs|bill gates|linux|bitcoin|photosynthesis|dna|viruses|stars|plato|the renaissance|picasso|bees|abraham lincoln|winston churchill|the cold war|penguins|the great wall of china|marie curie|isaac newton|mount everest|coffee|chocolate|chess|the beatles|queen elizabeth|the solar system|jupiter|the periodic table|electricity|the internet|alan turing|ada lovelace|moby dick|greek mythology|zeus|the aztecs|the amazon rainforest|octopuses|whales|the human brain|philosophy|economics|jazz|the eiffel tower|new zealand|canada|the sun|pi|prime numbers".split("|")

# ---------- things to do and to remember ----------
TASK_HR = """nazovem mamu|nazovem tatu|nazovem baku|zovem doktora|nazovem zubara|nazovem servis|kupim kruh|kupim mlijeko|kupim kruh i mlijeko|kupim poklon|kupim karte|odem u ducan|odem u trgovinu|odem po djecu|pokupim djecu|pokupim paket|pokupim cistacicu|izbacim smece|iznesem smece|bacim smece|nahranim psa|nahranim macku|prosetam psa|popijem lijek|popijem tabletu|uzmem lijek|uzmem vitamine|popijem vodu|ustanem|se protegnem|odmorim oci|napravim pauzu|ugasim pecnicu|ugasim peć|izvadim kolac iz pecnice|izvadim rublje|objesim ves|stavim ves|zalijem cvijece|zalijem biljke|platim racune|platim struju|platim rezije|posaljem mail|posaljem poruku|odgovorim na mail|posaljem izvjestaj|napisem zadacu|napravim zadacu|naucim povijest|ucim za ispit|vratim knjigu|vratim film|idem na trening|idem kod zubara|idem na sastanak|idem spavati|idem van|krenem|krenem na bus|krenem na posao|provjerim rucak|okrenem meso|napunim mobitel|napunim auto|promijenim gume|registriram auto|cestitam ani|cestitam rodendan|zovem ivana|se javim sefu|se javim marku|isprintam dokumente|rezerviram stol|kupim voce|spremim sobu|ocistim kupaonu|usisam|operem auto|operem sude|naspavam se|meditiram|vjezbam|pogledam utakmicu|gledam seriju|snimim emisiju|uplatim lutriju|maknem auto|platim parking|ponesem kisobran|ponesem jaknu|uzmem kljuceve|zakljucam vrata|zatvorim prozor""".split("|")
TASKN_HR = "na sastanak|na zubara|na rodendan|na lijek|na lijekove|na mamin rodendan|na trening|na rucak|na smece|na kruh|na racune|na utakmicu|na kolac u pecnici|na poziv|na let|na pregled|na zadacu|na ispit|na dentista|na psa|na paket|na vodu|na pauzu|na sastanak s timom|za sastanak|za zubara|za rodendan|za lijek|za trening|za kruh|za smece|za racune|za utakmicu|za ispit|za let|za parking|za tatin rodendan|za zadacu|za poziv s klijentom|za vitamine|o sastanku|o rodendanu|da je sastanak|da je rodendan|na godisnjicu|na termin kod frizera|na frizera|na vjezbanje|na roditeljski".split("|")
INF_HR = "nazvati mamu|nazvat tatu|kupiti kruh|kupit mlijeko|izbaciti smece|izbacit smece|nahraniti psa|popiti lijek|popit tabletu|platiti racune|platit struju|poslati mail|poslat izvjestaj|napisati zadacu|napravit zadacu|uciti za ispit|ucit povijest|vratiti knjigu|otici u ducan|otic po djecu|ici kod zubara|ic na trening|zvati doktora|zvat servis|zaliti cvijece|zalit biljke|izvaditi rublje|ugasiti pecnicu|ugasit pecnicu|napuniti mobitel|uzeti kljuceve|uzet vitamine|javiti se sefu|javit se marku|cestitati ani|cestitat rodendan|isprintati dokumente|rezervirati stol|spremiti sobu|oprati sude|oprat auto|promijeniti gume|registrirati auto|platiti parking|ponijeti kisobran".split("|")
TASK_EN = """call mom|call dad|call my mother|call the dentist|call the doctor|call grandma|call john|ring the bank|buy bread|buy milk|buy bread and milk|buy a gift|buy tickets|go to the store|pick up the kids|pick up the package|pick up the dry cleaning|take the trash out|take out the garbage|take the bins out|feed the dog|feed the cat|walk the dog|take my medicine|take my pills|take a pill|take my vitamins|drink water|stand up|stretch|rest my eyes|take a break|turn off the oven|check the oven|take the cake out of the oven|take the laundry out|do the laundry|hang the laundry|water the plants|water the flowers|pay the bills|pay the rent|pay the electricity bill|send the email|send a message to anna|reply to the email|send the report|do my homework|finish the essay|study for the exam|study history|return the book|go to the gym|go to the dentist|go to the meeting|go to bed|go to sleep|leave|leave for work|leave for the bus|check on lunch|flip the steaks|charge my phone|charge the car|change the tyres|renew my passport|wish anna a happy birthday|congratulate mark|text my boss|email the client|print the documents|book a table|book the flights|clean my room|clean the bathroom|vacuum|wash the car|do the dishes|meditate|work out|watch the game|record the show|move the car|pay for parking|take an umbrella|bring a jacket|take the keys|lock the door|close the window|cancel my subscription|back up my files|order food|get a haircut|sign the contract|buy flowers""".split("|")
TASKN_EN = "the meeting|my meeting|the dentist|the dentist appointment|my appointment|the birthday|moms birthday|my medicine|my pills|the workout|lunch|the trash|the bread|the bills|the game|the cake in the oven|the call|the conference call|the flight|my flight|the exam|my homework|the dog|the package|water|the break|the team meeting|the rent|parking|dads birthday|the client call|vitamins|our anniversary|the haircut|the laundry|the interview|the party|the concert|dinner with anna|the parent meeting|the deadline|the report|the washing machine|the car service".split("|")
NOTE_HR = """kupiti mlijeko|kupiti kruh|kupit jaja i brasno|kruh mlijeko jaja|mlijeko i jaja|nazvati banku|nazvat majstora|broj od ivana je 0915551234|sifra za wifi je macka123|sastanak u petak u 10|ideja za projekt|da trebam nazvati banku|da sam parkirao na trecem katu|auto je na nivou minus dva|zubar u utorak u 9|poslati racun|vratiti knjigu u knjiznicu|ana slavi rodendan 5 svibnja|ideja za poklon knjiga|naziv filma je interstellar|pogledat film dune|recept od bake|kilometraza 120000|broj lokera 42|let ou 412 u 7 i 20|gume 205 55 16|povrat robe do petka|da kupim zarulju|da marko duguje 20 eura|marko mi duguje 50 eura|platit racun za vodu|stan 3 kat 2|promijeniti ulje u rujnu|trebam 2 metra kabela|napraviti backup|ispraviti gresku u kodu|narudzba 55812|dimenzije stola 120 puta 60|danas sam trcao 5 kilometara|tezina 82 kile|procitati knjigu|hrana za macku|lozinka za netflix|jakna je na cistacici|sjajna ideja za igru|vidi s mamom za vikend""".split("|")
NOTE_EN = """buy milk|buy bread|get eggs and flour|bread milk eggs|milk and eggs|call the bank|call the plumber|johns number is 5551234|the wifi password is cat123|meeting on friday at 10|project idea|i need to call the bank|i parked on the third floor|the car is on level two|dentist on tuesday at 9|send the invoice|return the book to the library|annas birthday is may 5th|gift idea a book|the movie is called interstellar|watch dune|grandmas recipe|mileage 120000|locker number 42|flight ba 412 at 7 20|return the shoes by friday|buy a light bulb|mark owes me 20 dollars|pay the water bill|change the oil in september|i need two meters of cable|make a backup|fix the bug in the code|order 55812|table size 120 by 60|i ran 5 kilometers today|weight 82 kilos|read the book|cat food|netflix password|the jacket is at the cleaners|great idea for a game|ask mom about the weekend|the code is 4821|pick up the parcel|finish the slides|email sarah back""".split("|")
BUY_HR = "kruh|mlijeko|jaja|sir|maslac|jabuke|banane|kava|kavu|caj|secer|brasno|sol|rizu|tjesteninu|piletinu|salamu|jogurt|sok|vodu|pivo|vino|toalet papir|wc papir|deterdzent|sampon|pastu za zube|hranu za psa|krumpir|luk|rajcice|salatu|mlijeko i kruh|jaja i slaninu|kruh mlijeko i jaja|cokoladu|sladoled|ulje|limun|narance|baterije|vrecice za smece".split("|")
BUY_EN = "bread|milk|eggs|cheese|butter|apples|bananas|coffee|tea|sugar|flour|salt|rice|pasta|chicken|ham|yogurt|juice|water|beer|wine|toilet paper|detergent|shampoo|toothpaste|dog food|potatoes|onions|tomatoes|salad|milk and bread|eggs and bacon|bread milk and eggs|chocolate|ice cream|oil|lemons|oranges|batteries|trash bags|cereal|olive oil|garlic".split("|")
X_HR = "pizza|pizzu|burger|kebab|kebap|sushi|cevape|salata|salatu|kava|kavu|caj|pivo|vino|cola|colu|sok|vodu|film|seriju|knjiga|knjigu|igru|minecraft|fortnite|gta|more|planina|planinu|zagreb|split|rim|pariz|crno|bijelo|crveno|plavo|crvena|plava|macka|pas|macku|psa|android|iphone|samsung|bmw|audi|mercedes|golf|auto|vlak|avion|bus|kino|kazaliste|teretanu|trcanje|bazen|spavanje|ucenje|matematika|fizika|povijest|engleski|njemacki|lijevo|desno|danas|sutra|ljeto|zima|rock|jazz|messi|ronaldo|hajduk|dinamo|cokolada|vanilija|jagoda|palacinke|kolac|sladoled|traperice|haljinu|haljina|kosulju|majicu|tenisice|cizme|ps5|xbox|laptop|tablet|juhu|tjesteninu|piletina|riba|ribu|rizu|krumpir|burek sa sirom|burek s mesom|kupiti|najam|zvati|pisati|ici|ostati|ustati|spavati".split("|")
X_EN = "pizza|burgers|a burger|sushi|tacos|a salad|salad|coffee|tea|beer|wine|coke|pepsi|juice|water|a movie|a show|a book|a game|minecraft|fortnite|the beach|the mountains|rome|paris|london|berlin|black|white|red|blue|a cat|a dog|cats|dogs|android|iphone|samsung|a bmw|an audi|the car|the train|the bus|a plane|the cinema|the theater|the gym|running|swimming|sleep|study|maths|physics|french|spanish|left|right|today|tomorrow|summer|winter|rock|jazz|messi|ronaldo|chocolate|vanilla|strawberry|pancakes|waffles|cake|ice cream|jeans|a dress|the shirt|sneakers|boots|ps5|xbox|a laptop|a tablet|soup|pasta|chicken|fish|rice|potatoes|buy|rent|call|text|go|stay|get up|work|play|mac|windows|linux|the red one|the blue one|the first one|the second one|marvel|dc|star wars|star trek".split("|")
