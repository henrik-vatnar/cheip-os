# Porting Cheip OS to a new device

Cheip OS runs on any phone or tablet that boots a **mainline** Linux kernel
under postmarketOS. Porting means getting that kernel to run well on your
device; the shell and the apps come along unchanged.

Never written code? Start with [Port it with Claude](PORT-WITH-CLAUDE.md): the same work, explained step by step for beginners.

Read [OTA.md](OTA.md) first: it explains which parts are common and which
are per device, and how a port reaches other people.

## Can your device run it?

You need all of these:

- **An unlockable bootloader.** Android: fastboot with `oem unlock` or an
  unlock tool. Windows Phone Lumia: supported by
  [WPInternals](https://github.com/ReneLergner/WPinternals).
- **A mainline kernel**, or a SoC close enough to one that has it. Check the
  [postmarketOS device list](https://wiki.postmarketos.org/wiki/Devices):
  devices in *main* or *community* with "mainline" are the easy start.
  Downstream (vendor) kernels can't run the shell: it needs DRM/KMS and a
  Mesa GPU driver.
- **1 GB of RAM** or more, and 8 GB of storage (internal or microSD).

Any chip with a mainline kernel works, 32-bit or 64-bit. Real ports to read
as examples: [devices/samsung-jflte](../devices/samsung-jflte) (an Android
phone, installed over USB) and the Lumia 735 (a Windows Phone, on a microSD
card). The table below uses the Lumia because it has every part.

## The parts of a port

| Part | Lumia 735 example | Yours goes in |
|---|---|---|
| Boot chain | `boot/BootShim.efi`, lk1st built in `release.yml`, `lk/cheip-sd.patch` | `devices/<codename>/boot/` |
| Kernel | `linux-postmarketos-qcom-msm8226` + `kernel/*.patch` + `kernel/*.config` | `devices/<codename>/kernel/` |
| Device tree | upstream DTB + `scripts/dtb-lumia.py` additions | `devices/<codename>/dtb.py` or a DTS patch |
| Firmware | Wi-Fi, modem and DSP blobs copied from the Windows partition by `system/cheip-firmware` | `devices/<codename>/firmware/` (only what is redistributable) |
| Audio | `system/ucm/Lumia 735.conf` | `devices/<codename>/ucm/` |
| Device info | `qcom-msm8226` in pmaports | `devices/<codename>/deviceinfo` or the pmaports device name |
| Status | this file and the README | `devices/<codename>/device.json` |

The shell never checks which device it is on. It reads what the hardware
offers (Wi-Fi, battery, modem, sensors, screen size) at run time. Don't add
device checks to `shell/`; put the difference in the device folder.

## Step by step

### 1. Boot postmarketOS without Cheip OS

Get plain postmarketOS (console UI) booting first, with
[pmbootstrap](https://wiki.postmarketos.org/wiki/Pmbootstrap):

```sh
pmbootstrap init          # pick your device, or the closest SoC
pmbootstrap install --sdcard=/dev/sdX   # or: pmbootstrap flasher flash_rootfs
```

**Lumia:** unlock with WPInternals, then boot BootShim + lk1st from the
Windows boot menu. Build lk1st with your phone's compatible string:

```sh
git clone https://github.com/msm8916-mainline/lk2nd && cd lk2nd
git apply ../cheip-os/lk/cheip-sd.patch     # boot from microSD
make TOOLCHAIN_PREFIX=arm-none-eabi- lk1st-msm8226 \
     LK2ND_COMPATIBLE="microsoft,<codename>" LK2ND_DTB_HINT="<dtb name>"
```

Windows Phone UEFI parks CPU 1 to 3. `kernel/0001-ARM-qcom-Lumia-parking-protocol.patch`
wakes them; take the mailbox addresses from your phone's ACPI MADT.

**Android:** flash or `fastboot boot` the pmOS boot image. On Qualcomm
devices supported by lk2nd, lk2nd makes this easier.

Done when: the phone boots and `ssh user@172.16.42.1` works over the USB
cable.

### 2. Bring up the hardware, in this order

1. Display (simple framebuffer first, then the real display driver)
2. Touch
3. USB networking and storage
4. Battery and charging
5. Wi-Fi
6. GPU (`/dev/dri/renderD128`, Mesa)
7. Sensors (rotation, light, proximity)
8. Bluetooth
9. Modem: calls, SMS, mobile data
10. Audio
11. Camera
12. Deep sleep

Write each fix as a kernel patch in `devices/<codename>/kernel/`, numbered,
with a header saying what it does and why. Generic fixes also go to the
upstream mailing lists.

Useful while debugging:

- `pmbootstrap sideload <package>` installs a fresh build without reflashing.
- lk2nd with `LK2ND_RAMOOPS_DEFAULT=1` keeps the last kernel log after a
  crash in `/sys/fs/pstore`.
- A driver that can crash the boot goes in behind a module parameter, off by
  default (see `bringup` in `kernel/0008-ASoC-codecs-add-WCD9306.patch`).

### 3. Add Cheip OS

```sh
sh scripts/pmaports-cheip.sh     # the Cheip OS packages into pmaports, at the version in RELEASE
pmbootstrap install --zap
```

The script copies the packages, makes the source tarball from your last
commit, sets the version and the checksums and picks the `cheip` UI. An
image built this way is signed by you: it is for testing your port and
gets no official updates. The official image for a device is built by this
repository's release.

Done when: the phone starts into the Cheip OS lock screen.

Optional, once everything else works: [overclock for your device](OVERCLOCK.md) (the switch in Settings appears by itself when the kernel offers turbo speeds).

### 4. Fill in `device.json`

```json
{
  "name": "Lumia 640",
  "codename": "microsoft-dempsey",
  "arch": "armv7",
  "pmos_device": "qcom-msm8226",
  "status": "port",
  "maintainer": "your-github-name",
  "works": ["display", "touch", "wifi", "charging", "gpu"],
  "missing": ["audio", "modem", "camera", "suspend"],
  "install": "sd"
}
```

`python3 tools/device_check.py devices/<codename>` checks it. Add the
phone's USB names to `site/devices.json` so the installer recognises it.

### 5. Send it

Open a pull request that touches only `devices/<codename>/` (and
`site/devices.json`), with a photo of the phone running Cheip OS and its
report from `http://172.16.42.1/log.txt`.

The owner merges your first pull request. After that you are the
maintainer: your later pull requests that touch only your folder merge
themselves once *Device check* is green. With every release you install it
from the test channel and, if it works, set `"tested"` to its version: that
is what lets your phone move to the stable channel. Details in
[OTA.md](OTA.md).

## Porting with an AI agent

An AI coding agent such as [Claude Code](https://claude.com/claude-code)
can do most of the slow work of a port: reading vendor sources, turning a
vendor device tree into a mainline one, writing patches, reading `dmesg`
and trying again. You stay in charge of anything that touches the phone's
storage.

### What to give it

Before unlocking anything, while the stock system still works, collect:

**Android phones**

- The stock `boot.img` (from the factory image or `dd` of the boot
  partition). Extract the DTB with `extract-dtb` and decompile it with
  `dtc -I dtb -O dts`: GPIOs, regulators, panel timings and I2C addresses
  are all there.
- The vendor kernel source. Manufacturers must publish it under the GPL
  (Motorola on GitHub, Samsung, Xiaomi and others on their open source
  sites). The board DTS and the defconfig matter most.
- From a running stock system (`adb shell`, root if possible):
  `/proc/device-tree`, `dmesg`, `/proc/interrupts`, `lsmod`, `getprop`,
  `/vendor/etc/mixer_paths*.xml` (audio routing, becomes the UCM file) and
  the list of `/vendor/firmware`.

**Windows Phone Lumias**

- A full backup of every partition through WPInternals mass storage mode.
- The ACPI tables from the `PLAT` partition, decompiled with `iasl -d`:
  the DSDT names GPIOs, I2C devices and power rails, the MADT holds the
  parking protocol mailboxes.
- The driver `.inf` files from `MainOS\Windows\System32\DriverStore`:
  they list register settings and device IDs.
- Wi-Fi, modem and DSP firmware stay where they are: `system/cheip-firmware`
  copies them on the phone at first boot.

Put all of it in a folder outside the repo (`../<codename>-dump/`). Vendor
blobs are not redistributable: never commit them. GPL source and your own
notes are fine.

### Set it up

1. A Linux PC with pmbootstrap and a clone of this repo.
2. The phone on USB, running plain postmarketOS (step 1 above), reachable
   with `ssh user@172.16.42.1` using a key.
3. Start the agent in the repo and tell it where the dump is.

A first message that works well:

```
Read docs/PORTING.md and docs/OTA.md. We are porting Cheip OS to the
<phone name> (<codename>, <SoC>). Stock DTB, vendor kernel source and
logs are in ../<codename>-dump/. The phone is on ssh user@172.16.42.1.
Start with <part>. Write each fix as a numbered patch in
devices/<codename>/kernel/. Ask me before any command that writes to
the phone's storage.
```

### The loop

1. The agent reads the vendor source for one part (display, touch, Wi-Fi,
   in the order of step 2).
2. It writes the mainline DTS node or kernel patch.
3. It builds with pmbootstrap and installs with `pmbootstrap sideload`.
4. It reboots the phone over ssh and reads `dmesg`.
5. It fixes and repeats, one change per boot.

When something works, ask it to clean up the patch, write its header and
update `device.json`.

### Rules for the agent

Paste these into its instructions (for Claude Code: a `CLAUDE.md` in the
dump folder or the repo):

- Never run `fastboot flash`, `fastboot erase`, `dd` or any write to the
  phone's internal storage without asking first.
- Keep the partition backup off the phone and never touch it.
- One change per boot, so a broken boot points at one change.
- A driver that can crash the boot goes behind a module parameter, off by
  default.
- No vendor blobs in git.
- No device checks in `shell/`.

Your name goes in the credits in Settings > About on every phone: add
yourself to `shell/credits.json` in your pull request (GitHub name and
"<device> port"), or the owner adds you when he merges it.

## Open a device request

No time to port it yourself? Open an issue with the *Device request*
template. The devices people ask for most get done first.
