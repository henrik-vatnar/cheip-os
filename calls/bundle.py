#!/usr/bin/env python3
"""cheip-calls and every library it needs from the sysroot, except the ones
every phone has (musl, the C++ runtime): bundle.py PROGRAM SYSROOT OUTDIR

Each bundled library gets a private name (cheip-libfoo.so.1, soname and
NEEDED entries too). Otherwise the cheip-shell package would announce that
it provides so:libglib-2.0.so.0 and friends, and apk refuses to build a
system where two packages claim the same library."""
import os, shutil, subprocess, sys
prog, root, out = sys.argv[1:4]
PRE = "cheip-"
SKIP = ("ld-musl", "libc.musl", "libc.so", "libstdc++", "libgcc_s", "libm.so", "libpthread", "libdl.so", "librt.so")
lib_out = os.path.join(out, "cheip-calls.lib")
os.makedirs(lib_out, exist_ok=True)
shutil.copy(prog, os.path.join(out, "cheip-calls"))
# the program looks for its libraries in the folder next to it
subprocess.run(["patchelf", "--set-rpath", "$ORIGIN/cheip-calls.lib", os.path.join(out, "cheip-calls")], check=True)

def needed(path):
    r = subprocess.run(["llvm-readelf", "-d", path], capture_output=True, text=True).stdout
    return [l.split("[")[1].split("]")[0] for l in r.splitlines() if "(NEEDED)" in l]

def find(name):
    for d in ("usr/lib", "lib", "usr/lib/pulseaudio"):
        p = os.path.join(root, d, name)
        if os.path.exists(p):
            return p
    return None

todo, seen, missing = [prog], set(), []
while todo:
    for n in needed(todo.pop()):
        if n in seen or n.startswith(SKIP):
            continue
        seen.add(n)
        p = find(n)
        if p is None:
            missing.append(n)
            continue
        real = os.path.realpath(p)
        shutil.copy(real, os.path.join(lib_out, PRE + n))
        subprocess.run(["llvm-strip", "--strip-unneeded", os.path.join(lib_out, PRE + n)])
        # each library finds its own next to it, whichever loads it
        subprocess.run(["patchelf", "--set-rpath", "$ORIGIN", os.path.join(lib_out, PRE + n)], check=True)
        subprocess.run(["patchelf", "--set-soname", PRE + n, os.path.join(lib_out, PRE + n)], check=True)
        todo.append(real)

# every reference to a bundled library points to its private name
files = [os.path.join(out, "cheip-calls")] + [os.path.join(lib_out, f) for f in os.listdir(lib_out)]
for f in files:
    args = []
    for n in needed(f):
        if not n.startswith(PRE) and os.path.exists(os.path.join(lib_out, PRE + n)):
            args += ["--replace-needed", n, PRE + n]
    if args:
        subprocess.run(["patchelf"] + args + [f], check=True)
left = [n for f in files for n in needed(f) if not n.startswith(PRE) and not n.startswith(SKIP)]
if left:
    print("not renamed:", " ".join(sorted(set(left))))
size = sum(os.path.getsize(os.path.join(lib_out, f)) for f in os.listdir(lib_out))
print(len(seen), "libraries,", size // 1024 // 1024, "MB")
if missing:
    print("not found:", " ".join(missing))
