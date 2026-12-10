# OnePlus 6T (`oneplus-fajita`)

SDM845 (Snapdragon 845), 6 or 8 GB RAM, Adreno 630, 1080×2340 AMOLED,
A/B slots, no microSD. 64-bit (aarch64). The kernel is the postmarketOS
mainline one (`linux-postmarketos-qcom-sdm845`), with no patches here.
The stock bootloader starts the boot image directly: no lk2nd.

Status: `port`. It boots to the shell and the basics work. It is tested
on one phone only (12/2026).

## Install

Cheip OS replaces Android: everything on the phone is erased. Back up
first. Never write to the `modem`, `persist` or bootloader partitions.
Steps for the installer are in [`install.json`](install.json). By hand:

1. Unlock the bootloader (OnePlus allows it: Developer options, OEM
   unlocking, then `fastboot oem unlock`).
2. Start fastboot: with the phone off, hold Volume Up + Power.
3. Write the boot image to both slots and the system to `userdata`:

   ```
   fastboot flash boot_a boot.img
   fastboot flash boot_b boot.img
   fastboot flash userdata oneplus-fajita.img
   fastboot set_active a
   fastboot reboot
   ```


Back to Android: flash a stock OxygenOS or LineageOS build with fastboot.

No login and a black screen? Hold a volume key while the phone starts:
that gives the postmarketOS debug shell over USB (`telnet 172.16.42.1`).

## What's here

- [`device.json`](device.json): status, what works, measurements.
- [`pkg/`](pkg): the `cheip-device-oneplus-fajita` package, installed
  next to `postmarketos-ui-cheip`:
  - `shell.env`: plain `linuxkms-*` backends. The screen is on the msm
    DRM driver (DPU), so the Lumia `*-mdp` backends do not apply. Scale
    factor 3 (360 points wide).
  - post-install: takes `cheip-firmware` out of the runlevel. That
    service is for the Lumia; here it stops the `adsp` remoteproc and
    the phone freezes a few seconds into the start.
  - `50-fajita.conf` + `fajita-audio.start`: the speaker is PCM 2 and
    needs the UCM `HiFi` verb; the default PCM 0 does not open.
  - `cheip-shell.confd`: the shell runs as the user `cheip`. The init
    script takes the first member of `wheel`, which is root on a
    pmbootstrap image.
  - `91-cheip-fajita.rules`: lets the `video` group write `bl_power`,
    so the shell can turn the panel on without root.
  - `fajita-sleepd`: Cheip OS only turns the panel off (about 160 mA).
    This suspends to s2idle (about 40 mA) with the screen off and no
    charger. The power key, the charger and a 15 minute timer wake it.

## Status

Works: display, touch, GPU (freedreno, FemtoVG), USB network, battery,
Wi-Fi, speaker, Bluetooth (on, scan), s2idle sleep with `fajita-sleepd`
(a night with Wi-Fi on), mobile data on LTE (MTN Nigeria, from the
shell's own switch), SMS arrive, flashlight, volume keys, vibration.

Partly: camera. libcamera finds three cameras and both the front and the
main back camera give pictures, but the back one is out of focus and the
colours are off (no tuning files). The Cheip camera app does not use
them yet.

Not tested: calls, sending SMS, microphones, headphones, Bluetooth
pairing and sound, sensors, rotation.

Known issues:

- The Wi-Fi MAC address is different at every start.
- A SIM put in while the phone is on is not seen: restart the phone.
- A roaming SIM was rejected by every network on LTE; with the modes
  set to 2G and 3G it registered.
- The shell is built with FemtoVG: there is no Skia cross-build for
  aarch64 musl yet.
- As a normal user the shell cannot write some files in
  `/var/lib/cheip` (for example `pkg-tried-*`).

## Building

The release does not build aarch64 devices yet. This port was built in
a fork with pmbootstrap: device `oneplus-fajita`, UI `cheip`, extra
package `cheip-device-oneplus-fajita`, with `packaging/cheip-shell`,
`packaging/postmarketos-ui-cheip` and this `pkg/` folder copied into
pmaports and built with `--arch aarch64`.
