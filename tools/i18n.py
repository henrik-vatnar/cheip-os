#!/usr/bin/env python3
"""Translations of the shell's interface.

  tools/i18n.py mark      wrap the visible texts of shell/ui/*.slint in @tr()
  tools/i18n.py extract   write translations/cheip-shell.pot from every @tr()
  tools/i18n.py update    bring every translations/<lang>/LC_MESSAGES/cheip-shell.po
                          up to date with the template (new strings added empty,
                          gone ones dropped, translations kept)
  tools/i18n.py check     the share of strings each language has translated

Strings set from Rust code are not covered yet (see docs/guides/TRANSLATE.md).
"""
import glob, os, re, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
UI = os.path.join(ROOT, "shell", "ui")
TR = os.path.join(ROOT, "translations")
POT = os.path.join(TR, "cheip-shell.pot")
PROPS = r"(?:text|label|placeholder|title|detail|hint|sub|name|accessible-label|accessible-description)"
LIT = r'"((?:[^"\\]|\\.)*)"'

def SLINT():
    # the shell's own screens and the apps it holds inside (Novagram, Maps)
    return sorted(glob.glob(os.path.join(UI, "*.slint"))) + [os.path.join(ROOT, "apps", a, "ui", "app.slint") for a in ("novagram", "maps", "code")]

def visible(s):
    return re.search(r"[A-Za-z]{2}", s) is not None and not re.match(r"^M-?[0-9.]", s)

def mark_expr(expr):
    # wrap literals that are a value (after the property's colon, or after ?
    # or : of a ternary, or around +), never the ones compared with == or !=
    out, pos = [], 0
    for m in re.finditer(LIT, expr):
        before = expr[:m.start()].rstrip()
        after = expr[m.end():].lstrip()
        s = m.group(1)
        ok = visible(s) and not before.endswith(("==", "!=", "@tr(")) and not after.startswith(("==", "!=")) \
            and (before == "" or before.endswith(("?", ":", "+", "(")))
        if ok and before.endswith("(") and not before.endswith("@tr("):
            ok = False  # an argument to a function: left alone
        out.append(expr[pos:m.start()])
        if ok:
            esc = re.sub(r"(?<!\\u)\{", "{{", s)
            esc = re.sub(r"\}", "}}", esc)
            esc = re.sub(r"(\\u\{[0-9a-fA-F]+)\}\}", r"\1}", esc)  # \u{201c} stays an escape
            out.append('@tr("%s")' % esc)
        else:
            out.append(m.group(0))
        pos = m.end()
    out.append(expr[pos:])
    return "".join(out)

def mark():
    n = 0
    pat = re.compile(r"(?<![\w-])(" + PROPS + r')(\s*:\s*)((?:[^;{}"]|"(?:[^"\\]|\\.)*")*?)(;|,|\s*\})')
    for f in SLINT():
        src = open(f, encoding="utf-8").read()
        def rep(m):
            nonlocal n
            e = m.group(3)
            if '"' not in e:
                return m.group(0)
            ne = mark_expr(e)
            n += ne != e
            return m.group(1) + m.group(2) + ne + m.group(4)
        new = pat.sub(rep, src)
        if new != src:
            open(f, "w", encoding="utf-8").write(new)
    print("marked", n)

def strings():
    seen = {}
    for f in SLINT():
        for i, line in enumerate(open(f, encoding="utf-8"), 1):
            for m in re.finditer(r'@tr\("((?:[^"\\]|\\.)*)"\s*=>\s*"((?:[^"\\]|\\.)*)"', line):
                seen.setdefault(m.group(1) + "\x04" + m.group(2), []).append("%s:%d" % (os.path.relpath(f, ROOT), i))
            for m in re.finditer(r'@tr\("((?:[^"\\]|\\.)*)"(?!\s*=>)', line):
                # as Slint reads it: \u{201c} is the character, {{ }} are braces
                k = re.sub(r"\\u\{([0-9a-fA-F]+)\}", lambda u: chr(int(u.group(1), 16)), m.group(1)).replace("{{", "{").replace("}}", "}")
                seen.setdefault(k, []).append("%s:%d" % (os.path.relpath(f, ROOT), i))
    for w in FIXED:
        seen.setdefault(w, []).append("shell/src/calendar.rs")
    return rust_strings(seen)

RUST = [os.path.join(ROOT, "shell", "src", "ctl_settings.rs")]
HELPERS = r"\b(h|nav|sw|val|radio|act|note|off|sl|dev_str|tr|trf)\("

