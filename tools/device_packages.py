#!/usr/bin/env python3
"""A device's own package: cheip-device-<codename>.

The settings and fixes only one device needs go in a package named
cheip-device-<codename>, written by its maintainer as an APKBUILD somewhere in
devices/<codename>/. The release builds it in a job without the signing key,
then checks and signs the result here. A device package can never be taken for
another package: its name is fixed by the folder it comes from.

  device_packages.py list                 codename, arch, APKBUILD folder (one per line)
  device_packages.py check                the same rules as text, for the device check
  device_packages.py unsign IN.apk OUT.apk CODENAME
                                          drop the build job's signature, after
                                          checking the package is what it says
"""
import glob
import io
import json
import os
import re
import sys
import tarfile
import zlib

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
ARCHES = ("armv7", "aarch64")


def var(text, name):
    m = re.search(r'^%s=(?:"([^"]*)"|\'([^\']*)\'|(\S*))' % name, text, re.M)
    return (m.group(1) or m.group(2) or m.group(3) or "").strip() if m else ""


def devices():
    """(codename, arch, APKBUILD folder or None, problems)"""
    out = []
    for folder in sorted(glob.glob(os.path.join(ROOT, "devices", "*", ""))):
        code = os.path.basename(folder.rstrip("/"))
        try:
            info = json.load(open(os.path.join(folder, "device.json")))
        except (OSError, ValueError):
            continue
        want, found, bad = "cheip-device-" + code, None, []
        for f in sorted(glob.glob(os.path.join(folder, "**", "APKBUILD"), recursive=True)):
            text = open(f, errors="replace").read()
            name = var(text, "pkgname")
            if name == want:
                if found:
                    bad.append("two APKBUILDs are named " + want)
                found = os.path.dirname(f)
                if var(text, "provides") or var(text, "replaces"):
                    bad.append(want + ": no provides= or replaces=, a device package stands for itself only")
                if re.search(r"^subpackages=", text, re.M) and var(text, "subpackages"):
                    bad.append(want + ": no subpackages")
            elif name.startswith("cheip-") :
                bad.append(f"{os.path.relpath(f, ROOT)}: a package starting with cheip- must be named {want}")
        out.append((code, info.get("arch"), found, bad))
    return out


def first_header(block, src):
    """abuild may put a POSIX extended header with timestamps before the file."""
    if block[156:157] != tarfile.XHDTYPE:
        return block
    try:
        with tarfile.open(fileobj=io.BytesIO(block), mode="r:") as archive:
            member = archive.next()
            if member is None or not member.isreg() or member.pax_headers.keys() - {"atime", "ctime", "mtime"}:
                raise SystemExit(f"{src}: expected a regular file with timestamp headers only")
            # Keep checking the actual file header, just like a non-PAX build.
            return block[member.offset_data - tarfile.BLOCKSIZE:]
    except tarfile.TarError as err:
        raise SystemExit(f"{src}: invalid package header: {err}") from err


def unsign(src, dst, code):
    """An .apk is three gzip streams: signature, control, data. Keep the last
    two, after reading the name from the control one"""
    data = open(src, "rb").read()
    d = zlib.decompressobj(31)
    first = first_header(d.decompress(data), src)
    rest = d.unused_data
    if not first[:100].rstrip(b"\0").startswith(b".SIGN."):
        raise SystemExit(f"{src}: no signature stream at the start")
    d2 = zlib.decompressobj(31)
    control = first_header(d2.decompress(rest), src)
    if control[:100].rstrip(b"\0") != b".PKGINFO":
        raise SystemExit(f"{src}: no .PKGINFO after the signature")
    size = int(control[124:136].rstrip(b"\0 ") or b"0", 8)
    info = control[512:512 + size].decode("utf-8", "replace")
    fields = [l.split(" = ", 1) for l in info.splitlines() if " = " in l]
    get = lambda k: [v for kk, v in fields if kk == k]
    want = "cheip-device-" + code
    if get("pkgname") != [want]:
        raise SystemExit(f"{src}: pkgname is {get('pkgname')}, not {want}")
    for k in ("provides", "replaces", "install_if", "triggers"):
        if get(k):
            raise SystemExit(f"{src}: {k} is not allowed in a device package")
    if get("origin") not in ([], [want]):
        raise SystemExit(f"{src}: origin is {get('origin')}")
    open(dst, "wb").write(rest)
    print(f"{want} {get('pkgver')[0]} ({get('arch')[0]}): checked, signature dropped")


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""
    if cmd == "list":
        for code, arch, folder, bad in devices():
            if folder and not bad and arch in ARCHES:
                print(code, arch, os.path.relpath(folder, ROOT))
    elif cmd == "check":
        fail = False
        for code, arch, folder, bad in devices():
            for b in bad:
                print(f"devices/{code}: {b}")
                fail = True
        sys.exit(1 if fail else 0)
    elif cmd == "unsign" and len(sys.argv) == 5:
        unsign(sys.argv[2], sys.argv[3], sys.argv[4])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
