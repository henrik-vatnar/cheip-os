#!/usr/bin/env python3
"""Builds the Cheip OS site in English and Italian from one source.

    python3 tools/site_build.py

Writes site/index.html, site/install.html, site/it/index.html and
site/it/install.html. Every sentence is written once in both languages, so a
page is never half translated. The installer's long instructions come from
site/src/install-body.en.html, translated with site/src/it.json: any text
missing from it stops the build with the list.
"""
import html
import json
import os
import re
import sys
from html.parser import HTMLParser

# the version phones get over the air (the STABLE file)
STABLE_VER = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "STABLE")).read().strip()

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "site")
SRC = os.path.join(ROOT, "src")
DEVICES = json.load(open(os.path.join(ROOT, "devices.json")))["devices"]


# Ports are listed by themselves, nobody edits devices.json for them: every
# devices/<codename>/ folder on main and every open pull request labelled
# "device" shows up as "In progress" until site/devices.json lists it as
# ready. Pull request files are someone else's text: only short, cleaned
# strings are taken from them, and nothing of theirs is run.
FEATURES = {
    "display": ("Display", "Schermo"), "touch": ("Touch", "Touch"), "wifi": ("Wi-Fi", "Wi-Fi"),
    "bluetooth": ("Bluetooth", "Bluetooth"), "audio": ("Sound", "Audio"), "audio-speaker": ("Speaker", "Altoparlante"),
    "charging": ("Charging", "Ricarica"), "battery": ("Battery level", "Livello batteria"), "gpu": ("GPU graphics", "Grafica GPU"),
    "gpu-ui": ("GPU interface", "Interfaccia su GPU"), "rotation": ("Rotation", "Rotazione"), "usb": ("USB", "USB"),
    "vibration": ("Vibration", "Vibrazione"), "modem": ("Calls, SMS and data", "Chiamate, SMS e dati"),
    "camera": ("Camera", "Fotocamera"), "suspend": ("Deep sleep", "Sospensione profonda"),
    "ambient-light": ("Light sensor", "Sensore di luce"), "proximity": ("Proximity sensor", "Sensore di prossimità"),
    "compass": ("Compass", "Bussola"), "backlight": ("Backlight", "Retroilluminazione"), "keyboard": ("Keyboard", "Tastiera"),
    "video-decode": ("Video decoding", "Decodifica video"), "usb-networking": ("USB networking", "Rete via USB"), "sensors": ("Sensors", "Sensori"),
    "storage": ("Storage", "Memoria"), "microsd": ("microSD", "microSD"), "emmc": ("Internal storage", "Memoria interna"), "gps": ("GPS", "GPS"), "nfc": ("NFC", "NFC"),
}


def _hw(info):
    """works and missing of a device.json: feature ids, cleaned"""
    def f(k):
        v = info.get(k) if isinstance(info, dict) else None
        return [x for x in (_clean(i, 30) for i in v[:40]) if x] if isinstance(v, list) else []
    return {"works": f("works"), "missing": f("missing")}


def _hw_text(ids, lang):
    return ", ".join(FEATURES[i][lang == "it"] if i in FEATURES else i.replace("-", " ") for i in ids)


def _hw_fill(d):
    """the installer shows works and missing as text: from the feature lists when the device has none written"""
    hw = d.get("hw") or {}
    if not d.get("works") and hw.get("works"):
        d["works"] = {"en": _hw_text(hw["works"], "en"), "it": _hw_text(hw["works"], "it")}
    if not d.get("missing") and hw.get("missing"):
        d["missing"] = {"en": _hw_text(hw["missing"], "en"), "it": _hw_text(hw["missing"], "it")}
    return d


def _steps(code):
    """devices/<code>/install.json as the installer shows it: per language, the
    ways to install with what you need, the steps and the way back. Text only"""
    try:
        j = json.load(open(os.path.join(ROOT, "..", "devices", code, "install.json")))
    except (OSError, ValueError):
        return None
    def tx(v, lang, n=900):
        if isinstance(v, dict):
            v = v.get(lang) or v.get("en")
        return re.sub(r"[<>]", "", v)[:n].strip() if isinstance(v, str) else ""
    def lst(v, lang):
        if isinstance(v, dict):
            v = v.get(lang) or v.get("en")
        return [tx(x, lang, 300) for x in v[:12] if tx(x, lang, 300)] if isinstance(v, list) else []
    out = {}
    for lang in ("en", "it"):
        ways = []
        ms = j.get("methods") if isinstance(j.get("methods"), dict) else None
        if ms:
            for m in list(ms.values())[:4]:
                if not isinstance(m, dict):
                    continue
                steps = [{"t": tx(x.get("title"), lang, 120), "b": tx(x.get("body"), lang)} for x in (m.get("steps") or [])[:12] if isinstance(x, dict)]
                ways.append({"name": tx(m.get("name"), lang, 120), "sum": tx(m.get("summary"), lang, 400), "need": lst(m.get("requirements"), lang),
                             "steps": [x for x in steps if x["t"] or x["b"]], "back": tx(m.get("revert"), lang, 400)})
        elif isinstance(j.get("before"), list) or isinstance(j.get("after"), list):
            # the first, short form: before, one command, after
            steps = [{"t": "", "b": x} for x in lst(j.get("before"), lang)]
            if tx(j.get("deploy"), lang):
                steps.append({"t": "", "b": "`" + tx(j.get("deploy"), lang, 300) + "`"})
            steps += [{"t": "", "b": "`" + x + "`" if x.startswith("sudo ") else x} for x in lst(j.get("after"), lang)]
            ways.append({"name": "", "sum": "", "need": [], "steps": steps, "back": ""})
        out[lang] = [w for w in ways if w["steps"]]
    return out if out["en"] else None


CODE = re.compile(r"[a-z0-9][a-z0-9._-]{0,60}")


def _clean(v, n=60):
    return re.sub(r"[^\w ()./+'-]", "", str(v), flags=re.ASCII)[:n].strip() if isinstance(v, str) else ""


def _port(code, info):
    name = _clean(info.get("name")).split(" (")[0] or code
    maker = name.split()[0] if " " in name else ""
    m = info.get("match") if isinstance(info.get("match"), dict) else {}
    match = {k: [_clean(x, 30) for x in (m.get(k) or [])[:8] if _clean(x, 30)] for k in ("usb", "fastboot")}
    match["fastboot"] = match["fastboot"] or [code]
    return {"id": code, "folder": code, "name": name, "maker": maker, "status": "progress",
            "install": None, "match": match, "works": None, "missing": None}


def _gh(path):
    import urllib.request
    req = urllib.request.Request("https://api.github.com/repos/cheipstudio-cmyk/cheip-os/" + path,
                                 headers={"Accept": "application/vnd.github+json", "User-Agent": "cheip-site"})
    if os.environ.get("GITHUB_TOKEN"):
        req.add_header("Authorization", "Bearer " + os.environ["GITHUB_TOKEN"])
    return json.load(urllib.request.urlopen(req, timeout=20))


