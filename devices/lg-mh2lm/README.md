# LG G8X ThinQ (`lg-mh2lm`)

Snapdragon 855 (SM8150), Adreno 640, 6 GB RAM, A/B partitions, 64-bit
(`aarch64`). Tested on the LM-G850UM.

Status: **port**. Cheip OS boots on its own from `boot_a` and its rootfs on
the phone, with no PC attached. Display, touch, Wi-Fi, Bluetooth, the
speakers, the handset mic, charging, the GPU, vibration, the flash LED and
the Camera app (all three cameras: preview, photos, video with sound)
and the sensors (accelerometer, light, proximity, compass, read from the
sensor DSP) work; SSH over USB, stable UFS storage.

Tested with 0.6.37 from the web installer (2026-12-10): it boots from RAM
and, flashed to `boot_a`, starts by itself with no PC attached; Settings >
About shows 0.6.37, the screen is smooth, Wi-Fi gets online and comes back
by itself after a restart. Two things fail because the shell now runs as
the normal user (not specific to this phone): joining a Wi-Fi network with
a password from Settings (the shell cannot write to
`/etc/NetworkManager/system-connections/`) and the camera preview stays
black (libcamera cannot open `/dev/dma_heap/*` or `/dev/udmabuf`, both
root-only). With those device nodes in the `video` group the camera works
again.

## Screenshots

Taken on the phone (power and volume down), scaled to half size.

| Lock screen | Home | Quick settings | Settings |
| --- | --- | --- | --- |
| ![Lock screen](screenshots/01-lock.jpg) | ![Home](screenshots/02-home.jpg) | ![Quick settings](screenshots/03-quick-settings.jpg) | ![Settings](screenshots/04-settings.jpg) |

| About phone | Camera | Recent apps |
| --- | --- | --- |
| ![About phone](screenshots/05-about.jpg) | ![Camera](screenshots/06-camera.jpg) | ![Recent apps](screenshots/07-recents.jpg) |

## Files

| Path | Goes to |
|---|---|
| `kernel/*.patch` | `device/testing/linux-postmarketos-qcom-sm8150/` in pmaports, after the package's own patches (numbered from `0004` there), listed in `source=` |
| `kernel/config-additions` | options set in that package's config |
| `device-lg-mh2lm/` | `device/testing/device-lg-mh2lm/` in pmaports |
| `hexagonrpcd/` | `device/testing/hexagonrpcd/` in pmaports, in place of Alpine's package |

The kernel is `linux-postmarketos-qcom-sm8150` (mainline fork shared with
the OnePlus 7 series and others), with the device tree from the patch.

## Build

`PMOS_PASSWORD=... sh build.sh` does this and leaves `boot.img` and
`lg-mh2lm.img` in `$CHEIP_OUT` (default `out/lg-mh2lm/` at the repo root):

```sh
cp -r device-lg-mh2lm "$(pmbootstrap config aports)/device/testing/"
cp kernel/0001-*.patch "$(pmbootstrap config aports)/device/testing/linux-postmarketos-qcom-sm8150/0004-arm64-dts-qcom-add-LG-G8X-mh2lm.patch"
# add the patch to source= in that APKBUILD, then:
pmbootstrap checksum linux-postmarketos-qcom-sm8150 device-lg-mh2lm
pmbootstrap init                      # device lg-mh2lm
pmbootstrap install
pmbootstrap export
```

## Install

Slot a is used, slot b (LineageOS here) is never written. Back up `boot_a`,
`dtbo_a` and `OP_a` first if you want slot a back later.

