#!/usr/bin/env python3
"""Autofocus for the rear camera of the Mi MAX 3.

    nitrogen_focus.py setup     (once, as root: see setup() below)
    from nitrogen_focus import AutoFocus   (used by cheip-camera)

The lens is moved by a small motor driver on the rear camera's I2C bus,
powered through GPIO 50 (the stock device tree's "cam_actuator_regulator").
Xiaomi fitted one of two chips, AK7374 or BU64748, so the one that answers is
used. Their addresses and start-up writes (and the BU64748's program) are
read on the phone from its own vendor partition: nothing from the vendor is
shipped with Cheip OS. Any failure only switches autofocus off.
"""
import ctypes, fcntl, glob, json, os, struct, subprocess, sys, time

import numpy as np

FW = "/lib/firmware/qcom/nitrogen"
CONFIG = f"{FW}/focus.json"
PROG = f"{FW}/focus.prog"
VAF_GPIO = 50
POS_MAX = 1023              # both chips take 10-bit positions

def log(text):
    print(f"focus: {text}", file=sys.stderr, flush=True)

# --- settings from the phone's vendor partition --------------------------

def read_actuator(data):
    """The fields we need from a Qualcomm libactuator_*.so: its .data section
    is one parameter block."""
    shoff, = struct.unpack_from("<I", data, 0x20)
    shentsize, shnum, shstrndx = struct.unpack_from("<3H", data, 0x2e)
    sections = [struct.unpack_from("<10I", data, shoff + i * shentsize) for i in range(shnum)]
    names = sections[shstrndx][4]
    base = next(s[4] for s in sections if data[names + s[0]:].startswith(b".data\0"))
    u = lambda at: struct.unpack_from("<I", data, base + at)[0]
    count = u(0x160)
    chip = dict(addr=u(0x84) >> 1, reg=u(0xa8), shift=u(0xac), init=[], prog_reg=None)
    if data[:4] != b"\x7fELF" or u(0x98) != 10 or not 0 < count <= 8 or not 0x08 <= chip["addr"] < 0x78:
        raise ValueError("unknown actuator library layout")
    for i in range(count):
        reg, reg_len, val, val_len, _, delay = struct.unpack_from("<6I", data, base + 0x164 + 24 * i)
        chip["init"].append((reg, reg_len, val, val_len, delay))
    chip["prog_reg"] = u(0x2e74) or None
    return chip

def setup():
    if os.path.exists(CONFIG):
        return
    dev = None
    for u in glob.glob("/sys/class/block/*/uevent"):
        info = dict(l.split("=", 1) for l in open(u).read().split())
        if info.get("PARTNAME") == "vendor":
            dev = "/dev/" + info["DEVNAME"]
    if not dev:
        raise RuntimeError("no vendor partition")
    mnt = "/run/nitrogen-focus"
    os.makedirs(mnt, exist_ok=True)
    os.makedirs(FW, exist_ok=True)
    subprocess.run(["mount", "-t", "ext4", "-o", "ro,noload", dev, mnt], check=True)
    chips = []
    try:
        for name in ("ak7374_ofilm", "bu64748gwz_ofilm"):
            try:
                with open(f"{mnt}/lib/libactuator_nitrogen_{name}.so", "rb") as f:
                    chip = read_actuator(f.read())
                chip["name"] = name.split("_")[0]
                if chip["name"].startswith("bu"):
                    # the program is the same file for both module makers
                    with open(f"{mnt}/firmware/nitrogen_{name}.prog", "rb") as f:
                        prog = f.read()
                    with open(PROG, "wb") as f:
                        f.write(prog)
                else:
                    chip["prog_reg"] = None
                chips.append(chip)
            except Exception as e:
                log(f"{name}: {e}")
    finally:
        subprocess.run(["umount", mnt])
    if not chips:
        raise RuntimeError("no focus motor settings on the vendor partition")
    with open(CONFIG + ".tmp", "w") as f:
        json.dump(chips, f)
    os.replace(CONFIG + ".tmp", CONFIG)

# --- hardware --------------------------------------------------------------