def ports_in_progress():
    known = {d.get("folder") or d["id"] for d in DEVICES}
    found = {}
    top = os.path.join(ROOT, "..", "devices")
    for code in sorted(os.listdir(top)):
        f = os.path.join(top, code, "device.json")
        if CODE.fullmatch(code) and os.path.isfile(f):
            try:
                found[code] = json.load(open(f))
            except ValueError:
                pass
    # merged into Cheip OS: "Testing" until the owner marks it ready
    for d in DEVICES:
        if d.get("folder") in found and d["status"] != "ready":
            d["maintainer"] = _clean(found[d["folder"]].get("maintainer"), 40)
            d["status"] = "testing"
        if d.get("folder") in found:
            # a phone sharing a port's folder (Lumia 830, 640, 640 XL on the
            # 735's) has its own feature lists when they differ: the 830's
            # badge copied the 735's and said Wi-Fi and sound work (10/12)
            d["hw"] = _hw(d["hw_own"]) if d.get("hw_own") else _hw(found[d["folder"]])
            _hw_fill(d)
            d["steps"] = _steps(d["folder"])
    # one-click images in the pre-release "ports"
    try:
        imgs = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "port_images.json")))
    except (OSError, ValueError):
        imgs = {}
    def img(code):
        v = imgs.get(code)
        if not isinstance(v, str) or not re.fullmatch(r"[0-9.]{1,12}", v):
            return None
        u = "https://github.com/cheipstudio-cmyk/cheip-os/releases/download/ports/"
        # what goes where, from the device's install.json ("flash" list)
        plan = None
        try:
            j = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "devices", code, "install.json")))
            m = (j.get("methods") or {}).get("fastboot") if isinstance(j.get("methods"), dict) else j
            fl = []
            for f in (m or {}).get("flash") or []:
                part = _clean(f.get("partition"), 30)
                if not part or not re.fullmatch(r"[a-zA-Z0-9_]+", part):
                    continue
                if isinstance(f.get("zero"), int) and 0 < f["zero"] <= 1 << 20:
                    fl.append({"partition": part, "zero": f["zero"]})
                elif f.get("file") == "boot.img":
                    fl.append({"partition": part, "file": "boot"})
                elif isinstance(f.get("file"), str) and f["file"].endswith(".img"):
                    fl.append({"partition": part, "file": "image"})
            if fl:
                act = m.get("active")
                plan = {"flash": fl, "active": act if act in ("a", "b") else None, "then": "boot" if m.get("then") == "boot" else "reboot"}
        except (OSError, ValueError, AttributeError):
            plan = None
        return {"ver": v, "plan": plan, "files": [[code + "-boot.img", u + code + "-boot.img"], [code + ".img.xz", u + code + ".img.xz"], [code + ".sha256", u + code + ".sha256"]]}
    for d in DEVICES:
        if d.get("folder") in found:
            d["img"] = img(d["folder"])
            # a one-click image in the installer: ready for everyone
            if d["img"] and d["img"].get("plan"):
                d["status"] = "ready"
    prs = {}
    out = [_hw_fill(_port(c, i) | {"maintainer": _clean(i.get("maintainer"), 40), "status": "ready" if (img(c) or {}).get("plan") else "testing", "hw": _hw(i), "steps": _steps(c), "img": img(c)}) for c, i in found.items() if c not in known]

    # the Telegram bot reads this list from the site: devices, merged ports,
    # what works on each (feature names from its device.json)
    def feats(code, k, d=None):
        v = ((d or {}).get("hw_own") or found.get(code, {})).get(k)
        return [_clean(x, 30) for x in v[:40] if _clean(x, 30)] if isinstance(v, list) else []
    bot = [{k: d.get(k) for k in ("id", "name", "maker", "status", "maintainer", "folder")}
           | {"works": feats(d.get("folder"), "works", d), "missing": feats(d.get("folder"), "missing", d)} for d in DEVICES + out]
    json.dump({"devices": bot}, open(os.path.join(ROOT, "ports.json"), "w"), ensure_ascii=False, indent=1)
    try:
        for pr in _gh("pulls?state=open&per_page=100"):
            if not any(l["name"] == "device" for l in pr["labels"]):
                continue
            files = [f["filename"] for f in _gh(f"pulls/{pr['number']}/files?per_page=100")]
            codes = {f.split("/")[1] for f in files if f.startswith("devices/") and f.count("/") >= 2}
            for code in codes:
                if CODE.fullmatch(code) and code not in found and code not in prs:
                    info = {}
                    try:
                        import base64
                        c = _gh(f"contents/devices/{code}/device.json?ref={pr['head']['sha']}")
                        if c.get("size", 0) < 20000:
                            info = json.loads(base64.b64decode(c["content"]))
                    except Exception:
                        pass
                    prs[code] = info if isinstance(info, dict) else {}
    except Exception as e:
        print("open pull requests not read:", e, file=sys.stderr)
    return out + [_hw_fill(_port(c, i) | {"maintainer": _clean(i.get("maintainer"), 40), "hw": _hw(i)}) for c, i in prs.items() if c not in known]


DEVICES += ports_in_progress()
IT = json.load(open(os.path.join(SRC, "it.json")))
GH = "https://github.com/cheipstudio-cmyk/cheip-os"
# the bot's Cloudflare worker, which serves the port images with CORS ("" = downloads only)
PORTS_DL = "https://cheipbot.cheipstudio.workers.dev/ports/"
TG = "https://t.me/cheipos"

STAR = ("<svg viewBox='0 0 100 100' aria-hidden='true'><path fill='#9fe0cf' d='"
        + re.search(r'cookie: "([^"]+)"', open(os.path.join(ROOT, "..", "shell", "ui", "shapes.slint")).read()).group(1)
        + "'/></svg>")

STATUS = {
    "ready": ("Ready", "Pronto"),
    "preview": ("Preview", "Anteprima"),
    "progress": ("In progress", "In corso"),
    "testing": ("Testing", "In test"),
    "next": ("Next", "Il prossimo"),
    "planned": ("Planned", "In programma"),
}


class Page:
    def __init__(self, lang):
        self.lang = lang
        self.up = "../" if lang == "it" else ""

    def t(self, en, it):
        return it if self.lang == "it" else en

    def other(self, name):
        # the same page in the other language
        return ("../" + name) if self.lang == "it" else ("it/" + name)


WORKS = [
    (("Screen and home", "Schermo e home"), [
        ("Home screen with widgets, folders and a big clock", "Home con widget, cartelle e un orologio grande"),
        ("Portrait and landscape, with auto-rotate", "Verticale e orizzontale, con rotazione automatica"),
        ("Every app laid out for a turned phone and for tablets", "Ogni app impaginata per il telefono girato e per i tablet"),
        ("Eleven wallpapers, four icon styles, five icon shapes", "Undici sfondi, quattro stili di icone, cinque forme"),
        ("Light and dark theme, Night Light, adaptive brightness", "Tema chiaro e scuro, luce notturna, luminosità adattiva"),
        ("Gestures or three buttons", "Gesture o tre tasti"),
        ("Smooth graphics on the GPU", "Grafica fluida sulla GPU"),
        ("Screenshots", "Screenshot"),
    ]),
    (("System", "Sistema"), [
        ("Quick settings and notifications", "Impostazioni rapide e notifiche"),
        ("Lock screen with PIN or pattern and two shortcuts", "Schermata di blocco con PIN o sequenza e due scorciatoie"),
        ("App switcher with the memory each app uses", "Multitasking con la memoria usata da ogni app"),
        ("Do Not Disturb, airplane mode, silent and vibrate", "Non disturbare, modalità aereo, silenzioso e vibrazione"),
        ("Detox: one big clock and only the apps you choose", "Detox: un orologio grande e solo le app che scegli"),
        ("Keyboard with copy, paste and a clipboard", "Tastiera con copia, incolla e appunti"),
        ("Battery page, RAM and compressed swap", "Pagina batteria, RAM e swap compresso"),
        ("Updates over the air, signed", "Aggiornamenti via rete, firmati"),
    ]),
    (("Apps", "App"), [
        ("Store with Android and Linux apps", "Store con app Android e Linux"),
        ("Web browser with tabs, light YouTube", "Browser web con schede, YouTube leggero"),
        ("Novagram: Telegram with calls, voice messages, reactions", "Novagram: Telegram con chiamate, vocali, reazioni"),
        ("Maps: search, places nearby, walking and driving directions", "Mappe: ricerca, posti vicini, percorsi a piedi e in auto"),
        ("Code: editor, error checks, assistant and terminal (0.6.37)", "Code: editor, controllo errori, assistente e terminale (0.6.37)"),
        ("Mail: Gmail, iCloud, Libero, any IMAP mailbox", "Mail: Gmail, iCloud, Libero, ogni casella IMAP"),
        ("Files: photos, videos, PDF and Word documents", "File: foto, video, PDF e documenti Word"),
        ("Music, Radio and Podcasts", "Musica, Radio e Podcast"),
        ("Clock: alarms, timer, stopwatch, world clock", "Orologio: sveglie, timer, cronometro, fusi orari"),
        ("Calendar, Notes, Calculator, Weather", "Calendario, Note, Calcolatrice, Meteo"),
        ("Games: Sudoku, 2048, Mines", "Giochi: Sudoku, 2048, Campo minato"),
    ]),
]
SOON = [
    ("Calls", "Chiamate"), ("SMS", "SMS"), ("Mobile data", "Dati mobili"), ("GPS", "GPS"),
    ("Camera", "Fotocamera"), ("NFC", "NFC"), ("Deep sleep", "Sospensione profonda"),
]
LAND = [("tab-hero", "Tablet, with the big widget", "Tablet, col widget grande"), ("out-l-home", "Home", "Home"), ("out-l-clock", "Clock", "Orologio"), ("out-l-music", "Music", "Musica"), ("out-l-kbd", "Keyboard", "Tastiera")]


