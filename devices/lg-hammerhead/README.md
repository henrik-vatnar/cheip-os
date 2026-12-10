# Google Nexus 5 (`lg-hammerhead`)

> **Work in progress.** Cheip OS boots to the home and the shell is drawn
> on the GPU, but the CPU stays slow (no cpufreq) and there is no sound.

<p align="center">
  <img src="photos/welcome.jpg" width="24%" alt="First start on the Nexus 5">
  <img src="photos/home.jpg" width="24%" alt="Home on the Nexus 5">
  <img src="photos/lock.jpg" width="24%" alt="Lock screen on the Nexus 5">
  <img src="photos/about.jpg" width="24%" alt="About phone: LG Nexus 5, Cheip OS 0.6.34, kernel 6.16.12">
</p>

LG D820/D821: MSM8974 (Snapdragon 800, four Krait cores up to 2.26 GHz),
2 GB RAM, Adreno 330, 1080×1920 IPS, BCM4339 Wi-Fi. Kernel: the pmaports
`linux-postmarketos-qcom-msm8974` (6.16), unchanged.

## Install

Cheip OS runs from the internal memory (userdata). Android is gone after
this; back up the phone first. Steps in [`install.json`](install.json).
The short form:

1. Unlocked bootloader and TWRP.
2. In TWRP, write `lk2nd.img` (`lk2nd-msm8974`) to the `boot` partition.
3. In TWRP, write the Cheip OS image (`lg-hammerhead.img`) to `userdata`.
4. Power off and start the phone. lk2nd starts the kernel from the image.

**Use lk2nd.** With the kernel written straight to `boot` (the usual
fastboot way) the phone stopped at the Google logo on most boots, before
USB came up, with the very same files that sometimes booted fine.

## What's here

- [`device.json`](device.json): status, what works.
- [`APKBUILD`](APKBUILD) + `files/`: the `cheip-device-lg-hammerhead`
  package, installed next to `postmarketos-ui-cheip`:
  - `60-cheip-hammerhead.conf` (kernel command line):
    `module_blacklist=simpledrm`. `postmarketos-ui-cheip` puts simpledrm in
    the initramfs for the Lumia's UEFI framebuffer; loaded that early here
    it hung the boot before USB and display. An empty
    `/etc/mkinitfs/modules` list does not help: mkinitfs merges the lists.
  - `shell.env`: `SLINT_BACKEND=linuxkms-skia-opengl` and
    `CHEIP_RENDERER=gpu`, as on the Galaxy S4. The `*-mdp` backends poke
    the MSM8226 MDSS through `/dev/mem`.
  - `brcmfmac-hammerhead.conf`, `50-hammerhead-wifi.conf`: the S4's
    BCM4335 settings, for the same family of old Broadcom firmware.
  - `hammerhead-backlight.start`: backlight on once after the shell starts
    (its screen-on path is Lumia-specific), as on the S4.
  - `cheip-device-lg-hammerhead.post-install`: sets the Cheip boot logo at
    install time and skips the first-boot reboot of `cheip-bootfix`.

## Status

Tested on a D821 (12/2026), Cheip OS 0.6.34.

Works: display (72 Hz), touch, GPU (freedreno, Skia GL), Wi-Fi,
Bluetooth, battery and charging, USB networking and SSH, power and volume
keys, sensors (light, proximity, accelerometer, gyroscope, compass,
barometer).

Missing:

- **cpufreq.** The kernel has no Krait frequency scaling for MSM8974:
  `KRAITCC` and `ARM_QCOM_CPUFREQ_NVMEM` are off, the device tree has no
  CPU OPP table and mainline has no driver for the Krait core voltage
  regulators. The cores stay at the bootloader clock and animations are
  slow. The msm8974-mainline work stopped at 4.18.
- **Audio**: no sound card in the mainline kernel for this phone.
- **Android apps**: Waydroid hung while installing Aurora Store. The
  kernel has binder (`binder`, `hwbinder`, `vndbinder`); not investigated.
- Modem, camera, suspend.

Shell notes for the owner (outside this folder):

- `cheip-report` writes `/run/cheip-www/log.txt` only when
  `/sys/class/power_supply/smbb-usbin/online` is 1 (the Lumia charger);
  the Nexus 5 charger is `bq24190-charger`, so the report never appears.
- `cheip-bootfix` reboots once whenever it rewrites `extlinux.conf`; a
  warm reboot from this kernel could leave the phone at the Google logo
  before lk2nd was in use.
