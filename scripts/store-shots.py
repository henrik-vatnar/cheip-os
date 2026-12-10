#!/usr/bin/env python3
"""Store pictures of the Cheip apps, from the shell's own screenshots.

Usage: store-shots.py OUT SHOTDIR...   (SHOTDIR: cheip-screens output folders)
Writes OUT/<app>-<n>.jpg at 360x640, the size the Store page shows.
"""
import glob
import os
import sys

from PIL import Image

SHOTS = {
    "phone": ["telefono", "telefono-recenti", "chiamata"],
    "messages": ["messaggi", "conversazione", "messages-new"],
    "browser": ["browser-tabs", "browser-menu", "browser-address"],
    "camera": ["app-camera"],
    "files": ["files", "gallery", "music-player"],
    "calendar": ["app-calendar", "calendar-edit", "calendar-empty-day"],
    "notes": ["note", "app-notes"],
    "clock": ["app-clock"],
    "calculator": ["calcolatrice"],
    "settings": ["impostazioni", "settings-battery", "settings-style"],
    "store": ["store-apps", "store-detail", "store-linux"],
    "detox": ["detox-app", "detox-home-0", "detox-night"],
    "2048": ["2048", "2048-move"],
    "tower": ["tower", "tower-start"],
    "weather": ["weather"],
    "music": ["music", "now-playing"],
    "radio": ["radio"],
    "mail": ["mail", "mail-read", "mail-compose"],
    "novagram": ["novagram", "novagram-chat", "novagram-login"],
}

out, dirs = sys.argv[1], sys.argv[2:]
os.makedirs(out, exist_ok=True)
for f in glob.glob(os.path.join(out, "*.jpg")):
    os.remove(f)
for app, names in SHOTS.items():
    n = 0
    for name in names:
        found = [p for d in dirs for p in glob.glob(os.path.join(d, f"[0-9][0-9]-{name}.png"))]
        if not found:
            print(f"missing: {app} {name}")
            continue
        im = Image.open(found[0]).convert("RGB").resize((360, 640), Image.LANCZOS)
        im.save(os.path.join(out, f"{app}-{n}.jpg"), quality=78, optimize=True)
        n += 1
print(f"{len(glob.glob(os.path.join(out, '*.jpg')))} pictures in {out}")
