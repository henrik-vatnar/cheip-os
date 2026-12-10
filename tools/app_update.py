#!/usr/bin/env python3
"""A new version of one Cheip app, ready to release on its own.

Usage: app_update.py APP VERSION "what is new"
Sets the app's version and notes in shell/apps.json, raises RELEASE by one,
marks the release as "apps only" (RELEASE_KIND) and adds its lines to
CHANGELOG.md. Prints the new release number.
"""
import json
import re
import sys

app, ver, new = sys.argv[1], sys.argv[2].strip(), sys.argv[3].strip()
if not re.fullmatch(r"\d+(\.\d+){1,2}", ver):
    sys.exit(f"version must look like 1.2 or 1.2.3, not {ver!r}")
if not new:
    sys.exit("say what is new, in one line")

path = "shell/apps.json"
text = open(path, encoding="utf-8").read()
apps = json.loads(text)
if app not in apps:
    sys.exit(f"no app called {app!r}; the apps are: {', '.join(sorted(apps))}")
num = lambda v: [int(x) for x in v.split(".")]
old = apps[app]["version"]
if num(ver) <= num(old):
    sys.exit(f"{app} is at {old} already: the new version must be higher")

# one line per app in the file: only that line changes
entry = dict(apps[app], version=ver, new=new)
line = f'  "{app}": ' + json.dumps(entry, ensure_ascii=False)
pat = re.compile(r'^  "' + re.escape(app) + r'": \{.*\}(,?)$', re.M)
if not pat.search(text):
    sys.exit(f"could not find the line of {app} in {path}")
text = pat.sub(lambda m: line + m.group(1), text, count=1)
json.loads(text)
open(path, "w", encoding="utf-8").write(text)

rel = open("RELEASE").read().strip()
parts = rel.split(".")
parts[-1] = str(int(parts[-1]) + 1)
rel = ".".join(parts)
open("RELEASE", "w").write(rel + "\n")
open("RELEASE_KIND", "w").write(f"apps {rel}\n")

names = {"2048": "2048"}
name = names.get(app, app.capitalize())
log = open("CHANGELOG.md", encoding="utf-8").read()
head, sep, rest = log.partition("\n## ")
open("CHANGELOG.md", "w", encoding="utf-8").write(f"{head}\n## {rel}\n- {name} {ver}: {new}\n{sep}{rest}")
print(rel)
