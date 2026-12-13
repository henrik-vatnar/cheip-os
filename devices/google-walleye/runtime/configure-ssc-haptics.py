#!/usr/bin/env python3
"""Select the sensor processor's haptic pin in walleye's RAM registry copy."""
import os
from pathlib import Path
import struct
import sys
import tempfile


def configure(data, groups):
    # Both rows describe the haptic trigger on the 5-inch Pixel 2. In the
    # vendor sensors.qcom item table their GPIO fields are items 6321 and 7111.
    gpio_config = struct.Struct("<IH8B")
    if (len(data) != 28174 or groups.get(3302) != (0x4400, gpio_config.size)
            or groups.get(3501) != (0x6600, gpio_config.size)):
        raise ValueError("unrecognized walleye registry layout")
    if gpio_config.unpack_from(data, 0x4400) != (1, 0x106, 0, 1, 0, 0, 0, 1, 0, 0):
        raise ValueError("SSC haptic output differs from the tested configuration")
    version, pin, *settings = gpio_config.unpack_from(data, 0x6600)
    if version != 1 or pin not in (6, 0x106) or settings != [0, 1, 0, 0, 0, 0, 0, 0]:
        raise ValueError("Elmyra trigger differs from the tested configuration")
    struct.pack_into("<H", data, 0x6604, 0x106)


def main():
    board = Path("/proc/device-tree/compatible")
    mounts = Path("/proc/mounts").read_text().splitlines()
    disks = list(Path("/sys/block").glob("sd?"))
    if (not board.is_file() or b"google,walleye" not in board.read_bytes().split(b"\0") or
            not {"androidboot.slot_suffix=_a", "androidboot.slot_suffix=_b"}.intersection(
                Path("/proc/cmdline").read_text().split())):
        raise SystemExit("expected walleye on a known slot")
    directory = Path("/etc/sns-reg.d")
    if sys.argv[1:] == ["--runtime-copy"]:
        directory = Path("/run/walleye-sensors/etc/sns-reg.d")
        if (not any(line.startswith("tmpfs /run tmpfs rw,") for line in mounts) or
                directory.resolve() != directory or
                directory.stat().st_dev != Path("/run").stat().st_dev):
            raise SystemExit("expected a registry copy in /run tmpfs")
    elif sys.argv[1:]:
        raise SystemExit("usage: configure-ssc-haptics.py [--runtime-copy]")
    elif (not any(line.startswith("overlay / overlay rw,") for line in mounts) or
          not disks or any((disk / "ro").read_text().strip() != "1" for disk in disks)):
        raise SystemExit("expected the guarded walleye slot-B RAM overlay")
    registry = directory / "sns.reg"
    if registry.is_symlink():
        raise SystemExit("expected a regular registry copy")
    groups = {}
    for line in (directory / "groups.conf").read_text().splitlines():
        fields = line.partition("#")[0].split()
        if fields:
            group, offset, size = map(int, fields)
            groups[group] = offset, size
    data = bytearray(registry.read_bytes())
    configure(data, groups)

    # Rename within the overlay so an interrupted run leaves the old file intact.
    with tempfile.NamedTemporaryFile(dir=directory, delete=False) as temporary:
        try:
            temporary.write(data)
            temporary.flush()
            os.replace(temporary.name, registry)
        finally:
            Path(temporary.name).unlink(missing_ok=True)


if __name__ == "__main__":
    main()