class Power:
    """GPIO 50 of the main pin controller, through the GPIO character device."""
    def __init__(self):
        self.fd = None
        for path in sorted(glob.glob("/dev/gpiochip*")):
            chip = os.open(path, os.O_RDWR)
            try:
                info = bytearray(68)
                fcntl.ioctl(chip, 0x8044b401, info)             # chip info
                label = bytes(info[32:64]).rstrip(b"\0")
                if not label.endswith(b".pinctrl") or struct.unpack_from("<I", info, 64)[0] < 100:
                    continue
                req = bytearray(592)                            # gpio_v2_line_request
                struct.pack_into("<I", req, 0, VAF_GPIO)
                req[256:256 + 5] = b"focus"
                struct.pack_into("<Q", req, 288, 1 << 3)        # output
                struct.pack_into("<I", req, 560, 1)             # one line
                fcntl.ioctl(chip, 0xc250b407, req)
                self.fd = struct.unpack_from("<i", req, 588)[0]
                return
            finally:
                os.close(chip)
        raise RuntimeError("no GPIO controller")

    def set(self, on):
        fcntl.ioctl(self.fd, 0xc010b40f, struct.pack("<QQ", int(on), 1))

    def close(self):
        self.set(False)
        os.close(self.fd)

class Msg(ctypes.Structure):
    _fields_ = [("addr", ctypes.c_uint16), ("flags", ctypes.c_uint16),
                ("len", ctypes.c_uint16), ("buf", ctypes.c_void_p)]

class Rdwr(ctypes.Structure):
    _fields_ = [("msgs", ctypes.POINTER(Msg)), ("nmsgs", ctypes.c_uint32)]

class Motor:
    def __init__(self, bus):
        with open(CONFIG) as f:
            chips = json.load(f)
        self.fd = os.open(f"/dev/i2c-{bus}", os.O_RDWR)
        self.power, self.pos = None, 0
        try:
            self.power = Power()
            self.power.set(True)
            time.sleep(0.02)
            self.chip = next((c for c in chips if self.answers(c)), None)
            if not self.chip:
                raise RuntimeError("no focus motor answers on the camera bus")
            log(f"{self.chip['name']} at 0x{self.chip['addr']:02x}")
            self.start()
        except BaseException:
            self.release()
            raise

    def transfer(self, addr, data, read=0):
        out = ctypes.create_string_buffer(data, len(data))
        msgs = [Msg(addr, 0, len(data), ctypes.cast(out, ctypes.c_void_p))]
        if read:
            back = ctypes.create_string_buffer(read)
            msgs.append(Msg(addr, 1, read, ctypes.cast(back, ctypes.c_void_p)))
        array = (Msg * len(msgs))(*msgs)
        fcntl.ioctl(self.fd, 0x0707, Rdwr(array, len(msgs)))    # I2C_RDWR

    def answers(self, chip):
        reg, reg_len = chip["init"][0][:2]
        try:
            self.transfer(chip["addr"], reg.to_bytes(reg_len, "big"), read=1)
            return True
        except OSError:
            return False

    def write(self, reg, reg_len, val, val_len, delay=0):
        self.transfer(self.chip["addr"], reg.to_bytes(reg_len, "big") + val.to_bytes(val_len, "big"))
        if delay:
            time.sleep(delay / 1000)

    def start(self):
        if self.chip["prog_reg"]:
            with open(PROG, "rb") as f:
                prog = f.read()
            # 8 bytes a time: the camera I2C controller takes short writes only
            for at in range(0, len(prog), 8):
                self.transfer(self.chip["addr"], bytes([self.chip["prog_reg"]]) + prog[at:at + 8])
            # then, as Xiaomi's GPL kernel does (msm_actuator_download)
            self.write(0x8c, 1, 0x01, 1)
            self.write(0x8430, 2, 0x0d00, 2)
        for entry in self.chip["init"]:
            self.write(*entry)
        self.position(0)

    def position(self, pos):
        self.write(self.chip["reg"], 1, pos << self.chip["shift"], 2)

    def move(self, pos):
        """In small steps, so the lens does not hit its end stops."""
        pos = max(0, min(POS_MAX, int(pos)))
        while self.pos != pos:
            self.pos += max(-96, min(96, pos - self.pos))
            self.position(self.pos)
            if self.pos != pos:
                time.sleep(0.003)

    def release(self):
        if self.power:
            self.power.close()
        os.close(self.fd)

    def close(self):
        try:
            self.move(0)
        finally:
            self.release()

