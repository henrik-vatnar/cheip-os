#!/usr/bin/env python3
"""Bring-up probe: copy a v2 boot.img whose arm64 kernel powers the phone off
(PSCI SYSTEM_OFF) at its very first branch, before any kernel code runs.

The stub goes into the PE/COFF header at 0x40, which only the EFI stub uses,
and code1 (the branch to primary_entry) is pointed at it. Size, compression
and placement stay as they were, so a power-off proves ABL starts this exact
kernel; a restart means it never gets there.

usage: entry-probe.py IN_BOOT_IMG OUT_BOOT_IMG
"""
import gzip
import struct
import sys
import zlib

STUB = [
    0xD2800100,  # movz x0, #0x8
    0xF2B08000,  # movk x0, #0x8400, lsl #16   -> PSCI_SYSTEM_OFF
    0xD4000003,  # smc  #0
    0xD2800100,  # movz x0, #0x8
    0xF2B08000,  # movk x0, #0x8400, lsl #16
    0xD4000002,  # hvc  #0
    0x14000000,  # b    .
]


def main(src, dst):
    b = bytearray(open(src, "rb").read())
    assert b[:8] == b"ANDROID!" and struct.unpack_from("<I", b, 40)[0] == 2, "needs a v2 boot.img"
    page = struct.unpack_from("<I", b, 36)[0]
    pg = lambda n: (n + page - 1) // page * page
    pad = lambda x: x + bytes(pg(len(x)) - len(x))
    ks = struct.unpack_from("<I", b, 8)[0]
    gz = bytes(b[page:page + ks])
    img = bytearray(zlib.decompressobj(31).decompress(gz))
    assert img[0x38:0x3c] == b"ARM\x64", "not an arm64 Image"
    code1 = struct.unpack_from("<I", img, 4)[0]
    assert code1 >> 26 == 0b000101, f"code1 is not a branch: {code1:#x}"
    img[0x40:0x40 + 4 * len(STUB)] = struct.pack("<%dI" % len(STUB), *STUB)
    struct.pack_into("<I", img, 4, 0x14000000 | ((0x40 - 4) // 4))  # b 0x40
    newgz = gzip.compress(bytes(img), 9, mtime=0)
    rest = bytes(b[page + pg(ks):])
    hdr = bytearray(b[:page])
    struct.pack_into("<I", hdr, 8, len(newgz))
    hdr[576:608] = bytes(32)
    open(dst, "wb").write(bytes(hdr) + pad(newgz) + rest)
    print(f"{dst}: code1 {code1:#010x} -> b 0x40 (SYSTEM_OFF stub), kernel {ks} -> {len(newgz)} B")


if __name__ == "__main__":
    main(*sys.argv[1:3])