def works_html(p):
    t = p.t
    groups = "".join(
        f'<div><h3>{t(*g)}</h3><ul>' + "".join(f"<li>{t(*i)}</li>" for i in items) + "</ul></div>"
        for g, items in WORKS)
    land = "".join(f'<figure><img src="{p.up}img/r/{f}.webp" alt="{t(en, it)}" loading="lazy" width="1400" height="800"><figcaption>{t(en, it)}</figcaption></figure>' for f, en, it in LAND)
    return f"""
<section class="side dark" id="landscape">
  <div class="wrap">
    <h2>{t('Turn it sideways.', 'Giralo.')}</h2>
    <p class="lede">{t('The home, the shade and every app have a landscape layout. The same layouts run on tablets.', 'La home, la tendina e ogni app hanno un layout orizzontale. Gli stessi layout girano sui tablet.')}</p>
  </div>
  <div class="strip land">
      {land}
  </div>
</section>

<section class="works" id="works">
  <div class="wrap">
    <h2>{t('On every device.', 'Su ogni dispositivo.')}</h2>
    <p class="lede">{t('The system and the apps are the same everywhere. What works of the hardware is in the device list: tap a device.', 'Il sistema e le app sono uguali ovunque. Cosa funziona dell’hardware è nella lista dei dispositivi: tocca un dispositivo.')}</p>
    <div class="wgrid">{groups}</div>
  </div>
</section>

<section class="works" id="security">
  <div class="wrap">
    <h2>{t('Security, said plainly.', 'Sicurezza, detta com’è.')}</h2>
    <p class="lede">{t('Old phones were not built for another system. Here is what is protected and what is not.', 'I telefoni vecchi non sono nati per un altro sistema. Ecco cosa è protetto e cosa no.')}</p>
    <div class="wgrid"><div><h3>{t('Protected', 'Protetto')}</h3><ul><li>{t('Signed updates, checked before they install', 'Aggiornamenti firmati, controllati prima di installarli')}</li><li>{t('Screen lock with a PIN or a pattern', 'Blocco schermo con PIN o sequenza')}</li><li>{t('Debug access only over the USB cable', 'Accesso di debug solo via cavo USB')}</li><li>{t('No account, no ads, no tracking', 'Niente account, pubblicità o tracciamento')}</li></ul></div><div><h3>{t('New in 0.6.35', 'Nuovo nella 0.6.35')}</h3><ul><li>{t('The interface and the apps run as a normal user, not as root', 'Interfaccia e app girano come utente normale, non come root')}</li><li>{t('Saved passwords encrypted behind your PIN', 'Password salvate cifrate dietro il tuo PIN')}</li><li>{t('Every Store app in its own private folder', 'Ogni app dello Store nella sua cartella privata')}</li><li>{t('Camera, microphone and network switches per app', 'Interruttori di fotocamera, microfono e rete per ogni app')}</li></ul></div><div><h3>{t('Not there yet', 'Non ancora')}</h3><ul><li>{t('Full disk encryption (being worked on)', 'Cifratura completa del disco (in lavorazione)')}</li><li>{t('A separate user for every app (being worked on)', 'Un utente separato per ogni app (in lavorazione)')}</li><li>{t('Keys in a security chip and verified boot: closed on these old chips', 'Chiavi in un chip di sicurezza e avvio verificato: chiusi su questi chip vecchi')}</li><li><a href="https://github.com/cheipstudio-cmyk/cheip-os/blob/main/SECURITY.md">{t('Read the details', 'Leggi i dettagli')}</a></li></ul></div></div>
  </div>
</section>
"""


def head(p, title, desc, extra_css=""):
    canon = "https://cheipstudio-cmyk.github.io/cheip-os/" + ("it/" if p.lang == "it" else "")
    return f"""<!DOCTYPE html>
<html lang="{p.lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{html.escape(title)}</title>
<meta name="description" content="{html.escape(desc)}">
<meta name="theme-color" content="#062126">
<link rel="icon" href="{p.up}favicon.svg" type="image/svg+xml">
<link rel="apple-touch-icon" href="{p.up}apple-touch-icon.png">
<link rel="canonical" href="{canon}">
<link rel="alternate" hreflang="en" href="https://cheipstudio-cmyk.github.io/cheip-os/">
<link rel="alternate" hreflang="it" href="https://cheipstudio-cmyk.github.io/cheip-os/it/">
<meta property="og:type" content="website">
<meta property="og:title" content="{html.escape(title)}">
<meta property="og:description" content="{html.escape(desc)}">
<meta property="og:image" content="https://cheipstudio-cmyk.github.io/cheip-os/og.jpg">
<meta name="twitter:card" content="summary_large_image">
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Google+Sans+Flex:opsz,wght,ROND@6..144,300..800,0..100&display=swap" rel="stylesheet">
{extra_css}<link rel="stylesheet" href="{p.up}style.css">
</head>
<body>
"""


DONATE = "https://buymeacoffee.com/M12oPyJwty"
HEART = '<svg class="heart" viewBox="0 0 24 24" width="16" height="16" aria-hidden="true"><path fill="currentColor" d="M12 21s-7.5-4.6-9.6-9.2C.9 8.4 3 4.5 6.7 4.5c2.1 0 3.6 1.1 4.3 2.5h2c.7-1.4 2.2-2.5 4.3-2.5 3.7 0 5.8 3.9 4.3 7.3C19.5 16.4 12 21 12 21z"/></svg>'


def header(p, light=False, here="index.html"):
    lang_label = "English" if p.lang == "it" else "Italiano"
    return f"""<header class="top{' light' if light else ''}"><div class="wrap">
  <a class="brand" href="{p.up}{'it/' if p.lang == 'it' else ''}index.html">{STAR}Cheip OS</a>
  <nav>
    <a class="opt" href="{'index.html' if here != 'index.html' else ''}#devices">{p.t('Devices', 'Dispositivi')}</a>
    <a class="nar" href="install.html">{p.t('Install', 'Installa')}</a>
    <a class="opt" href="{'index.html' if here != 'index.html' else ''}#build">{p.t('Build with us', 'Partecipa')}</a>
    <a class="opt" href="{GH}">GitHub</a>
    <a class="opt" href="{TG}">Telegram</a>
    <a class="donate" href="{DONATE}">{HEART}{p.t('Donate', 'Dona')}</a>
    <a class="lang" href="{p.other(here)}" hreflang="{'en' if p.lang == 'it' else 'it'}" onclick="try{{localStorage.setItem('cheip-lang','{'en' if p.lang == 'it' else 'it'}')}}catch(e){{}}">{lang_label}</a>
  </nav>
</div></header>
"""


def footer(p):
    return f"""<footer><div class="wrap">
  <p>{p.t('Made by', 'Fatto da')} <a href="https://cheipstudio.org">Cheip Studio</a>. <a href="{GH}">{p.t('Source on GitHub', 'Codice su GitHub')}</a>, GPL-3.0-or-later. <a href="{TG}">{p.t('Telegram group', 'Gruppo Telegram')}</a>. <a href="mailto:cheipstudio@gmail.com">cheipstudio@gmail.com</a>. <a class="fdonate" href="{DONATE}">{p.t('Donate', 'Dona')}</a></p>
  <p>{p.t('Not affiliated with any phone maker; device names are trademarks of their owners. Experimental software, use it at your own risk.', 'Non affiliato a nessun produttore; i nomi dei dispositivi sono marchi dei rispettivi proprietari. Software sperimentale, usalo a tuo rischio.')}</p>
</div></footer>
"""


LANG_REDIRECT = """<script>
// first visit from an Italian browser: the Italian page
try {
  const pick = localStorage.getItem("cheip-lang");
  if (!pick && (navigator.language || "").toLowerCase().startsWith("it")) location.replace("it/" + location.pathname.split("/").pop() + location.hash);
} catch (e) {}
</script>
"""


def _pct(d):
    """how far a port is: working features over all the ones its maintainer lists"""
    hw = d.get("hw") or {}
    w, m = len(hw.get("works", [])), len(hw.get("missing", []))
    return round(100 * w / (w + m)) if w + m else None

# ready first, then the ports that work best: the most of their list working on top
_RANK = {"ready": 0, "testing": 1, "progress": 2}
DEVICES.sort(key=lambda d: (_RANK.get(d.get("status"), 3), -(_pct(d) or 0), d.get("name", "").lower()))


def maint_link(m):
    """a maintainer is a GitHub user: a link to their profile"""
    m = m or ""
    if re.fullmatch(r"[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})", m):
        return f'<a href="https://github.com/{m}" rel="noopener">@{html.escape(m)}</a>'
    return html.escape(m)


def device_list(p):
    t = p.t
    rows = []
    for d in DEVICES:
        st, hw, pct = d["status"], d.get("hw") or {}, _pct(d)
        chips = lambda ids, c: "".join(f'<li class="{c}">{html.escape(FEATURES[i][p.lang == "it"] if i in FEATURES else i.replace("-", " "))}</li>' for i in ids)
        bar = f'<span class="pbar" title="{pct}%"><i style="width:{pct}%"></i></span><span class="pc">{pct}%</span>' if pct is not None else ""
        by = (f'<p class="by">{t("Ported and maintained by", "Portato e mantenuto da")} {maint_link(d["maintainer"])}</p>' if d.get("maintainer") and d["maintainer"] != "cheipstudio-cmyk" else
              f'<p class="by">{t("Official: made and guaranteed by Cheip Studio", "Ufficiale: fatto e garantito da Cheip Studio")}</p>' if d.get("maintainer") or d["id"] == "lumia-735" else "")
        body = ((f'<p class="lbl">{t("Works", "Funziona")}</p><ul class="fx">{chips(hw["works"], "ok")}</ul>' if hw.get("works") else "")
                + (f'<p class="lbl">{t("Not yet", "Non ancora")}</p><ul class="fx">{chips(hw["missing"], "no")}</ul>' if hw.get("missing") else "")
                or f'<p class="by">{t("The list arrives with the port.", "La lista arriva col port.")}</p>')
        go = (f'<a class="btn ink" href="install.html#{html.escape(d["id"])}">{t("Install", "Installa")}</a>' if st == "ready"
              else f'<a class="btn ghost" style="color:var(--ink);box-shadow:inset 0 0 0 1.5px var(--line)" href="install.html#{html.escape(d["id"])}">{t("Details", "Dettagli")}</a>')
        rows.append(f'<li><details><summary><span class="n">{html.escape(d["name"])}</span>'
                    f'{bar}<span class="st {st}">{t(*STATUS[st])}</span></summary>'
                    f'<div class="dv">{by}{body}{go}</div></details></li>')
    return "\n        ".join(rows)


