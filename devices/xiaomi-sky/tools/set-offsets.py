#!/usr/bin/env python3
"""Copy a v2 boot.img with new load addresses for ramdisk and DTB (and
optionally an uncompressed kernel), to test what ABL accepts without a rebuild.

usage: set-offsets.py IN OUT RAMDISK_ADDR DTB_ADDR [--uncompressed]
"""
import struct
import sys
import zlib


def main(src, dst, ramdisk, dtb, *flags):
    b = bytearray(open(src, "rb").read())
    assert b[:8] == b"ANDROID!" and struct.unpack_from("<I", b, 40)[0] == 2, "needs a v2 boot.img"
    page = struct.unpack_from("<I", b, 36)[0]
    pg = lambda n: (n + page - 1) // page * page
    pad = lambda x: x + bytes(pg(len(x)) - len(x))
    ks, rs, ss = (struct.unpack_from("<I", b, o)[0] for o in (8, 16, 24))
    ds = struct.unpack_from("<I", b, 1648)[0]
    o = page
    kernel = bytes(b[o:o + ks]); o += pg(ks)
    rest = bytes(b[o:o + pg(rs) + pg(ss) + pg(ds)])
    if "--uncompressed" in flags:
        kernel = zlib.decompressobj(31).decompress(kernel)
    hdr = b[:page]
    struct.pack_into("<I", hdr, 8, len(kernel))
    struct.pack_into("<I", hdr, 20, int(ramdisk, 0))
    struct.pack_into("<Q", hdr, 1652, int(dtb, 0))
    hdr[576:608] = bytes(32)
    open(dst, "wb").write(bytes(hdr) + pad(kernel) + rest)
    print(f"{dst}: kernel {len(kernel)} B, ramdisk@{int(ramdisk, 0):#x}, dtb@{int(dtb, 0):#x}")


if __name__ == "__main__":
    main(*sys.argv[1:])