The [web installer](https://cheipstudio-cmyk.github.io/cheip-os/install.html)
does steps 1 to 4 below with the images the release builds (Chrome or Edge,
phone in fastboot). Step 5 is still done by hand.

1. Phone off, hold Vol Down and plug in USB: fastboot.
2. Empty dtbo on slot a, so LG's bootloader does not lay its overlays over
   the mainline device tree, and make slot a active:

   ```sh
   head -c 4096 /dev/zero > emptydtbo.img
   fastboot flash dtbo_a emptydtbo.img
   fastboot set_active a
   ```

3. Rootfs to `OP_a` (LG's operator partition, unused by LineageOS). Without
   `-S` fastboot reports success but writes nothing:

   ```sh
   fastboot -S 256M flash OP_a lg-mh2lm.img
   ```

4. Try it from RAM first (`boot_a` is not written). LG's bootloader needs
   `reboot bootloader` before every `fastboot boot`:

   ```sh
   fastboot reboot bootloader
   fastboot boot boot.img
   ```

   The release images have the user `cheip` (first password 147147, the
   phone asks to change it). Over USB, `172.16.42.1` takes SSH keys only;
   a password login works on the phone's IPv6 link-local address on the
   same USB link (`ssh cheip@fe80::...%<interface>`).

5. Once it works, flash it so the phone starts Cheip OS by itself:

   ```sh
   fastboot flash boot_a boot.img
   fastboot reboot
   ```

Back to LineageOS: `fastboot set_active b` (slot b is never touched).

## What we learned

- **UFS.** The chip is a WDC SDINDDH4 (UFS 2.1). The device tree runs its
  VCC (`l10a`) at 2.95 V and limits the host to HS-G3. With the mainline
  defaults (2.504 V, PHY set up for G4 first) the link logs PA/DL errors.
  Runtime PM, clock gating, clock scaling and auto-hibern8 all work at their
  defaults. Do not set `rpm_lvl` to 0: the host then gates its clocks with
  the link still in HS, and I/O hangs on the first resume.
- **A UFS hang wedges the chip.** After a boot where UFS hung, the next boot
  may fail link startup. A cold start clears it: unplug, hold Power 10 s,
  wait 30 s, then hold Vol Down while plugging in.
- **Getting out of a hung boot without keys.** When I/O hangs, `reboot`
  blocks in device shutdown, but by then the bootloader reason is already
  written. `echo b > /proc/sysrq-trigger` afterwards lands in fastboot.
- **Watchdog.** LG's bootloader leaves the SoC watchdog running, so
  `qcom-wdt` is in `modules-initfs` (otherwise it bites about 35 s in).
- **GPIOs.** TrustZone owns some TLMM GPIOs and touching one is a NOC
  error, so the device tree reserves every pin except those LG's own kernel
  uses: the Bluetooth UART (43–46), the amplifiers' interrupts and reset
  (26, 36, 125) and SEC MI2S (126–129). Other SM8150 boards reserve
  126–129; here they carry the speaker audio.
- **Display.** The panel is a command-mode DSI panel: it keeps the last
  frame (LG logo with a white dotted line) until a real display driver runs.
  Vol Down + Power forces a reset.
- **Panel.** The Tianma R66456 ignores its init sequence if it comes less
  than about 120 ms after reset, and the screen stays black. Never read
  DCS registers while the panel is being prepared: it crashed the phone.
- **Touch.** Synaptics TouchComm on I2C. The input node only appears with
  `CONFIG_INPUT_EVDEV=y`.
- **Wi-Fi needs LG's board data.** ath10k sends the WCN3990 a board file
  (BDF) from `board-2.bin`. The one in linux-firmware has no entry for this
  chip (`qmi-chip-id=30224`) and falls back to a generic one. With that
  BDF, the firmware in the modem cannot start the radio
  (`WCSS_WLAN1_GDSCR.PWR_ON`, then `SRPLL lock failed`), the modem crashes
  in a loop and the phone ends in a watchdog reset. LG's own driver sends
  no BDF; the firmware loads `bdwlan.bin` from the modem partition. So the
  firmware script builds a `board-2.bin` from that file at boot, in RAM.
- **Bluetooth.** WCN3990 on UART 13. From its ROM version btqca would ask
  for `crbtfw01.tlv`/`crnv01.bin`; LG ships `crbtfw21.tlv`/`crnv21.bin`
  on the vendor partition, so the device tree names those
  (`firmware-name`) and the firmware script links them.
- **Speakers.** Two Cirrus CS35L41 amplifiers on I2C 4 (0x40 bottom
  speaker, 0x41 earpiece, which LG also uses as the second speaker), fed
  over SEC MI2S. The amplifiers play without their DSP (`PCM Source` ASP),
  at the level LG's audio HAL uses for its paths that bypass it; LG's
  speaker protection firmware is not loaded yet.
- **Mics.** The WCD9340 codec on SLIMbus. Its digital core runs from MCLK,
  and the stock routing only turns MCLK on for playback: recording then
  gives exact zeros. The device tree routes MCLK to the capture interfaces
  too. Handset mic: AMIC1 on ADC1, the second front end (MultiMedia2),
  because one front end cannot play and record at once.
- **Sound setup.** `lg-mh2lm-firmware` routes the speakers and the mic once
  the card is up. `lg-mh2lm-alsa.conf` makes them the default device, with
  a software `Master` volume for the shell. Through `dmix` the DSP never
  took a sample, so one stream plays at a time.
- **One stopped stream broke sound until reboot.** Mainline `q6asm-dai`
  only closed the previous DSP stream on prepare when it was running.
  After a stop (an underrun, or GStreamer's alsasink, which the shell plays
  its sounds with, dropping and preparing again) the DSP refused the second
  open (EALREADY), the client was freed with its session still open, and
  every later playback failed with "Memory_map_regions failed". Patch 0006
  closes it whenever it was opened, and starts it again from the top of
  the buffer: with the old queue position kept, nothing was sent to the
  DSP after the new prepare and the stream stalled. Do not stop the ADSP
  to recover: the stop hung and the phone stopped answering.
- **Charging.** The PM8150B charger (SMB5) and fuel gauge run with the
  battery node of the device tree (BL-T42, 4000 mAh, 2 A, 4.4 V where LG
  allows 4.43 V and 3.3 A with a second charger chip mainline has no
  driver for). The mainline charger driver programmed SMB5 with the
  PMI8998 steps: float voltage 4.82 V for a 4.4 V battery, 3.9 A for
  1.95 A, input limits doubled. Patch 0007 uses the PM8150B steps (50 mA,
  10 mV from 3.6 V). The PC's port is detected as SDP (500 mA), a wall
  charger as DCP. The charger's own JEITA compensation stays on: above
  about 35 °C it charges slower. LG turns it off and limits charging in
  software instead.
- **GPU.** The Adreno 640 runs with freedreno (OpenGL 4.6, OpenGL ES
  3.2): `a630_sqe.fw` and `a640_gmu.bin` from
  linux-firmware, the zap shader from the phone's vendor partition
  (`lg-mh2lm-firmware` links it).
- **Vibration.** A Dongwoon DW7800 on I2C 4 (0x59), which mainline has no
  driver for. Patch 0010 adds a small force-feedback driver: while a
  rumble effect plays it keeps the chip's FIFO fed with a sine at the
  actuator's resonance.
- **Cameras.** Three sensors on the two CCI buses: a Sony IMX363 (12 MP,
  rear main, CCI0 0x10 on CSIPHY0), a Samsung S5K3M3 (13 MP, rear wide,
  CCI0 master 1 0x10 on CSIPHY1) and a Samsung S5KGD1 (32 MP, front, CCI1
  0x2d on CSIPHY2). Patches 0008 and 0009 bring up the SM8150 camera
  subsystem (Titan 175, the SDM845 code paths), 0011 to 0013 the three
  sensors. Each streams raw Bayer frames from a CSID to a VFE RDI:
  IMX363 4032x3024 or 1920x1080 (`SBGGR10`), S5K3M3 4160x3120
  (`SGRBG10`), S5KGD1 3264x2448, its 2x2 binned mode (`SGRBG10`). The
  S5KGD1 is reset through its reset line before each stream: a software
  reset of a sensor still powered from the last stream left the bus held
  and the first writes timed out.
  The sensors answer the crop selection targets libcamera reads, and
  the IMX363 streams with both flips off (its Bayer order is BGGR there).
  There is no ISP: libcamera's soft ISP (debayer on the GPU) turns the
  raw frames into pictures, which the device package pulls in
  (`libcamera`, `libcamera-gstreamer`, `libcamera-ipa`). The Camera app
  previews at 1280x960 (about 30 fps, 23 on the IMX363, which has no
  smaller mode at that size) and takes photos at full size, sensor width
  minus 8 (4024x3024, 4152x3120, 3256x2448) in about 1.5 s. Video is
  960x1280 H.264 with AAC from the handset mic.
- **CMA.** A full-size frame for the soft ISP comes from the CMA heap
  (`/dev/dma_heap/reserved`); the default 48 MB failed the allocation at
  full size, so the kernel command line sets `cma=512M`.
- **The camera NoC clock.** Left at XO (19.2 MHz) by the driver, the
  camera NoC caps what the VFE can write. 1080p and the S5K3M3 got
  through; the IMX363 at full size (four lanes, interleaved embedded data
  lines) overflowed the RDI input on its first frame (VFE `IRQ_STATUS_1`
  bit 2) and its write master never wrote again, with no error anywhere
  else. Patch 0009 gives `camnoc_axi` 400 MHz.
- **Flash.** The PM8150L flash block drives the two LEDs by the rear
  cameras together, as one `white:flash` LED (torch up to 200 mA, flash up
  to 1.6 A).
- **Sensors.** They sit behind the sensor DSP (SLPI): Qualcomm's sensor
  core, no IIO devices in sysfs. iio-sensor-proxy reads them through
  libssc, so the shell's auto-rotate and auto-brightness get them over
  D-Bus. The DSP loads its sensor setup from Linux through hexagonrpcd
  (`hexagonrpcd-sdsp`): LG's registry is on the `sns` partition, the
  config on vendor. `lg-mh2lm-firmware` builds the tree hexagonrpcd
  serves, in RAM, from read-only mounts: a copy of the registry (Android
  keeps it mode 600, and hexagonrpcd runs as its own user; the DSP's
  writes to it are refused), and links to the DSP libraries, ACDB and
  config. Two fixes in `hexagonrpcd/`, until a release has them: the
  DSP opens an empty path first thing, which hexagonrpcd answered with
  its root directory under a second file number, and freed it when the
  DSP closed that one (0001); and LG's registry path (0002, upstream
  after 0.4.0). A udev rule names the sensors for iio-sensor-proxy and
  gives the accelerometer's mount matrix: the DSP reports Android axes
  (lying face up, Z is +9.8 m/s²), the opposite sign of every axis
  iio-sensor-proxy expects. The light sensor (APDS-9169) reports on
  change only: in a dark room nothing comes after it starts, and
  iio-sensor-proxy holds the answer to a claim until a first reading.
- **Mobile data (IPA).** The IPA loads its firmware at probe, before
  `lg-mh2lm-firmware` has linked it; the script probes it again before
  rmtfs starts the modem.
- **Don't use `adb root` on LineageOS** on this phone: it drops the USB
  connection.

## Bring-up, in order

1. Collect data from LineageOS. Done (kept outside the repo).
2. Plain postmarketOS, booted not flashed. Done: SSH over USB works.
3. Rootfs on the phone. Done: `OP_a`, boots and stays up.
4. **Hardware**, in the order of [PORTING.md](../../docs/PORTING.md). Done:
   display and touch, USB, Wi-Fi, Bluetooth, speakers and handset mic,
   charging and battery, GPU, vibration, the three cameras and the flash
   LED, the Camera app, the sensors. Next: headset jack, modem, suspend.
5. **Cheip OS on top** (`pmbootstrap config ui cheip`). Done: the phone
   starts into the Cheip OS lock screen.

## Data to collect (LineageOS)

```sh
adb shell getprop > getprop.txt
adb shell getprop ro.product.model          # exact variant, e.g. LM-G850UM
adb shell ls -l /dev/block/by-name > partitions.txt
adb pull /sys/firmware/fdt stock.dtb        # live device tree (needs root)
```

LG's GPL kernel source has the downstream device tree (regulators, memory
map, board ids). Keep dumps outside the repository (`../lg-mh2lm-dump/`):
vendor blobs are not redistributable.