def index(p):
    t = p.t
    looks = [
        ("out-front-novagram-chat", t("Novagram: Telegram, built for Cheip OS", "Novagram: Telegram, fatto per Cheip OS")),
        ("out-front-code", t("Code: an editor for real projects, new in 0.6.37", "Code: un editor per progetti veri, nuovo nella 0.6.37")),
        ("out-front-detox-app", t("Detox: only the apps you choose", "Detox: solo le app che scegli")),
        ("out-front-novagram-call", t("Telegram calls, like phone calls", "Chiamate Telegram, come quelle del telefono")),
        ("out-front-code-ai", t("Code: an assistant with your own key", "Code: un assistente con la tua chiave")),
        ("out-front-code-term", t("Code: a real Linux terminal", "Code: un vero terminale Linux")),
        ("out-front-novagram", t("Novagram: every chat, avatars and reactions", "Novagram: tutte le chat, avatar e reazioni")),
        ("out-front-first-widgets", t("Widgets you move like apps", "Widget che sposti come app")),
        ("out-front-pack1-wp4", t("Your wallpaper, your colours", "Il tuo sfondo, i tuoi colori")),
        ("out-front-switcher2", t("Recent apps and the memory they use", "App recenti e la memoria che usano")),
        ("out-front-orange", t("Icon styles and shapes", "Stili e forme delle icone")),
        ("out-front-lock", t("Lock screen", "Schermata di blocco")),
        ("out-front-light-settings", t("Light or dark", "Chiaro o scuro")),
    ]
    strip = "\n      ".join(f'<figure><img src="{p.up}img/r/{f}.webp" alt="{html.escape(c)}" loading="lazy" width="700" height="1300"><figcaption>{html.escape(c)}</figcaption></figure>' for f, c in looks)
    out = head(p, t("Cheip OS · Recycle your old phone", "Cheip OS · Ricicla il tuo vecchio telefono"),
               t("A new operating system for phones and tablets their makers stopped updating: mainline Linux, a home screen in Rust, updates that keep coming.",
                 "Un sistema operativo nuovo per telefoni e tablet che il produttore ha smesso di aggiornare: Linux mainline, una home in Rust, aggiornamenti che continuano."))
    out += (LANG_REDIRECT if p.lang == "en" else "") + header(p)
    out += f"""<main>
<section class="hero dark">
  <div class="wrap">
    <div>
      <h1>{t('<span>Recycle</span><span>your old</span><span>phone.</span>', '<span>Ricicla</span><span>il tuo vecchio</span><span>telefono.</span>')}</h1>
      <p class="lede">{t('A new system for the phones and tablets their makers stopped updating: old Lumias and Android devices with an unlockable bootloader. Fast on 1 GB, private, updated over the air.', 'Un sistema nuovo per i telefoni e i tablet che il produttore ha smesso di aggiornare: i vecchi Lumia e i dispositivi Android con il bootloader sbloccabile. Veloce con 1 GB, privato, aggiornato via rete.')}</p>
      <div class="btns">
        <a class="btn solid" href="install.html">{t('Install it', 'Installalo')}</a>
        <a class="btn ghost" href="{p.up}demo/">{t('Try it in your browser', 'Provalo nel browser')}</a>
        <a class="btn donate" href="{DONATE}">{HEART}{t('Support Cheip OS', 'Sostieni Cheip OS')}</a>
      </div>
      <p class="meta">{t('Free and open source. Version', 'Libero e open source. Versione')} <span id="ver">{STABLE_VER}</span>.</p>
    </div>
    <div class="pair">
      <img class="front" src="{p.up}img/r/hero-devices.webp" alt="{t('Cheip OS on a tablet and two phones: the home with its widgets and the new Mail app', 'Cheip OS su un tablet e due telefoni: la home con i widget e la nuova app Mail')}" width="1900" height="1276" fetchpriority="high">
    </div>
  </div>
</section>

<section id="devices">
  <div class="wrap">
    <h2>{t('One system for many old devices.', 'Un sistema per tanti vecchi dispositivi.')}</h2>
    <p class="lede">{t('Any phone or tablet with an unlockable bootloader can run Cheip OS. Each one gets its own build, and the installer finds yours on the cable.', 'Qualsiasi telefono o tablet con il bootloader sbloccabile può far girare Cheip OS. Ognuno ha la sua build, e l’installer riconosce il tuo dal cavo.')}</p>
    <p class="lede">{t('Official Cheip OS is guaranteed on the Lumia 735 only. Every other device is ported, tested and guaranteed by its maintainer: tap their name to reach them on GitHub.', 'Cheip OS ufficiale è garantito solo sul Lumia 735. Ogni altro dispositivo è portato, provato e garantito dal suo maintainer: tocca il nome per contattarlo su GitHub.')}</p>
    <ul class="devs">
        {device_list(p)}
    </ul>
    <p class="devnote">{t('Yours is not here?', 'Il tuo non c’è?')} <a href="{GH}/issues/new?template=device.yml">{t('Ask for it', 'Chiedilo')}</a>{t(', or', ', oppure')} <a href="{GH}/blob/main/docs/{t('PORT-WITH-CLAUDE.md', 'PORT-WITH-CLAUDE.it.md')}">{t('port it yourself with Claude', 'portalo tu con Claude')}</a>.</p>
  </div>
</section>

<section class="looks dark" id="looks">
  <div class="wrap">
    <h2>{t('It looks like this.', 'Ecco com’è.')}</h2>
    <p class="lede">{t('The same system on every phone and tablet. Eleven wallpapers, four icon styles, light and dark.', 'Lo stesso sistema su ogni telefono e tablet. Undici sfondi, quattro stili di icone, chiaro e scuro.')}</p>
  </div>
  <div class="strip">
      {strip}
  </div>
</section>

<section class="apps" id="apps">
  <div class="wrap">
    <div>
      <h2>{t('Android and Linux apps, from one Store.', 'App Android e Linux, da un solo Store.')}</h2>
      <ul class="facts">
        <li><b>{t('Its own apps', 'Le sue app')}</b><span>{t('Phone, messages, files, music, weather, notes and the rest, written in Rust. They open at once.', 'Telefono, messaggi, file, musica, meteo, note e le altre, scritte in Rust. Si aprono subito.')}</span></li>
        <li><b>{t('Android apps', 'App Android')}</b><span>{t('Aurora Store, F-Droid, NewPipe, K-9 Mail and more, through Waydroid.', 'Aurora Store, F-Droid, NewPipe, K-9 Mail e altre, tramite Waydroid.')}</span></li>
        <li><b>{t('Linux apps', 'App Linux')}</b><span>{t('Real desktop apps made for phones: Tuba, Dialect, Console, Chess.', 'Vere app desktop fatte per telefono: Tuba, Dialect, Console, Scacchi.')}</span></li>
      </ul>
    </div>
    <div class="duo">
      <img src="{p.up}img/r/out-front-store-android.webp" alt="{t('Store, Android apps', 'Store, app Android')}" loading="lazy" width="700" height="1300">
      <img src="{p.up}img/r/out-front-store-linux.webp" alt="{t('Store, Linux apps', 'Store, app Linux')}" loading="lazy" width="700" height="1300">
    </div>
  </div>
</section>

{works_html(p)}


<section class="shop dark" id="shop">
  <div class="wrap intro">
    <h2>Cheip 735</h2>
    <p class="lede">{t('A refurbished Lumia 735 with a new battery and a new display, bootloader unlocked. Two systems on one phone: Windows 10 Mobile with its Windows and UWP apps, and Cheip OS with its own apps written in Rust, Android apps and Linux apps. Cheip OS updates for 6 years, free.', 'Un Lumia 735 ricondizionato con batteria e display nuovi, bootloader sbloccato. Due sistemi in un telefono: Windows 10 Mobile con le sue app Windows e UWP, e Cheip OS con le sue app scritte in Rust, le app Android e le app Linux. Aggiornamenti di Cheip OS per 6 anni, gratis.')}</p>
    <ul class="specs">
      <li><b>Snapdragon 400</b><span>{t('4 cores, up to 1.6 GHz', '4 core, fino a 1,6 GHz')}</span></li>
      <li><b>737 MB RAM</b><span>{t('+ 1000 MB swap', '+ 1000 MB di swap')}</span></li>
      <li><b>4.7" OLED</b><span>{t('new display, 720 × 1280', 'display nuovo, 720 × 1280')}</span></li>
      <li><b>2220 mAh</b><span>{t('new battery', 'batteria nuova')}</span></li>
      <li><b>{t('6 years', '6 anni')}</b><span>{t('of Cheip OS updates', 'di aggiornamenti Cheip OS')}</span></li>
    </ul>
  </div>
  <div class="wrap eds">
    <article class="ed">
      <img src="{p.up}img/r/out-back.webp" alt="{t('The back of the grey Cheip 735 Founder Edition', 'Il retro del Cheip 735 Founder Edition grigio')}" loading="lazy" width="1000" height="1700">
      <h3>Founder Edition</h3>
      <p class="edsub">{t('Grey, as it came out of the factory.', 'Grigio, come è uscito dalla fabbrica.')}</p>
      <p class="sdlabel">{t('microSD for Cheip OS, included:', 'microSD per Cheip OS, inclusa:')}</p>
      <div class="sd" role="group" aria-label="microSD">
        <button type="button" data-gb="16" data-eur="89">16 GB</button><button type="button" data-gb="32" data-eur="99" class="on">32 GB</button><button type="button" data-gb="64" data-eur="109">64 GB</button>
      </div>
      <p class="price">€<span id="price">99</span><small>{t('with a', 'con una microSD da')} <span id="sdgb">32</span> {t('GB microSD, shipping included', 'GB, spedizione inclusa')}</small></p>
      <div class="btns"><button class="btn solid po" data-ed="founder" type="button">{t('Preorder', 'Preordina')}</button></div>
    </article>
    <article class="ed vip">
      <img src="{p.up}img/r/out-back-green.webp" alt="{t('The back of a Cheip 735 VIP Edition with a coloured cover', 'Il retro di un Cheip 735 VIP Edition con cover colorata')}" loading="lazy" width="1000" height="1700">
      <h3>VIP Edition</h3>
      <p class="edsub">{t('A coloured cover with the Cheip OS logo, and the biggest microSD.', 'Una cover colorata con il logo di Cheip OS, e la microSD più grande.')}</p>
      <p class="sdlabel">{t('Cover colour:', 'Colore della cover:')}</p>
      <div class="sd cover" role="group" aria-label="{t('Cover colour', 'Colore della cover')}">
        <button type="button" data-c="green" class="on"><i style="background:#3fbf3a"></i>{t('Green', 'Verde')}</button><button type="button" data-c="orange"><i style="background:#f07a1a"></i>{t('Orange', 'Arancione')}</button><button type="button" data-c="white"><i style="background:#f4f4f2"></i>{t('White', 'Bianco')}</button><button type="button" data-c="black"><i style="background:#1d1f22"></i>{t('Black', 'Nero')}</button>
      </div>
      <p class="price">€159<small>{t('with a 128 GB microSD, shipping included', 'con una microSD da 128 GB, spedizione inclusa')}</small></p>
      <div class="btns"><button class="btn solid po" data-ed="vip" type="button">{t('Preorder', 'Preordina')}</button></div>
    </article>
  </div>
  <div class="wrap">
    <p class="fine">{t('Wi-Fi, Bluetooth, sound and charging work; calls, mobile data and camera do not yet. Limited units. After the preorder we email you the payment details; it ships about 15 days after payment.', 'Wi-Fi, Bluetooth, audio e ricarica funzionano; chiamate, dati mobili e fotocamera non ancora. Unità limitate. Dopo il preordine ti mandiamo via email i dati per il pagamento; parte circa 15 giorni dopo il pagamento.')}</p>
  </div>
</section>

<section id="build">
  <div class="wrap">
    <h2>{t('Build it with us.', 'Costruiscilo con noi.')}</h2>
    <p class="lede">{t('The code is open. A new phone needs its kernel and nothing else: the system on top is the same everywhere.', 'Il codice è aperto. A un nuovo telefono serve il suo kernel e nient’altro: il sistema sopra è lo stesso ovunque.')}</p>
    <ul class="ways">
      <li><a href="{TG}"><b>{t('Join the Telegram group', 'Entra nel gruppo Telegram')}</b><span>{t('News, test builds, questions and help with your phone, from the people who use it.', 'Novità, build di prova, domande e aiuto col tuo telefono, da chi lo usa.')}</span></a></li>
      <li><a href="{GH}/blob/main/docs/{t('PORT-WITH-CLAUDE.md', 'PORT-WITH-CLAUDE.it.md')}"><b>{t('Port it with Claude', 'Portalo con Claude')}</b><span>{t('Never written code? Step by step: check the phone, back it up, unlock it, the Cheip bootloader, and the messages to paste to Claude.', 'Mai scritto codice? Passo per passo: controlla il telefono, fai il backup, sbloccalo, il bootloader Cheip e i messaggi da incollare a Claude.')}</span></a></li>
      <li><a href="{GH}/blob/main/docs/{t('APPS-WITH-CLAUDE.md', 'APPS-WITH-CLAUDE.it.md')}"><b>{t('Make the apps better with Claude', 'Migliora le app con Claude')}</b><span>{t('Never written code? Improve Novagram, Maps, Code or any app, or make a new one, with the messages to paste to Claude. Every change is reviewed before it reaches phones.', 'Mai scritto codice? Migliora Novagram, Mappe, Code o qualsiasi app, o fanne una nuova, con i messaggi da incollare a Claude. Ogni modifica è controllata prima di arrivare sui telefoni.')}</span></a></li>
      <li><a href="{GH}/blob/main/docs/PORTING.md"><b>{t('Port a device', 'Porta un dispositivo')}</b><span>{t('The technical guide: another Lumia, an Android phone or a tablet, from an unlocked bootloader to Cheip OS on screen.', 'La guida tecnica: un altro Lumia, un telefono Android o un tablet, dal bootloader sbloccato a Cheip OS sullo schermo.')}</span></a></li>
      <li><a href="{GH}/blob/main/CONTRIBUTING.md"><b>{t('Write a driver', 'Scrivi un driver')}</b><span>{t('The modem (calls, SMS, data), the display, deep sleep, camera, NFC, wireless charging. Where each one starts and how to test it.', 'Il modem (chiamate, SMS, dati), il display, la sospensione profonda, la fotocamera, NFC, ricarica wireless. Da dove parte ognuno e come provarlo.')}</span></a></li>
      <li><a href="{GH}/blob/main/docs/OTA.md"><b>{t('Updates and forks', 'Aggiornamenti e fork')}</b><span>{t('How every device gets its own updates, and how a port becomes official.', 'Come ogni dispositivo riceve i suoi aggiornamenti, e come un port diventa ufficiale.')}</span></a></li>
    </ul>
    <div class="coffee"><a class="btn" href="{DONATE}">{t('Buy me a coffee', 'Offrimi un caffè')}</a><span class="m">{t('One developer, spare time. A coffee pays for test devices.', 'Un solo sviluppatore, nel tempo libero. Un caffè paga i dispositivi di prova.')}</span></div>
  </div>
</section>
</main>
"""
    out += footer(p)
    out += f"""<dialog id="preorder">
  <form id="po-form" method="dialog">
    <h3>{t('Preorder a Cheip 735', 'Preordina un Cheip 735')}</h3>
    <p class="small" id="po-sub"></p>
    <label>{t('Full name', 'Nome e cognome')}<input name="name" required autocomplete="name"></label>
    <label>Email<input name="email" type="email" required autocomplete="email"></label>
    <label>{t('Address', 'Indirizzo')}<input name="address" required autocomplete="street-address"></label>
    <div class="row">
      <label>{t('City', 'Città')}<input name="city" required autocomplete="address-level2"></label>
      <label>{t('Postal code', 'CAP')}<input name="zip" required autocomplete="postal-code"></label>
    </div>
    <label>{t('Country', 'Paese')}<input name="country" required autocomplete="country-name"></label>
    <p class="small">{t('Your details are used only for this order. Sending opens your email app with the preorder ready to send to cheipstudio@gmail.com.', 'I tuoi dati servono solo per questo ordine. Inviando si apre la tua app email con il preordine pronto da mandare a cheipstudio@gmail.com.')}</p>
    <div class="btns">
      <button class="btn solid" type="submit">{t('Send preorder', 'Invia preordine')}</button>
      <button class="btn ghost" type="button" id="po-cancel">{t('Cancel', 'Annulla')}</button>
    </div>
    <p class="small" id="po-done" hidden>{t('Your email app should be open with the preorder. Press send there to confirm.', 'La tua app email dovrebbe essere aperta con il preordine. Premi invia lì per confermare.')}</p>
  </form>
</dialog>
<script>
(() => {{
  fetch("{p.up}os/manifest.json", {{ cache: "no-cache" }}).then((r) => r.json()).then((m) => {{ if (m.version) document.getElementById("ver").textContent = m.version; }}).catch(() => {{}});
  let sd = {{ gb: 32, eur: 99 }};
  let cover = "green";
  let ed = "founder";
  document.querySelectorAll(".sd:not(.cover) button").forEach((b) => b.onclick = () => {{
    sd = {{ gb: +b.dataset.gb, eur: +b.dataset.eur }};
    document.querySelectorAll(".sd:not(.cover) button").forEach((x) => x.classList.toggle("on", x === b));
    document.getElementById("price").textContent = sd.eur;
    document.getElementById("sdgb").textContent = sd.gb;
  }});
  document.querySelectorAll(".sd.cover button").forEach((b) => b.onclick = () => {{
    cover = b.dataset.c;
    document.querySelectorAll(".sd.cover button").forEach((x) => x.classList.toggle("on", x === b));
    const img = document.querySelector(".ed.vip img");
    img.classList.add("swap");
    setTimeout(() => {{ img.src = "{p.up}img/r/out-back-" + cover + ".webp"; img.onload = () => img.classList.remove("swap"); }}, 220);
  }});
  ["orange", "white", "black"].forEach((c) => {{ const i = new Image(); i.src = "{p.up}img/r/out-back-" + c + ".webp"; }});
  // the screenshot strips: a finger scrolls them, a mouse drags them
  document.querySelectorAll(".strip").forEach((s) => {{
    let x0 = 0, l0 = 0, id = null;
    s.addEventListener("dragstart", (e) => e.preventDefault());
    s.addEventListener("pointerdown", (e) => {{
      if (e.pointerType !== "mouse" || e.button !== 0) return;
      id = e.pointerId; x0 = e.clientX; l0 = s.scrollLeft;
      s.setPointerCapture(id); s.classList.add("drag");
    }});
    s.addEventListener("pointermove", (e) => {{ if (e.pointerId === id) s.scrollLeft = l0 - (e.clientX - x0); }});
    const end = (e) => {{ if (e.pointerId !== id) return; id = null; s.classList.remove("drag"); }};
    s.addEventListener("pointerup", end);
    s.addEventListener("pointercancel", end);
  }});
  // motion: things arrive as they scroll in
  if (!matchMedia("(prefers-reduced-motion: reduce)").matches && "IntersectionObserver" in window) {{
    document.documentElement.classList.add("mo");
    const io = new IntersectionObserver((es) => es.forEach((e) => {{ if (e.isIntersecting) {{ e.target.classList.add("in"); io.unobserve(e.target); }} }}), {{ threshold: 0.15 }});
    document.querySelectorAll("section h2, section .lede, .strip figure, .wgrid > div, .soon, .ways li, .ed, .devs li, .facts li, .duo img, .specs li").forEach((el) => io.observe(el));
    const pair = document.querySelector(".pair");
    if (pair) addEventListener("scroll", () => {{ const y = Math.min(scrollY, 900); pair.style.setProperty("--py", y * -0.12 + "px"); }}, {{ passive: true }});
  }}
  const dlg = document.getElementById("preorder");
  const what = () => ed === "vip"
    ? {json.dumps(t('Cheip 735 VIP Edition, {c} cover, 128 GB microSD, €159', 'Cheip 735 VIP Edition, cover {c}, microSD da 128 GB, 159 €'))}.replace("{{c}}", document.querySelector(".sd.cover button.on").textContent)
    : {json.dumps(t('Cheip 735 Founder Edition, grey, {g} GB microSD, €{e}', 'Cheip 735 Founder Edition, grigio, microSD da {g} GB, {e} €'))}.replace("{{g}}", sd.gb).replace("{{e}}", sd.eur);
  document.querySelectorAll(".po").forEach((b) => b.onclick = () => {{
    ed = b.dataset.ed;
    document.getElementById("po-done").hidden = true;
    document.getElementById("po-sub").textContent = what() + {json.dumps(t('. Shipping included. We email you the payment details, then it ships within about 15 days.', '. Spedizione inclusa. Ti mandiamo via email i dati per il pagamento, poi parte entro circa 15 giorni.'))};
    dlg.showModal();
  }});
  document.getElementById("po-cancel").onclick = () => dlg.close();
  document.getElementById("po-form").addEventListener("submit", (e) => {{
    e.preventDefault();
    const f = new FormData(e.target);
    const body = `Preorder: ${{what()}} (shipping included)\\n\\nName: ${{f.get("name")}}\\nEmail: ${{f.get("email")}}\\nAddress: ${{f.get("address")}}\\nCity: ${{f.get("city")}}\\nPostal code: ${{f.get("zip")}}\\nCountry: ${{f.get("country")}}\\n`;
    location.href = "mailto:cheipstudio@gmail.com?subject=" + encodeURIComponent("Preorder " + (ed === "vip" ? "Cheip 735 VIP Edition" : "Cheip 735 Founder Edition")) + "&body=" + encodeURIComponent(body);
    document.getElementById("po-done").hidden = false;
  }});
}})();
</script>
</body>
</html>
"""
    return out


