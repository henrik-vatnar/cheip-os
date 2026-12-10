#!/usr/bin/env python3
"""Make the one-off SD writer boot image: a v2 boot.img whose ramdisk gets
sd-writer.sh appended (as a 2nd, uncompressed cpio, which the kernel unpacks
over the first) and whose cmdline gets rdinit=/sd-writer.sh.

usage: mk-sd-writer.py IN_BOOT_IMG OUT_BOOT_IMG [SCRIPT]
"""
import os
import struct
import sys


def newc(name, data, mode):
    hdr = "070701" + "".join(f"{v:08x}" for v in (
        0, mode, 0, 0, 1, 0, len(data), 0, 0, 0, 0, len(name) + 1, 0))
    out = hdr.encode() + name.encode() + b"\0"
    out += bytes(-len(out) % 4) + data
    return out + bytes(-len(out) % 4)


def cpio(files):
    out = b"".join(newc(n, d, m) for n, d, m in files) + newc("TRAILER!!!", b"", 0)
    return out + bytes(-len(out) % 512)


def build(src, script, rdinit="/sd-writer.sh"):
    assert src[:8] == b"ANDROID!" and struct.unpack_from("<I", src, 40)[0] == 2, "not a v2 boot.img"
    page = struct.unpack_from("<I", src, 36)[0]
    pg = lambda n: (n + page - 1) // page * page
    ks, rs, ss = (struct.unpack_from("<I", src, o)[0] for o in (8, 16, 24))
    rds, ds = struct.unpack_from("<I", src, 1632)[0], struct.unpack_from("<I", src, 1648)[0]
    o = page
    kernel = src[o:o + ks]; o += pg(ks)
    ramdisk = src[o:o + rs]; o += pg(rs)
    second = src[o:o + ss]; o += pg(ss)
    rdtbo = src[o:o + rds]; o += pg(rds)
    dtb = src[o:o + ds]
    assert len(dtb) == ds and dtb[:4] == b"\xd0\x0d\xfe\xed", "dtb not where expected"
    rd = ramdisk + bytes(-len(ramdisk) % 4) + cpio([(rdinit.lstrip("/"), script, 0o100755)])
    hdr = bytearray(src[:page])
    struct.pack_into("<I", hdr, 16, len(rd))
    cmd = hdr[64:576].split(b"\0")[0] + b" rdinit=" + rdinit.encode()
    assert b"rdinit=" not in hdr[64:576].split(b"\0")[0] and len(cmd) < 512, "cmdline"
    hdr[64:576] = cmd + bytes(512 - len(cmd))
    hdr[576:608] = bytes(32)  # id hash no longer matches
    pad = lambda b: b + bytes(pg(len(b)) - len(b))
    return bytes(hdr) + b"".join(pad(x) for x in (kernel, rd, second, rdtbo, dtb))


def selfcheck():
    page = 4096
    hdr = bytearray(page); hdr[:8] = b"ANDROID!"
    k, r, d = b"K" * 5000, b"R" * 100, b"\xd0\x0d\xfe\xed" + b"D" * 60
    for off, v in ((8, len(k)), (16, len(r)), (36, page), (40, 2), (1648, len(d))):
        struct.pack_into("<I", hdr, off, v)
    hdr[64:70] = b"a=1 b2"
    out = build(bytes(hdr) + k + bytes(3192) + r + bytes(3996) + d + bytes(4032), b"#!x\n")
    rs = struct.unpack_from("<I", out, 16)[0]
    assert out[64:576].split(b"\0")[0] == b"a=1 b2 rdinit=/sd-writer.sh"
    rd = out[3 * page:3 * page + rs]  # header page + 2 kernel pages
    assert rd[:100] == r and rd[100:106] == b"070701" and b"sd-writer.sh\0" in rd and rd.endswith(bytes(4))
    o = 3 * page + (rs + page - 1) // page * page
    assert out[o:o + len(d)] == d and len(out) % page == 0


if __name__ == "__main__":
    selfcheck()
    src, dst = sys.argv[1], sys.argv[2]
    script = sys.argv[3] if len(sys.argv) > 3 else os.path.join(os.path.dirname(__file__), "sd-writer.sh")
    data = open(script, "rb").read().replace(b"\r\n", b"\n")
    open(dst, "wb").write(build(open(src, "rb").read(), data))
    print(f"{dst} written (cmdline + rdinit=/sd-writer.sh)")
