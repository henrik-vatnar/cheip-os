"""Read-only: check A/B type-GUID consistency in GPT dumps (gpt-sdX-head.bin, 4096 B sectors).
The active slot's partitions carry real type GUIDs; every inactive-slot partition carries
the Qualcomm 'inactive' GUID. Prints any pair that breaks this pattern.
usage: python -I gpt-slots.py DUMP_DIR"""
import struct, sys, uuid
INACTIVE = uuid.UUID("77036cd4-03d5-42bb-8ed1-37e5a88baa34")

def entries(path, bs=4096):
    h = open(path, "rb").read()
    n, esz = struct.unpack("<II", h[bs + 80:bs + 88])
    for i in range(n):
        e = h[2 * bs + i * esz:2 * bs + (i + 1) * esz]
        name = e[56:128].decode("utf-16le").rstrip("\0")
        if name:
            yield name, uuid.UUID(bytes_le=e[:16]), struct.unpack("<Q", e[48:56])[0]

def main(d):
    parts = {}
    for lun in "abcdef":
        for name, t, attr in entries(f"{d}/gpt-sd{lun}-head.bin"):
            parts[name] = (lun, t, attr)
    sides = {"a": 0, "b": 0}
    bad = []
    for name, (lun, t, attr) in sorted(parts.items()):
        if not name.endswith("_a") or name[:-1] + "b" not in parts:
            continue
        tb = parts[name[:-1] + "b"][1]
        if t == INACTIVE and tb != INACTIVE:
            sides["b"] += 1
        elif tb == INACTIVE and t != INACTIVE:
            sides["a"] += 1
        else:
            bad.append(f"{name[:-2]}: a={t} b={tb}")
    print("pairs active on a:", sides["a"], " on b:", sides["b"], " inconsistent:", len(bad))
    for b in bad:
        print("  ", b)
    for s in ("boot_a", "boot_b"):
        print(s, hex(parts[s][2] >> 48))
    return 0 if not bad and 0 in sides.values() else 1

if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