class Translator(HTMLParser):
    """Copies the HTML, replacing each text node with its Italian version."""

    def __init__(self):
        super().__init__(convert_charrefs=False)
        self.out = []
        self.missing = []
        self.skip = 0

    def handle_starttag(self, tag, attrs):
        self.out.append(self.get_starttag_text())
        if tag in ("script", "style", "code"):
            self.skip += 1

    def handle_startendtag(self, tag, attrs):
        self.out.append(self.get_starttag_text())

    def handle_endtag(self, tag):
        if tag in ("script", "style", "code"):
            self.skip -= 1
        self.out.append(f"</{tag}>")

    def handle_data(self, data):
        s = data.strip()
        if not s or self.skip or not re.search(r"[A-Za-z]{2}", s):
            self.out.append(data)
            return
        if s in IT:
            self.out.append(data.replace(s, IT[s]))
        else:
            self.missing.append(s)
            self.out.append(data)

    def handle_entityref(self, name):
        self.out.append(f"&{name};")

    def handle_charref(self, name):
        self.out.append(f"&#{name};")

    def handle_comment(self, data):
        self.out.append(f"<!--{data}-->")


def install(p):
    t = p.t
    body = open(os.path.join(SRC, "install-body.en.html")).read()
    # the old section heading goes: the page has its own
    body = re.sub(r'<h2>Install it from your browser\.</h2>\s*<p class="lede">.*?</p>', "", body, count=1, flags=re.S)
    if p.lang == "it":
        tr = Translator()
        tr.feed(body)
        if tr.missing:
            print("Missing Italian for:\n  " + "\n  ".join(sorted(set(tr.missing))), file=sys.stderr)
            sys.exit(1)
        body = "".join(tr.out)
    devs = json.dumps([{k: d.get(k) for k in ("id", "name", "maker", "status", "install", "match", "works", "missing", "maintainer", "model")} | {"pct": _pct(d), "steps": (d.get("steps") or {}).get(p.lang), "img": d.get("img")} for d in DEVICES]).replace("<", "\\u003c")
    st = json.dumps({k: t(*v) for k, v in STATUS.items()})
    makers = sorted({d["maker"] or "Other" for d in DEVICES}, key=str.lower)
    pick = (f'<label>{t("Brand", "Marca")}<select id="pick-maker"><option value="">{t("All brands", "Tutte le marche")}</option>'
            + "".join(f'<option>{html.escape(m)}</option>' for m in makers) + '</select></label>'
            f'<label>{t("Model", "Modello")}<select id="pick-model"></select></label>')
    out = head(p, t("Install Cheip OS", "Installa Cheip OS"),
               t("Connect your phone: the installer finds it and puts Cheip OS on it from the browser.", "Collega il telefono: l’installer lo riconosce e ci mette Cheip OS dal browser."),
               f'<link rel="stylesheet" href="{p.up}install.css">\n')
    out += (LANG_REDIRECT if p.lang == "en" else "") + header(p, here="install.html")
    out += f"""<main>
<section class="finder dark">
  <div class="wrap">
    <h1>{t('Which phone is it?', 'Che telefono è?')}</h1>
    <p class="lede">{t('Connect it to the PC with a USB cable and press Find my phone: the installer reads its model and shows what to do for that phone. Chrome or Edge on Windows.', 'Collegalo al PC con un cavo USB e premi Trova il mio telefono: l’installer legge il modello e ti mostra cosa fare per quel telefono. Chrome o Edge su Windows.')}</p>
    <div class="detect">
      <button class="btn solid" id="find" type="button">{t('Find my phone', 'Trova il mio telefono')}</button>
      <span id="find-msg" class="m"></span>
    </div>
    <div class="found" id="found"><h3 id="found-name"></h3><p id="found-text"></p><span class="st" id="found-st"></span></div>
    <p class="lede" style="margin-top:36px">{t('Or pick it from the list:', 'Oppure sceglilo dalla lista:')}</p>
    <div class="picker" id="picker">{pick}</div>
  </div>
</section>

<section class="devpanel" id="other" hidden>
  <div class="wrap">
    <h2 id="other-name"></h2>
    <p class="pmeta"><span class="st" id="other-st"></span> <span id="other-by"></span></p>
    <p class="lede" id="other-text"></p>
    <div class="prog" id="other-prog" hidden><span class="lbl">{t('Hardware working', 'Hardware che funziona')}</span><span class="pbar"><i id="other-bar"></i></span><span class="pc" id="other-pc"></span></div>
    <div class="lists" id="other-lists" hidden>
      <div id="other-w"><h3>{t('Works', 'Funziona')}</h3><p id="other-works"></p></div>
      <div id="other-m"><h3>{t('Not yet', 'Non ancora')}</h3><p id="other-missing"></p></div>
    </div>
    <div class="guide" id="other-guide" hidden>
      <h3>{t('How it is installed', 'Come si installa')}</h3>
      <p class="warn" id="other-warn"></p>
      <div id="other-ways"></div>
    </div>
    <div class="btns" id="other-btns">
      <a class="btn ink" href="{GH}/issues/new?template=device.yml">{t('Ask for this phone', 'Chiedi questo telefono')}</a>
      <a class="btn ghost" style="color:var(--ink);box-shadow:inset 0 0 0 1.5px var(--line)" href="{GH}/blob/main/docs/{t('PORT-WITH-CLAUDE.md', 'PORT-WITH-CLAUDE.it.md')}">{t('Port it yourself with Claude', 'Portalo tu con Claude')}</a>
    </div>
  </div>
</section>

<div id="lumia-735-panel" hidden>
<section class="devpanel" style="padding-bottom:0">
  <div class="wrap">
    <h2 id="lumia-name">Lumia 735</h2>
    <p class="lede">{t('Cheip OS goes on the microSD; Windows Phone stays on the phone and starts from the boot menu. About 20 minutes the first time, then updates arrive by themselves.', 'Cheip OS va sulla microSD; Windows Phone resta sul telefono e parte dal menu di avvio. Circa 20 minuti la prima volta, poi gli aggiornamenti arrivano da soli.')}</p>
    <div class="lists">
      <div><h3>{t('Works', 'Funziona')}</h3><p id="works"></p></div>
      <div><h3>{t('Not yet', 'Non ancora')}</h3><p id="missing"></p></div>
    </div>
  </div>
</section>
{body}
</div>
</main>
"""
    out += footer(p)
    out += f"""<script>
window.CHEIP_LANG = "{p.lang}";
(() => {{
  const DEV = {devs};
  const ST = {st};
  const L = "{p.lang}";
  const $ = (s) => document.getElementById(s);
  const say = {{
    soon: {json.dumps(t('Cheip OS is not ready for this phone yet. Ask for it and you hear first when it is, or help bring it there.', 'Cheip OS non è ancora pronto per questo telefono. Chiedilo e lo saprai per primo, oppure aiuta a portarlo.'))},
    testing: {json.dumps(t('This port is in Cheip OS and whoever ports it is working on it. It joins the installer once it is ready and its install steps are tested.', 'Questo port è dentro Cheip OS e chi lo porta ci sta lavorando. Arriva nell’installer quando è pronto e i passaggi di installazione sono provati.'))},
    ready: {json.dumps(t('Cheip OS is ready for this phone. Follow the steps below.', 'Cheip OS è pronto per questo telefono. Segui i passaggi qui sotto.'))},
    unknown: {json.dumps(t('This phone is not in the list yet. Ask for it: any phone with an unlockable bootloader can get Cheip OS.', 'Questo telefono non è ancora nella lista. Chiedilo: qualsiasi telefono con bootloader sbloccabile può avere Cheip OS.'))},
    nousb: {json.dumps(t('This browser cannot see USB devices. Open the page in Chrome or Edge on a PC.', 'Questo browser non vede i dispositivi USB. Apri la pagina in Chrome o Edge su un PC.'))},
    none: {json.dumps(t('No phone picked. Connect it with a data cable, unlock it and try again.', 'Nessun telefono scelto. Collegalo con un cavo dati, sbloccalo e riprova.'))},
  }};
  function show(d, how) {{
    if (d) {{ $("pick-maker").value = d.maker || "Other"; models(); $("pick-model").value = d.id; }}
    $("lumia-735-panel").hidden = !(d && d.install === "lumia-sd");
    $("other").hidden = !d || d.install === "lumia-sd";
    if (!d) return;
    if (how) {{
      $("found").classList.add("on");
      $("found-name").textContent = d.name;
      $("found-text").textContent = d.status === "ready" ? say.ready : say.soon;
      $("found-st").textContent = ST[d.status];
      $("found-st").className = "st " + d.status;
    }}
    if (d.install === "lumia-sd") {{
      $("works").textContent = d.works[L];
      $("missing").textContent = d.missing[L];
      const mdl = d.model || "735";
      if ($("lumia-name")) $("lumia-name").textContent = d.name;
      try {{ localStorage.setItem("cheip-model", JSON.stringify(mdl)); }} catch (e) {{}}
      const b = document.querySelector('#model-pick button[data-m="' + mdl + '"]');
      if (b) b.click();
      setTimeout(() => $("lumia-735-panel").scrollIntoView({{ behavior: "smooth" }}), 60);
    }} else {{
      $("other-name").textContent = d.name;
      $("other-text").textContent = d.status === "ready" ? say.ready : d.status === "testing" ? say.testing : say.soon;
      guide(d);
      $("other-st").textContent = ST[d.status]; $("other-st").className = "st " + d.status;
      $("other-by").replaceChildren();
      if (d.maintainer) {{
        $("other-by").append({json.dumps(t("Ported and guaranteed by", "Portato e garantito da"))} + " ");
        if (/^[A-Za-z0-9][A-Za-z0-9-]{{0,38}}$/.test(d.maintainer)) {{
          const a = document.createElement("a"); a.href = "https://github.com/" + d.maintainer; a.rel = "noopener"; a.textContent = "@" + d.maintainer;
          $("other-by").append(a, {json.dumps(t(". Cheip Studio guarantees only the Lumia 735.", ". Cheip Studio garantisce solo il Lumia 735."))});
        }} else {{ $("other-by").append(d.maintainer); }}
      }}
      $("other-prog").hidden = d.pct === null;
      $("other-bar").style.width = (d.pct || 0) + "%"; $("other-pc").textContent = (d.pct || 0) + "%";
      $("other-lists").hidden = !(d.works || d.missing);
      $("other-works").textContent = d.works ? d.works[L] : "";
      $("other-w").hidden = !d.works;
      $("other-m").hidden = !d.missing;
      $("other-missing").textContent = d.missing ? d.missing[L] : "";
      setTimeout(() => $("other").scrollIntoView({{ behavior: "smooth" }}), 60);
    }}
    history.replaceState(null, "", "#" + d.id);
  }}
  function match(text) {{
    const s = (text || "").toLowerCase();
    return DEV.find((d) => [...(d.match.usb || []), ...(d.match.fastboot || [])].some((m) => s.includes(m.toLowerCase())));
  }}
  // text with `code` in it, built as nodes: nothing of a port is ever read as HTML
  function rich(el, text) {{
    String(text).split("`").forEach((part, i) => {{
      if (!part) return;
      if (i % 2) {{ const c = document.createElement("code"); c.textContent = part; el.appendChild(c); }}
      else el.appendChild(document.createTextNode(part));
    }});
    return el;
  }}
  const mk = (tag, cls, text) => {{ const e = document.createElement(tag); if (cls) e.className = cls; if (text) rich(e, text); return e; }};
  function guide(d) {{
    const box = $("other-ways"); box.textContent = "";
    $("other-guide").hidden = !(d.steps && d.steps.length);
    const one = d.img && d.img.plan && {json.dumps(PORTS_DL)};
    $("other-warn").hidden = !!one;
    $("other-btns").style.display = d.status === "ready" ? "none" : "";
    $("other-warn").textContent = d.img ? {json.dumps(t("The image is ready: Cheip OS ", "L’immagine è pronta: Cheip OS "))} + d.img.ver + {json.dumps(t(", built for this phone. Download the files, unpack the .img.xz, then follow the steps with fastboot. The phone is erased: back it up first. First password: 147147.", ", fatta per questo telefono. Scarica i file, estrai il .img.xz, poi segui i passaggi con fastboot. Il telefono viene cancellato: fai prima un backup. Prima password: 147147."))} : {json.dumps(t('Steps written by whoever ports this device, for people who know what they are doing: the port is still in testing and the official image is not out yet.', 'Passaggi scritti da chi porta questo dispositivo, per chi sa cosa sta facendo: il port è ancora in test e l’immagine ufficiale non è ancora uscita.'))};
    let hand = box;
    if (one) {{
      // the porter's own first step says how this phone gets into fastboot
      const fb = ((d.steps || [])[0] || {{ steps: [] }}).steps.find((x) => /fastboot/i.test(x.t + " " + x.b));
      const how = fb ? fb.b : {json.dumps(t("Turn the phone off, then start it in fastboot mode with its key combination.", "Spegni il telefono, poi avvialo in modalità fastboot con la sua combinazione di tasti."))};
      const ol = mk("ol", "steps");
      [
        [{json.dumps(t("Back up and charge", "Backup e carica"))}, {json.dumps(t("Everything on the phone is erased. Charge it to at least 50%.", "Tutto quello che c’è sul telefono viene cancellato. Caricalo almeno al 50%."))}],
        [{json.dumps(t("Unlock the bootloader", "Sblocca il bootloader"))}, {json.dumps(t("Once per phone. If it is already unlocked, skip this.", "Una volta per telefono. Se è già sbloccato, salta."))}, [{json.dumps(t("How to unlock it", "Come sbloccarlo"))}, {json.dumps(GH + "/blob/main/docs/guides/UNLOCK-BOOTLOADER.md")}]],
        [{json.dumps(t("Start fastboot and connect", "Avvia fastboot e collega"))}, how + " " + {json.dumps(t("Then connect it to this computer with a USB data cable. Chrome or Edge.", "Poi collegalo a questo computer con un cavo USB dati. Chrome o Edge."))}],
        [{json.dumps(t("Press Install", "Premi Installa"))}, {json.dumps(t("Pick the phone in the window that opens. About 10 minutes, then Cheip OS starts by itself.", "Scegli il telefono nella finestra che si apre. Circa 10 minuti, poi Cheip OS parte da solo."))}],
      ].forEach((x) => {{ const li = mk("li"); li.appendChild(mk("strong", "", x[0])); const p = mk("p", "", x[1]); if (x[2]) {{ const a = mk("a", "", x[2][0]); a.href = x[2][1]; p.appendChild(document.createTextNode(" ")); p.appendChild(a); }} li.appendChild(p); ol.appendChild(li); }});
      box.appendChild(ol);
      const wrap = mk("div", "oneclick");
      const go = mk("button", "btn solid", {json.dumps(t("Install Cheip OS", "Installa Cheip OS"))} + " " + d.img.ver);
      const pb = mk("div", "bar"); pb.appendChild(mk("i"));
      const st = mk("p", "note");
      wrap.appendChild(go); wrap.appendChild(pb); wrap.appendChild(st); box.appendChild(wrap);
      go.onclick = async () => {{
        if (!window.cheipPortInstall) return;
        go.disabled = true;
        await window.cheipPortInstall({{ id: d.id, name: d.name, plan: d.img.plan }}, {{
          base: {json.dumps(PORTS_DL)},
          status: (text, kind) => {{ st.textContent = text; st.dataset.kind = kind; }},
          progress: (p) => {{ pb.style.display = "block"; pb.firstChild.style.width = (p * 100).toFixed(1) + "%"; }},
        }});
        go.disabled = false;
      }};
      // by hand, for who wants it: the files and the porter's steps, closed
      hand = document.createElement("details"); hand.className = "way";
      hand.appendChild(mk("summary", "", {json.dumps(t("Install by hand (advanced)", "Installa a mano (avanzato)"))}));
      box.appendChild(hand);
    }}
    if (d.img) {{
      const dl = mk("div", "btns");
      d.img.files.forEach((f) => {{ const a = mk("a", "btn tonal small", f[0]); a.href = f[1]; dl.appendChild(a); }});
      hand.appendChild(dl);
    }}
    (d.steps || []).forEach((w, n) => {{
      const det = document.createElement("details"); det.className = "way"; det.open = n === 0;
      const sm = mk("summary", "", w.name || {json.dumps(t("Steps", "Passaggi"))}); det.appendChild(sm);
      if (w.sum) det.appendChild(mk("p", "sum", w.sum));
      if (w.need.length) {{
        det.appendChild(mk("p", "lbl", {json.dumps(t("What you need", "Cosa serve"))}));
        const ul = mk("ul", "need"); w.need.forEach((x) => ul.appendChild(mk("li", "", x))); det.appendChild(ul);
      }}
      const ol = mk("ol", "steps");
      w.steps.forEach((x) => {{ const li = mk("li"); if (x.t) li.appendChild(mk("strong", "", x.t)); if (x.b) li.appendChild(mk("p", "", x.b)); ol.appendChild(li); }});
      det.appendChild(ol);
      if (w.back) {{ det.appendChild(mk("p", "lbl", {json.dumps(t("To go back", "Per tornare indietro"))})); det.appendChild(mk("p", "sum", w.back)); }}
      if (hand !== box) det.open = false;
      hand.appendChild(det);
    }});
  }}
  function models() {{
    const m = $("pick-maker").value, sel = $("pick-model");
    sel.innerHTML = "";
    sel.add(new Option({json.dumps(t("Pick the model", "Scegli il modello"))}, ""));
    DEV.filter((d) => !m || (d.maker || "Other") === m).forEach((d) => sel.add(new Option(d.name + (d.status === "ready" ? "" : " (" + ST[d.status] + ")"), d.id)));
  }}
  models();
  $("pick-maker").onchange = () => {{ models(); const o = $("pick-model").options; if (o.length === 2) {{ $("pick-model").selectedIndex = 1; $("pick-model").onchange(); }} }};
  $("pick-model").onchange = () => {{ const d = DEV.find((d) => d.id === $("pick-model").value); if (d) show(d); }};
  $("find").onclick = async () => {{
    if (!navigator.usb) {{ $("find-msg").textContent = say.nousb; return; }}
    try {{
      // Nokia and Microsoft (Lumia), Google (fastboot), Motorola, Samsung, HTC, Qualcomm
      const u = await navigator.usb.requestDevice({{ filters: [0x0421, 0x045e, 0x18d1, 0x22b8, 0x04e8, 0x0bb4, 0x05c6].map((v) => ({{ vendorId: v }})) }});
      const text = [u.manufacturerName, u.productName, u.serialNumber].filter(Boolean).join(" ");
      const d = match(text);
      $("find-msg").textContent = "";
      if (d) show(d, true);
      else {{
        $("found").classList.add("on");
        $("found-name").textContent = u.productName || (u.manufacturerName || "USB") + " " + u.vendorId.toString(16) + ":" + u.productId.toString(16);
        $("found-text").textContent = say.unknown;
        $("found-st").textContent = "";
        $("found-st").className = "";
      }}
    }} catch (e) {{ $("find-msg").textContent = say.none; }}
  }};
  const h = location.hash.slice(1);
  const d0 = DEV.find((d) => d.id === h || (h === "install" && d.id === "lumia-735"));
  if (d0) show(d0);
}})();
</script>
<script type="module" src="{p.up}app.js"></script>
</body>
</html>
"""
    return out


