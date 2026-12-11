# Xiaomi Mi MAX 3 (`xiaomi-nitrogen`)

Snapdragon 636, 4 GB RAM (the 6 GB model was not tried), Adreno 509, 6.9" 1080x2160 LCD. postmarketOS with the
sdm660-mainline kernel plus the patches in `kernel/`.

## Status

| Works (tried on the phone) | Not working or not possible yet |
|---|---|
| Screen, touch, GPU, Wi-Fi (2.4 GHz connect, internet) | 5 GHz Wi-Fi (not seen yet) |
| Charging, battery level, USB, storage | Calls, mobile data |
| Loudspeaker, earpiece, headphones (plug detection, tone in both ears), main microphone | CPU frequency scaling |
| Rear and front cameras: photos, flash, video with sound | Depth camera (so no Portrait mode) |
| Auto-rotate, flashlight, power and volume keys, vibration | Fingerprint reader (driven by a closed TrustZone app) |
| Automatic sleep, date kept across restarts | FM radio (no sound path) |
| GPS outdoors | |
| Bluetooth (scan), modem starts | |

**Not tested:** headset microphone, Bluetooth pairing and audio, SIM and
SMS, SD card, autofocus (no clear result).

Updates over the air: since 0.6.35 the official channel has the shared
aarch64 packages (the interface and the apps, no kernel and no device
package), and this phone takes them like every other Cheip OS phone.
`nitrogen-ota-guard` only steps in when a build sets its own channel in
`/usr/share/cheip/ota-base` (unofficial forks, see docs/OTA.md): then that
channel replaces the official one.

A Mi MAX 3 installed before 0.6.35 has the old guard, which removed the
official channel. One time, on the phone:

```sh
doas sh -c 'printf "#!/bin/sh\nexit 0\n" | tee /usr/libexec/cheip/nitrogen-ota-guard /etc/apk/commit_hooks.d/nitrogen-ota.sh >/dev/null; grep -q cheip-os/ota/stable /etc/apk/repositories || echo https://cheipstudio-cmyk.github.io/cheip-os/ota/stable >> /etc/apk/repositories; apk update && apk upgrade'
``` The kernel is never updated
over the air: flash `boot.img` and the system image of the same build.

Only the Tianma (ILI7807D) screen is supported. A Mi MAX 3 with another panel
will stay black.

## Install

This erases Android and everything on the phone. Back it up first, and keep a
copy of the original `boot.img` from your MIUI fastboot ROM.

1. Unlock the bootloader (Xiaomi's Mi Unlock).
2. Get `boot.img` and `xiaomi-nitrogen.img` from the same build (they only work
   together).
3. With the phone off, hold Volume Down + Power until FASTBOOT appears.
4. `fastboot flash userdata xiaomi-nitrogen.img`
5. `fastboot flash boot boot.img`
6. `fastboot reboot`

If `fastboot` does not see the phone, try a USB hub or another port.

Back to Android: flash the MIUI fastboot ROM.

## Wi-Fi (works with patch 0039)

- Patch 0006 enables the modem and the WCN3990. The modem boots with the
  firmware of the phone's own partitions (packages: soc-qcom-sdm660-rproc,
  msm-firmware-loader, linux-firmware-ath10k).
- The firmware needs this phone's own `modem/image/bdwlan.bin` as `board.bin`
  (with the generic board-2.bin it never reports "ready"). The `nitrogen-wifi`
  service copies it, removes board-2.bin and loads `ath10k_snoc`.
- Every earlier crash (`err_qdi.c ... wlan_process PC=b00a5f54`) came right
  after the first scan command. Patch 0039 sends the scan flags of the vendor
  driver (0x82e) to the WCN3990; found by the Xiaomi Mi Note 3 port
  (jiaw-Zh/xiaomi-note3-mainline-linux). With it: scans, connects (2.4 GHz
  tested), internet, disconnect and reconnect, no crash.
- Not seen yet: 5 GHz networks (none may be in range). The same port reports a
  crash when disconnecting from some access points and has a patch for it
  (defer vdev_down until the peer is deleted); not needed here so far.

## Speed

- No cpufreq: SDM630/636/660 need Linux to program the OSM and CPR hardware
  (series "cpufreq-qcom-hw: Implement full OSM programming", 2021, not found
  merged). The cores run at the bootloader's clocks.
- Measured: CPUs 0 and 5-7 about 45% faster than 1-4 (`cpu_capacity` says
  otherwise). shell.env keeps the shell on them; a udev rule keeps the GPU
  at 370 MHz or more. Clearly smoother in use.

## Text corruption (fixed)

Both GPU renderers drew broken or flickering text; `FD_MESA_DEBUG=inorder` in
shell.env fixes it (a freedreno a5xx batch reordering problem, to report to Mesa).

## Sleep and clock

- Automatic sleep (suspend-to-idle): after 30 s with the screen off the shell
  asks `cheip-sleep` to suspend. The power button, the cable and the next alarm,
  timer or calendar reminder wake it. It stays awake on a cable, during calls,
  sound or the flashlight. Log: `/var/log/cheip-sleep.log`;
  `touch /var/lib/cheip/no-sleep` switches it off.
