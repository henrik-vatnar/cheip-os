#!/usr/bin/env python3
"""Reads Telegram Desktop's lib_tgcalls.cmake and writes the tgcalls files to
build for Linux (no Android, no Apple) as a CMake list: sources.cmake"""
import re, sys
cmake, tgdir, out = sys.argv[1], sys.argv[2], sys.argv[3]
text = open(cmake).read()
blocks = re.findall(r"nice_target_sources\(lib_tgcalls \$\{(\w+)\}([^)]*)\)", text)
files = []
for base, body in blocks:
    root = {"tgcalls_loc": tgdir + "/tgcalls", "tgcalls_dir": tgdir}.get(base)
    if base == "tgcalls_dir":
        continue
    for line in body.split("\n"):
        f = line.strip()
        if not f or f.startswith("#") or f == "PRIVATE":
            continue
        if f.endswith((".cpp", ".cc")) and not f.startswith(("platform/android", "platform/darwin")):
            files.append(root + "/" + f)
# the broadcast parts live under macos/Sources in the tgcalls tree
for m in re.finditer(r"nice_target_sources\(lib_tgcalls \$\{tgcalls_dir\}/macos/Sources\s*PRIVATE([^)]*)\)", text):
    for f in m.group(1).split():
        if f.endswith(".cpp"):
            files.append(tgdir + "/macos/Sources/" + f)
open(out, "w").write("set(TGCALLS_DIR %s)\nset(TGCALLS_SOURCES\n%s\n)\n" % (tgdir, "\n".join("    " + f for f in files)))
print(len(files), "files")