def devices_svg():
    """the device list as a picture for the GitHub README: published with the site, so it is always current"""
    W, x = 860, 28
    mark = {"ready": ("Official", "#1f7a46", "#d4f0dc"), "testing": ("Testing", "#2b5ea7", "#e3ecff"), "progress": ("In progress", "#9a5a00", "#fbe9cf")}
    rows, y = [], 70
    for d in DEVICES:
        label, fg, bg = mark.get(d["status"], mark["progress"])
        name = html.escape(d["name"])
        by = html.escape(" by " + d["maintainer"]) if d.get("maintainer") else ""
        hw = d.get("hw") or {}
        works = _hw_text(hw.get("works", []), "en")
        miss = _hw_text(hw.get("missing", []), "en")
        cut = lambda s, n: html.escape(s if len(s) <= n else s[:n - 1].rsplit(", ", 1)[0] + ", ...")
        rows.append(f'<text x="{x}" y="{y}" font-size="19" font-weight="700" fill="#14201e">{name}<tspan font-weight="400" fill="#4d615c" font-size="15">{by}</tspan></text>'
                    f'<rect x="{W - 150}" y="{y - 19}" width="122" height="26" rx="13" fill="{bg}"/><text x="{W - 89}" y="{y - 1}" font-size="14" font-weight="700" fill="{fg}" text-anchor="middle">{label}</text>')
        y += 26
        if works:
            rows.append(f'<text x="{x}" y="{y}" font-size="14" fill="#1f7a46">Works: {cut(works, 100)}</text>'); y += 22
        if miss:
            rows.append(f'<text x="{x}" y="{y}" font-size="14" fill="#9a5a00">Not yet: {cut(miss, 98)}</text>'); y += 22
        y += 26
    H = y
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}" font-family="-apple-system, Segoe UI, Roboto, Helvetica, Arial, sans-serif">'
            f'<rect width="{W}" height="{H}" rx="18" fill="#f1f7f5"/>'
            f'<text x="{x}" y="38" font-size="13" font-weight="700" fill="#4d615c">CHEIP OS DEVICES · UPDATED BY ITSELF</text>'
            + "".join(rows) + "</svg>\n")


def main():
    for lang in ("en", "it"):
        p = Page(lang)
        d = ROOT if lang == "en" else os.path.join(ROOT, "it")
        os.makedirs(d, exist_ok=True)
        open(os.path.join(d, "index.html"), "w").write(index(p))
        open(os.path.join(d, "install.html"), "w").write(install(p))
    open(os.path.join(ROOT, "devices.svg"), "w").write(devices_svg())
    print("site built")


if __name__ == "__main__":
    main()