- The modem cannot wake the phone: before calls work here, that has to be
  solved (`cheip-sleep` stays awake if ModemManager has a modem).
- The clock chip cannot be set from Linux (it reads 1978). `nitrogen-rtc` saves
  the difference to the real time and puts the date back at start.

## Headphone jack

`nitrogen-jack` moves the sound to the headphones when they are plugged in (not
tried with headphones yet). Alarms then play only in the headphones; a song that
is playing may need restarting after plugging.

## Camera

- Rear S5K2L7 (CCI bus 0, 0x10, CSIPHY0), front S5K4H7 (CCI bus 1, 0x2d,
  CSIPHY2). The depth sensor answers but gives no pictures.
- Sensor driver: patch 0019. The receiver gives raw pictures only, so
  `cheip-camera` does colour, white balance and exposure in software, with the
  pixel work in `nitrogen_isp.c` on four cores: about 17 pictures a second on
  the back camera and 25 on the front. A photo combines six frames.
- Autofocus of the rear camera (`nitrogen_focus.py`, the motor answers but
  sharper focus was not clearly seen): the lens motor is an AK7374 or a BU64748 on the rear camera's I2C bus,
  powered by GPIO 50. Its settings are read from the vendor partition, and the
  lens is swept for the sharpest middle of the picture.
- Settings: the front ones come from MediaTek's GPL driver; the rear ones are
  read on the phone from its own vendor partition (`nitrogen-camera-setup`).
- Flash (rear only): a photo fires the LED's flash mode for about a second and
  takes the picture once the exposure has followed. `61-nitrogen-flash.rules`
  lets the shell's user do that.
- Video: the preview pictures (378x504 rear, 306x408 front) and the microphone,
  encoded by ffmpeg into `~/Movies`. No Portrait mode: it needs the depth
  camera (or a person-detection model).

## Sound

- The speakers are two amplifiers on the secondary MI2S, driven by the
  TAS2557 driver: the TAS2559 (0x4c) feeds the earpiece at the top, the TAS2560
  (0x4d) the loudspeaker at the bottom (patches 0037 and 0038; tried: each one
  alone and both together). `nitrogen-audio-setup` takes the DSP file from the
  phone's vendor partition and marks it as mono, then switches both on
  ("TAS2560 Switch", "Configuration 4"). For calls later: TAS2559 only,
  Configuration 3. No speaker calibration is loaded.
- Playback uses PCM 0 and recording PCM 1: the audio DSP refuses both on one.

## Modem and GPS

The modem boots and offers its phone, SIM, data and GPS services over QRTR
(checked with `qmicli`). Not yet tried with a SIM card.

- ModemManager insists on a network port, and Linux has none for this chip.
  `nitrogen-modem` gives it an empty dummy interface (`mmstub0`) so that the
  modem shows up for SIM PIN, network registration, signal and SMS.
  Without a SIM it shows as "failed, sim-missing" (checked).
- Insert the SIM with the phone off (the slot is chosen at start).
- Mobile data: not working. The data path is the chip's IPA block, version
  2.6L; the Linux `ipa` driver starts at 3.0.
- Calls: not working. There is no call audio path for this chip in Linux, and
  where 2G/3G are gone calls also need VoLTE.
- `rmtfs` runs read-only (postmarketOS default): the modem's partitions are
  never written, so what the modem saves itself is lost at restart.

GPS works outdoors (up to 21 satellites, about 3 m), with the satellite
predictions loaded; indoors by a window it found no position. The Weather
button has not been tried. To check the GPS (as root):

    /usr/libexec/cheip/cheip-location test --xtra --online

It lists the satellites heard, their signal and the position. `--unlock` removes
a GPS lock in the modem, `--online` switches the modem's radio on for the test.

In Cheip OS, with Location switched on, Weather offers "Use my location" when
adding a place. The same helper then looks for up to 3 minutes. It may download
Qualcomm's satellite prediction file and asks pool.ntp.org for the time. Weather
keeps and sends the position rounded to about 1 km. Other apps get no location
(no geoclue).

## Infrared

The IR blaster is enabled (`/dev/lirc0`) and works: a TV turned off with it.
The "Remote" app (helper `cheip-ir`) sends power, volume, mute and channel.
It has about 100 TV brands (public codes from Flipper-IRDB, CC0, turned into
`ir-codes.json` by `build/make-ir-codes.py`). For a TV that is not in the list
the app has "Find my TV": it sends the codes of the chosen brand, then the most
common ones, one by one, and asks if the TV reacted; the code that worked is
tried for volume, mute and channel, and kept under the name you give. The TVs
you saved are in `~/.local/share/cheip/ir-user.json` (the shell's user);
`62-nitrogen-ir.rules` lets that user use `/dev/lirc0`.
`build/test-ir.py` checks the helper and the library on a computer.
Kernel patch 0030 is needed: this chip's SPI bus runs at 4/5 of the rate the
`ir-spi` driver asks for, so the driver draws the carrier for the real speed.
