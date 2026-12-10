#!/usr/bin/env python3
"""Copy a v2 boot.img with its DTB section replaced by another DTB blob, or by
DTB number N taken from a vendor_boot.img (v3/v4).

usage: swap-dtb.py IN_BOOT_IMG OUT_BOOT_IMG DTB_FILE
       swap-dtb.py IN_BOOT_IMG OUT_BOOT_IMG VENDOR_BOOT_IMG N
"""
import struct
import sys


def vendor_dtbs(path):
    b = open(path, "rb").read()
    assert b[:8] == b"VNDRBOOT"
    page, rsize = struct.unpack_from("<I", b, 12)[0], struct.unpack_from("<I", b, 24)[0]
    o = 28 + 2048
    hsize, dsize = struct.unpack_from("<II", b, o + 20)
    pg = lambda n: (n + page - 1) // page * page
    blob = b[pg(hsize) + pg(rsize):][:dsize]
    i, out = 0, []
    while (i := blob.find(b"\xd0\x0d\xfe\xed", i)) >= 0:
        n = struct.unpack_from(">I", blob, i + 4)[0]
        out.append(blob[i:i + n]); i += n
    return out


def main(src, dst, dtb, n=None):
    new = vendor_dtbs(dtb)[int(n)] if n is not None else open(dtb, "rb").read()
    b = open(src, "rb").read()
    assert b[:8] == b"ANDROID!" and struct.unpack_from("<I", b, 40)[0] == 2
    page = struct.unpack_from("<I", b, 36)[0]
    pg = lambda x: (x + page - 1) // page * page
    ks, rs, ss = (struct.unpack_from("<I", b, o)[0] for o in (8, 16, 24))
    off = page + pg(ks) + pg(rs) + pg(ss)
    hdr = bytearray(b[:page])
    struct.pack_into("<I", hdr, 1648, len(new))
    hdr[576:608] = bytes(32)
    out = bytes(hdr) + b[page:off] + new + bytes(pg(len(new)) - len(new))
    open(dst, "wb").write(out)
    print(f"{dst}: dtb {struct.unpack_from('<I', b, 1648)[0]} -> {len(new)} B")


if __name__ == "__main__":
    main(*sys.argv[1:])
