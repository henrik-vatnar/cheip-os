# Google Pixel 2 (`google-walleye`)

Experimental port for the 5-inch MSM8998 Pixel 2, with 4 GB RAM, an Adreno
540 and a 1080×1920 AMOLED panel. The larger Pixel 2 XL (`taimen`) is a
different board. The stock unlocked bootloader loads a header-v0 Android
boot image and applies entry 3 of the stock DTBO. There is no lk2nd.

See [FRESH-BUILD.md](FRESH-BUILD.md) for the standalone root filesystem,
kernel, modules and required firmware inputs. The complete handset build
uses the [walleye integration fork](https://github.com/henrik-vatnar/cheip-os/tree/walleye-fresh-system);
the device-only submission does not include its shared shell changes.

## Status

The reference handset boots Linux `7.4.0-rc5-pixel2-system24` with Cheip on
`system_b`; LineageOS remains on slot A. KMS/GPU, touchscreen, USB
networking, battery and workstation USB charging have been exercised. The
device package supplies settings for the shared launcher. It contains no
native binaries, firmware or credentials.

The shell's `video` group also needs the `reserved` CMA heap for the libcamera
software ISP. In a private session on the handset, both preview paths failed
without it. With just that heap at `root:video 0660`, the UID 1000 shell
could use the lab helpers for a front still and a video. The device udev rule
sets those permissions. No access to the Pixel's trusted-app devices is granted.

On December 12 the fresh integration build booted from `boot_b` and
`system_b`. After supervised RTC wake, its UID 1000 Camera saved a 960×1280
rear HDR+ JPEG and a 922×1640 front JPEG. Rear and front H.264/AAC clips
averaged 29.98 and 25.06 fps; Files used the Venus decoder with audio.
Wi-Fi associated and obtained a lease again after a normal reboot. These
tests used the fork's shell and `cheip-helper` with the device services.

Without a SIM the installed modem acknowledged the call-wake listener;
live cellular service was not retested on this image. On an unplugged RAM boot, a power
press woke the system and touch worked. A real incoming call woke the
same kernel through its QMI VOICE listener, lit the panel and rang; the
owner answered, heard speech in both directions and hung up on the Pixel.
These call tests used supervised `s2idle` requests.

The integrated root also installs `cheip-sleep` for Settings → System.
On ordinary B the shell's screen-off idle timer requested sleep while
unplugged. The helper refused twice during 80 seconds of ALSA playback,
then suspended after playback ended; a 20-second test RTC alarm woke the
same boot with zero suspend failures. The helper stays awake on USB and
requires a blank panel, idle audio, and an enabled modem wake source.
Live incoming calls during **automatically** initiated sleep remain untested.
Fingerprint unlock, installation from a public release and OTA are unverified.

## Reproduce the kernel and board tree

The base for the numbered series is Linux `v7.4-rc5`,
`fe6ff8d5d675c01793b9f051d16055dd4aa75244`. Use a fresh Linux checkout at
that commit. The tested cross-build used Alpine 3.22, clang/LLD 20.1.8,
Python 3, `dtc`, `make`, Rust, bindgen and the normal arm64 kernel build
dependencies. For byte-for-byte comparison, mount the kernel at `/kernel`,
an empty output directory at `/out` and this device directory at `/device`.

```sh
cd /kernel
git apply /device/kernel/*.patch
export ARCH=arm64 LLVM=1 LOCALVERSION= PYTHONHASHSEED=6
export KBUILD_BUILD_USER=pixel2 KBUILD_BUILD_HOST=builder KBUILD_BUILD_VERSION=1
export KBUILD_BUILD_TIMESTAMP='2026-12-05 00:00:00 UTC'
make O=/out defconfig
cp /out/.config /out/base.config
scripts/kconfig/merge_config.sh -m -O /out /out/base.config /device/kernel/config-additions
make O=/out olddefconfig
make O=/out -j8 Image.gz
/device/build-dtb /kernel /out
```

`PYTHONHASHSEED` sets the order of declarations in the generated Adreno
register header. Without it the linked kernel's build ID can differ even
with identical machine code. Expected SHA-256:

| File | SHA-256 |
|---|---|
| `/out/.config` | `a31d24c5a5fef1a09d4b0324f6b93781f71d58cdd5d449d3e0e70f0a4566c559` |
| `/out/arch/arm64/boot/Image.gz` | `faf7d988382a42be1cec27ed4193fd24fb74524f05f6e9f21d8de3ed68ec2aa8` |
| `/out/board.dtb` | `aa92c1499b674a696d9a95ca85bf6f10dac5cd3f494641305b4395e03adfc1c8` |

Patches 0011–0012 handle the Visual Core's intentional PCIe link drop for
system suspend and restore the host's MSI receiver before firmware reprobe.
For the **previous** slot-B kernel, apply only patches 0001–0010; its `Image.gz` is
`116084797c36e244ca475d65e6a10dcf99a4a4e576973b711c2c8cd48cb4206b`.
Both kernels have the same release and accept the same device modules.

The appended DTB is **unmerged**. Its base and stubs preserve the paths and
symbols expected by the reference LineageOS `22.2-20261127` DTBO. Do not
replace that DTBO. The UFS patches impose a storage filter in the core
command path: this kernel is specific to this port. It allows writes to
the tested `system_b` extent only when explicitly enabled.

Source lineage: [walleye base DT and overlay stubs](https://github.com/linux-phone-oco/google-walleye-lab/tree/2c3dd49204b343e24299b67e1c06e71901c59784/research/walleye-bootimage/2026-12-02-proven-1),
[MSM8998 reference patches](https://github.com/porthole-dev/pmaports/tree/0d62af2af5e72333a4d0e635f8bf338f191d4cc3/device/testing/linux-postmarketos-qcom-msm8998-7.2),
and the [QSEECom transport](https://github.com/wrobelda/linux/tree/4855f9e2f0a1e44e32404c7c4ce56e5052fd04ce/drivers/tee/qseecom).
The [lab device log](https://github.com/henrik-vatnar/cheip-lab/blob/main/devices/google-walleye/BRINGUP-LOG.md)
records hardware trials and the distinction between built-in and additional
modules on the reference root filesystem.

## Install

**There is no first-install or OTA image for this draft.** The following
is a maintainer check for an **existing** guarded slot-B installation. It
requires the matching local initramfs, which includes device firmware
and is not distributed here. Its `/init` is included as `init` for review.
It checks the product, active slot, partition geometry, filesystem label
and startup program before switching root.

1. Build `Image.gz` and `board.dtb` above. With `mkbootimg`, `avbtool`
   and `unpack_bootimg` available, run:

   ```sh
   /device/build.sh /out/arch/arm64/boot/Image.gz /out/board.dtb \
       /private/walleye-initramfs.gz /out/boot.img
   ```

   With the suspend fixes and ramdisk from `build-initramfs`, the normal
   image is 32 MiB and hashes to
   `a54eadfc1c0f3611e0c78db714a3400cbd84bc451e3f6ebda31fb488420d27ab`.
   This packages the boot image only. It does not create or replace a root
   filesystem.
2. With a charged, unlocked walleye that already boots this Cheip root
   from B, enter fastboot (Power + Volume Down). Check `fastboot getvar
   product` says `walleye` and `fastboot getvar current-slot` says `b`.
   Start one temporary boot with `fastboot boot /out/boot.img`. The image
   runs from RAM but its normal startup **mounts `system_b` read-write**.
3. Verify `uname -r`, `/proc/cmdline`, the mounted root, USB and the running
   UI. Shut down cleanly and reboot to return to the installed B image. If
   B cannot start, use fastboot to select the known-good LineageOS slot:
   `fastboot set_active a`, then `fastboot reboot`. This test does not require
   writing `boot_a`, `boot_b`, `dtbo`, or `userdata`.