# --- contrast autofocus ------------------------------------------------------

def sharpness(data, stride, width, height):
    """Differences between neighbouring green pixels in the middle of a packed
    10-bit GRBG frame, relative to its brightness."""
    a = np.frombuffer(data, np.uint8).reshape(height, stride)
    rows = a[(height * 3 // 8) & ~1:height * 5 // 8:2]
    left, right = width * 3 // 8 // 4 * 5, width * 5 // 8 // 4 * 5
    g = rows[:, left:right:5].astype(np.int32), rows[:, left + 2:right:5].astype(np.int32)
    green = np.stack(g, axis=2).reshape(rows.shape[0], -1)     # every second pixel
    level = max(float(green.mean()) - 16, 4.0)
    dx = np.diff(green, axis=1).astype(np.float32)
    dy = np.diff(green, axis=0).astype(np.float32)
    return float((dx * dx).mean() + (dy * dy).mean()) / (level * level), level

class AutoFocus:
    """Feed it every frame. It sweeps the lens when the camera starts and again
    when the picture has changed and then held still."""
    WARMUP = 9          # frames for the exposure to settle
    SKIP = 2            # frames to drop after a lens move (they are older)

    def __init__(self, subdev_name, width, height):
        self.width, self.height = width, height
        bus = int(subdev_name.split()[-1].split("-")[0])      # "rear 1-0010"
        self.bus, self.motor = bus, None
        self.search, self.wait, self.busy = None, self.WARMUP, False
        self.ref, self.last, self.changed = None, None, 0
        self.failed = not os.path.exists(CONFIG)

    def sweep(self):
        """Coarse over the whole travel, then twice finer around the best.
        Yields positions, receives their sharpness, returns the best."""
        scores = {}
        for pos in range(0, POS_MAX + 1, 128):
            scores[pos] = yield pos
        for step in (48, 20):
            best = max(scores, key=scores.get)
            for pos in (best - step, best + step):
                if 0 <= pos <= POS_MAX and pos not in scores:
                    scores[pos] = yield pos
        best = max(scores, key=scores.get)
        log("sharpness " + " ".join(f"{p}:{scores[p] * 1000:.2f}" for p in sorted(scores)))
        log(f"best position {best}")
        return best

    def frame(self, data, stride):
        if self.failed:
            return
        try:
            self.step(data, stride)
        except Exception as e:
            log(f"off: {e}")
            self.failed, self.busy = True, False

    def step(self, data, stride):
        if self.wait:
            self.wait -= 1
            return
        score, level = sharpness(data, stride, self.width, self.height)
        if self.search:
            try:
                self.motor.move(self.search.send(score))
                self.wait = self.SKIP
            except StopIteration as done:
                self.motor.move(done.value)
                self.wait = self.SKIP
                self.search, self.busy, self.ref = None, False, None
        elif self.motor is None:
            # only now: the sensor is streaming, so the camera bus has power
            self.motor = Motor(self.bus)
            self.begin()
        elif self.ref is None:
            self.ref, self.last, self.changed = (score, level), (score, level), 0
        else:
            differs = lambda a, b, s: abs(a[0] - b[0]) > s * b[0] or abs(a[1] - b[1]) > s * b[1]
            now = (score, level)
            if differs(now, self.ref, 0.4):
                self.changed = self.changed + 1 if not differs(now, self.last, 0.15) else 1
            else:
                self.changed = 0
            self.last = now
            if self.changed >= 6:
                self.begin()

    def begin(self):
        self.search, self.busy = self.sweep(), True
        self.motor.move(next(self.search))
        self.wait = self.SKIP + 1

    def close(self):
        if self.motor:
            try:
                self.motor.close()
            except Exception as e:
                log(f"close: {e}")
            self.motor = None
        self.failed, self.busy = True, False

if __name__ == "__main__":
    if sys.argv[1:] != ["setup"]:
        sys.exit("usage: nitrogen_focus.py setup")
    try:
        setup()
    except Exception as e:
        log(e)
        sys.exit(1)
