#!/usr/bin/env python3
"""Copy a v2 boot.img with extra words appended to its kernel command line,
e.g. sky_probe=3, without rebuilding anything. The header's id (a SHA-1 of
the contents) goes stale; ABL does not check it.

usage: set-cmdline.py IN_BOOT_IMG OUT_BOOT_IMG "words to append"
"""
import struct
import sys


def main(src, dst, extra):
    b = bytearray(open(src, "rb").read())
    assert b[:8] == b"ANDROID!" and struct.unpack_from("<I", b, 40)[0] == 2, "needs a v2 boot.img"
    # cmdline: 512 bytes at 64, continued by extra_cmdline: 1024 bytes at 608
    cmd = (b[64:576].split(b"\0")[0] + b[608:1632].split(b"\0")[0]).decode()
    new = (cmd.rstrip() + " " + extra.strip()).encode()
    assert len(new) < 512 + 1024, "command line too long"
    b[64:576] = new[:511].ljust(512, b"\0")
    b[608:1632] = new[511:].ljust(1024, b"\0")
    b[576:608] = bytes(32)
    open(dst, "wb").write(b)
    print(dst, "->", new.decode())


if __name__ == "__main__":
    main(*sys.argv[1:4])
