#!/usr/bin/env python3
"""Checks a device folder before it joins Cheip OS.

    python3 tools/device_check.py devices/<codename>

Exit 0 when the folder is complete, 1 with the list of problems otherwise.
"""
import json
import os
import re
import sys

STATUSES = {"port", "preview", "ready"}
NEEDED = ["name", "codename", "arch", "status", "maintainer", "works", "missing", "install"]


def check(path):
    errs = []
    codename = os.path.basename(os.path.normpath(path))
    f = os.path.join(path, "device.json")
    try:
        d = json.load(open(f))
    except Exception as e:
        return [f"{f}: {e}"]
    for k in NEEDED:
        if k not in d:
            errs.append(f"device.json: '{k}' is missing")
    if d.get("codename") != codename:
        errs.append(f"device.json: codename '{d.get('codename')}' is not the folder name '{codename}'")
    if d.get("arch") not in ("armv6", "armv7", "aarch64"):
        errs.append("device.json: arch must be armv6, armv7 or aarch64")
    if d.get("status") not in STATUSES:
        errs.append(f"device.json: status must be one of {sorted(STATUSES)}")
    if not re.fullmatch(r"[A-Za-z0-9-]+", str(d.get("maintainer", ""))):
        errs.append("device.json: maintainer must be a GitHub user name")
    if "tested" in d and not re.fullmatch(r"\d+\.\d+\.\d+", str(d["tested"])):
        errs.append("device.json: tested must be a version like 0.6.22")
    # nothing that could carry a signing key or run in the release outside its folder
    for root, _, files in os.walk(path):
        for n in files:
            if n.endswith((".rsa", ".pem", ".key")) and not n.endswith(".pub"):
                errs.append(f"{os.path.join(root, n)}: private keys never go in the repository")
    # the device's own package has one name; nothing else may start with cheip-
    want = "cheip-device-" + codename
    for root, _, files in os.walk(path):
        if "APKBUILD" in files:
            text = open(os.path.join(root, "APKBUILD"), errors="replace").read()
            m = re.search(r'^pkgname=["\']?([^"\'\s]*)', text, re.M)
            name = m.group(1) if m else ""
            rel = os.path.relpath(os.path.join(root, "APKBUILD"), path)
            if name.startswith("cheip-") and name != want:
                errs.append(f"{rel}: a package starting with cheip- must be named {want}")
            if name == want and re.search(r'^(provides|replaces|subpackages)=["\']?[^"\'\s]', text, re.M):
                errs.append(f"{rel}: {want} has no provides=, replaces= or subpackages=")
    # install steps: the form the installer shows
    inst = os.path.join(path, "install.json")
    if os.path.isfile(inst) and os.path.getsize(inst):
        try:
            j = json.load(open(inst))
            ms = j.get("methods")
            if isinstance(ms, dict):
                for k, m in ms.items():
                    if not (isinstance(m, dict) and isinstance(m.get("steps"), list) and m["steps"]):
                        errs.append(f"install.json: method '{k}' needs a list of steps (title, body)")
            elif not (isinstance(j.get("before"), list) or isinstance(j.get("after"), list)):
                errs.append("install.json: needs 'methods' (see docs/OFFICIAL-PORTS.md)")
        except Exception as e:
            errs.append(f"install.json: {e}")
    kdir = os.path.join(path, "kernel")
    if os.path.isdir(kdir):
        for n in sorted(os.listdir(kdir)):
            if n.endswith(".patch") and not re.match(r"\d{4}-", n):
                errs.append(f"kernel/{n}: patches are numbered, like 0001-what-it-does.patch")
    return errs


def main():
    paths = sys.argv[1:] or [os.path.join("devices", d) for d in sorted(os.listdir("devices")) if os.path.isdir(os.path.join("devices", d))]
    bad = 0
    for p in paths:
        errs = check(p)
        print(f"{p}: {'ok' if not errs else 'problems'}")
        for e in errs:
            print("  - " + e)
        bad += bool(errs)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
