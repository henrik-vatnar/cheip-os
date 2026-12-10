#!/usr/bin/env python3
"""Checks nitrogen_isp.c against plain numpy:  test-isp.py <library built here>"""
import ctypes, sys
import numpy as np

isp = ctypes.CDLL(sys.argv[1])
P = lambda a: a.ctypes.data_as(ctypes.c_void_p)
W, H, STRIDE = 64, 48, 88                       # stride has padding, as the receiver's
gamma = (np.arange(4096) >> 4).astype(np.uint8)
ident = (np.eye(3) * 4095 / 959 * 1024).astype(np.int32)

def pack(img):
    out = np.zeros((H, STRIDE), np.uint8)
    q = img.reshape(H, W // 4, 4)
    out[:, :W * 5 // 4] = np.dstack((q >> 2, (q & 3) @ np.array([1, 4, 16, 64]))).reshape(H, -1)
    return out.tobytes()

def bayer(r, g, b, y=slice(None), x=slice(None)):
    img = np.empty((H, W), np.uint16)
    img[0::2, 0::2] = g; img[1::2, 1::2] = g; img[0::2, 1::2] = r; img[1::2, 0::2] = b
    return img

def expect(v):
    return int(gamma[int((v - 64) * int(ident[0, 0]) >> 10)])

# unpacking
img = np.random.RandomState(1).randint(0, 1024, (H, W)).astype(np.uint16)
back = np.empty((H, W), np.uint16)
isp.isp_unpack(pack(img), STRIDE, W, H, P(back))
assert (back == img).all(), "unpack"

# a flat colour stays that colour, in both programs
img = bayer(600, 400, 200)
want = [expect(600), expect(400), expect(200)]
for rot in (1, 3):
    out = np.empty((W // 2, H // 2, 3), np.uint8)
    isp.isp_preview(pack(img), STRIDE, W, H, P(ident), P(gamma), 64, rot, 0, P(out), 0, H // 2)
    assert (np.abs(out.astype(int) - want) <= 1).all(), ("preview colour", out[0, 0], want)
    total = img * 3
    full = np.empty((W, H, 3), np.uint8)
    isp.isp_photo(P(total), 3, W, H, P(ident), P(gamma), 64, rot, P(full), 0, H)
    assert (np.abs(full.astype(int) - want) <= 1).all(), ("photo colour", full[0, 0], full[5, 5], want)

# turning and mirroring, as numpy does it
img = np.full((H, W), 64, np.uint16)
img[4:12, 6:20] = 1023
for rot in (1, 3):
    for mirror in (0, 1):
        out = np.empty((W // 2, H // 2, 3), np.uint8)
        isp.isp_preview(pack(img), STRIDE, W, H, P(ident), P(gamma), 64, rot, mirror, P(out), 0, 5)
        isp.isp_preview(pack(img), STRIDE, W, H, P(ident), P(gamma), 64, rot, mirror, P(out), 5, H // 2)
        ref = np.rot90((img[0::2, 1::2] > 500), rot)
        if mirror:
            ref = ref[:, ::-1]
        assert ((out[:, :, 0] > 128) == ref).all(), ("preview turn", rot, mirror)
    full = np.empty((W, H, 3), np.uint8)
    isp.isp_photo(P(img), 1, W, H, P(ident), P(gamma), 64, rot, P(full), 0, 7)
    isp.isp_photo(P(img), 1, W, H, P(ident), P(gamma), 64, rot, P(full), 7, H)
    ref = np.rot90(img > 500, rot)
    assert ((full[:, :, 1] > 128) == ref).mean() > 0.99, ("photo turn", rot)

# adding frames: a moved frame is put back, a moving thing leaves no ghost
a = (np.random.RandomState(2).randint(0, 1024, (H, W))).astype(np.uint16)
moved = np.roll(a, (2, 4), (0, 1))
total = a.copy()
isp.isp_add(P(a), P(moved), W, H, 4, 2, P(total))
assert (total[:-2, :-4] == 2 * a[:-2, :-4]).all(), "aligned add"
other = np.full((H, W), 900, np.uint16)
flat = np.full((H, W), 100, np.uint16)
total = flat.copy()
isp.isp_add(P(flat), P(other), W, H, 0, 0, P(total))
assert (total == 200).all(), "ghost"
print("nitrogen_isp: all checks passed")
