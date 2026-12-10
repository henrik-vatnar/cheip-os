#!/usr/bin/env python3
"""Bring-up probe: copy a v2 boot.img, replacing the kernel with a few
instructions that call PSCI SYSTEM_RESET. The DTB and ramdisk stay the same.

If `fastboot boot` of the result restarts the phone at once, ABL hands over
control and the hang is in the kernel; if it stays black, ABL stops first.

usage: reset-probe.py IN_BOOT_IMG OUT_BOOT_IMG
"""
import struct
import sys

# arm64 Image: branch past the 64-byte header, then:
#   x0 = 0x84000009 (PSCI_SYSTEM_RESET); smc #0; if it returns, hvc #0; spin
CODE = [
    0xD2800120,  # movz x0, #0x9
    0xF2B08000,  # movk x0, #0x8400, lsl #16
    0xD4000003,  # smc  #0
    0xD2800120,  # movz x0, #0x9
    0xF2B08000,  # movk x0, #0x8400, lsl #16
    0xD4000002,  # hvc  #0
    0x14000000,  # b    .
]


def probe_image():
    body = struct.pack("<%dI" % len(CODE), *CODE)
    size = 64 + len(body)
    hdr = struct.pack("<II", 0x14000010, 0)       # code0: b +0x40, code1
    hdr += struct.pack("<QQQ", 0, size, 0xA)      # text_offset, image_size, flags (LE, 4K, anywhere)
    hdr += struct.pack("<QQQ", 0, 0, 0)           # res2..res4
    hdr += struct.pack("<II", 0x644D5241, 0)      # "ARM\x64", res5
    assert len(hdr) == 64
    return hdr + body


def main(src, dst):
    b = open(src, "rb").read()
    assert b[:8] == b"ANDROID!" and struct.unpack_from("<I", b, 40)[0] == 2, "needs a v2 boot.img"
    page = struct.unpack_from("<I", b, 36)[0]
    ks, rs, ss = (struct.unpack_from("<I", b, o)[0] for o in (8, 16, 24))
    ds = struct.unpack_from("<I", b, 1648)[0]
    pg = lambda n: (n + page - 1) // page * page
    pad = lambda x: x + bytes(pg(len(x)) - len(x))
    o = page
    kernel = b[o:o + ks]; o += pg(ks)
    ramdisk = b[o:o + rs]; o += pg(rs)
    second = b[o:o + ss]; o += pg(ss)
    o += pg(struct.unpack_from("<I", b, 1632)[0])  # recovery dtbo (0 for boot)
    dtb = b[o:o + ds]
    k = probe_image()
    hdr = bytearray(b[:page])
    struct.pack_into("<I", hdr, 8, len(k))
    hdr[576:576 + 32] = bytes(32)  # id: stale SHA-1, ABL does not check it
    open(dst, "wb").write(bytes(hdr) + pad(k) + pad(ramdisk) + pad(second) + pad(dtb))
    print(f"{dst}: kernel {ks} -> {len(k)} bytes, ramdisk {rs}, dtb {ds}")


if __name__ == "__main__":
    main(*sys.argv[1:3])