def rust_strings(seen):
    """String literals the Settings page helpers show, and tr("...") anywhere"""
    files = RUST + glob.glob(os.path.join(ROOT, "shell", "src", "*.rs")) + glob.glob(os.path.join(ROOT, "apps", "*", "src", "*.rs"))
    for f in sorted(set(files)):
        src = open(f, encoding="utf-8").read()
        settings = f in RUST
        for m in re.finditer(HELPERS, src):
            if not settings and m.group(1) not in ("tr", "trf"):
                continue
            i = j = m.end(); depth = 1
            while j < len(src) and depth:
                c = src[j]
                if c == '"':
                    j += 1
                    while src[j] != '"':
                        j += 2 if src[j] == "\\" else 1
                elif c == "(":
                    depth += 1
                elif c == ")":
                    depth -= 1
                j += 1
            args = src[i:j - 1]
            line = src.count("\n", 0, m.start()) + 1
            for lm in re.finditer(LIT, args):
                t = lm.group(1)
                pre = args[:lm.start()].rstrip()
                if re.fullmatch(r"[a-z0-9_-]*:[^ ]*", t) or re.fullmatch(r"[a-z0-9_]+", t) or t.startswith("/") or not visible(t) or "{" in t:
                    continue
                if pre.endswith(("format!(", "==", "!=")):
                    continue
                seen.setdefault(t, []).append("%s:%d" % (os.path.relpath(f, ROOT), line))
        # toasts, quick setting tiles, system app names, device-word titles
        for rx in (r'toast(?:_any)?\([^,()]*,?\s*"((?:[^"\\]|\\.)*)"', r'label: "((?:[^"\\]|\\.)*)", on:', r'^\s*\("[a-z0-9]+", "([A-Z][^"]*)", (?:true|false)\),', r'dev_text\("((?:[^"\\]|\\.)*)"\)'):
            for m in re.finditer(rx, src, re.M):
                t = m.group(1)
                if visible(t) and "{" not in t and "\n" not in t and ");" not in t:
                    seen.setdefault(t, []).append("%s:%d" % (os.path.relpath(f, ROOT), src.count("\n", 0, m.start()) + 1))
        if settings:
            for m in re.finditer(r'=> \("((?:[^"\\]|\\.)*)"\.into\(\)', src):
                seen.setdefault(m.group(1), []).append("%s:%d" % (os.path.relpath(f, ROOT), src.count("\n", 0, m.start()) + 1))
    return seen

# Words the Rust code picks from tables (dates, the weather): always in the template
FIXED = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
         "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday",
         "In", "nothing", "Once", "Every day", "Weekdays", "Weekends", "Clear", "Mostly clear", "Partly cloudy", "Cloudy", "Fog", "Drizzle", "Rain", "Heavy rain", "Snow", "Showers", "Heavy showers", "Snow showers", "Thunderstorm"]

def entry(k):
    if "\x04" in k:
        c, t = k.split("\x04", 1)
        return 'msgctxt "%s"\nmsgid "%s"\n' % (c, t)
    return 'msgid "%s"\n' % k

def po_escape(s):
    return s  # the .slint escapes are the .po escapes (\" and \\)

def extract():
    os.makedirs(TR, exist_ok=True)
    s = strings()
    with open(POT, "w", encoding="utf-8") as o:
        o.write('msgid ""\nmsgstr ""\n"Content-Type: text/plain; charset=UTF-8\\n"\n"Project-Id-Version: cheip-shell\\n"\n\n')
        for k, where in s.items():
            o.write("#: %s\n%smsgstr \"\"\n\n" % (" ".join(where[:3]), entry(k)))
    print(len(s), "strings in", os.path.relpath(POT, ROOT))

def read_po(path):
    out, cur, key, ctx = {}, None, None, ""
    for line in open(path, encoding="utf-8"):
        line = line.rstrip("\n")
        if line.startswith("msgctxt "):
            ctx = line[9:-1]
            continue
        if line.startswith("msgid "):
            if ctx:
                line = 'msgid "' + ctx + "\x04" + line[7:]
                ctx = ""
            key, cur = "id", [line[7:-1]]
            mid = cur
        elif line.startswith("msgstr "):
            key, cur = "str", [line[8:-1]]
            out["".join(mid)] = cur
        elif line.startswith('"') and cur is not None:
            cur.append(line[1:-1])
    return {k: "".join(v) for k, v in out.items() if k}

def update():
    s = strings()
    for po in sorted(glob.glob(os.path.join(TR, "*", "LC_MESSAGES", "cheip-shell.po"))):
        lang = po.split(os.sep)[-3]
        old = read_po(po)
        with open(po, "w", encoding="utf-8") as o:
            o.write('msgid ""\nmsgstr ""\n"Content-Type: text/plain; charset=UTF-8\\n"\n"Language: %s\\n"\n\n' % lang)
            for k, where in s.items():
                o.write("#: %s\n%smsgstr \"%s\"\n\n" % (" ".join(where[:3]), entry(k), old.get(k, "")))
        print(lang, "updated")

def check():
    s = strings()
    for po in sorted(glob.glob(os.path.join(TR, "*", "LC_MESSAGES", "cheip-shell.po"))):
        t = read_po(po)
        done = sum(1 for k in s if t.get(k))
        print("%s: %d of %d (%d%%)" % (po.split(os.sep)[-3], done, len(s), 100 * done // max(1, len(s))))

{"mark": mark, "extract": extract, "update": update, "check": check}[sys.argv[1]]()
