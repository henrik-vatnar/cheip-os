# Samsung Galaxy S4 (`samsung-jflte`)

[Magyarul](README.hu.md)

> **A base to build on.** This port boots into a usable Cheip OS, but it
> will not be actively maintained. Don't expect regular updates; if you
> want to take it further, go ahead: fork it, fix what's missing, send
> pull requests.

GT-I9505, the Snapdragon variant of the S4: APQ8064 (Snapdragon 600, four
Krait cores up to 1.89 GHz), 2 GB RAM, Adreno 320, 1080×1920 Super AMOLED,
BCM4335 Wi-Fi. The Exynos S4 (GT-I9500) is a different phone and is not
covered.

## Install

Cheip OS runs from the internal memory (userdata). Android is gone after
this; back up the phone first, and copy the `efs` and `modemst*`
partitions to the PC (they hold the IMEI). Steps in
[`install.json`](install.json). The short form:

1. Unlocked bootloader and TWRP (any custom-ROM S4 already has both).
2. In TWRP, write `lk2nd.img` (`lk2nd-msm8960`) to the `boot` partition.
3. In TWRP, write the Cheip OS image (`samsung-jflte.img`) to `userdata`,
   for example `cat samsung-jflte.img | adb shell -T "dd of=/dev/block/platform/msm_sdcc.1/by-name/userdata bs=4M"`.
4. Reboot. lk2nd starts the kernel from the image (extlinux), no
   `fastboot flash boot`: the kernel + initramfs (22 MB) do not fit the
   10 MB boot partition anyway.

Back to Android: restore the TWRP backup or flash a ROM from TWRP
(Volume Up + Home + Power).

## What's here

- [`device.json`](device.json): status, what works.
- [`APKBUILD`](APKBUILD) + `files/`: the `cheip-device-samsung-jflte`
  package, installed next to `postmarketos-ui-cheip`:
  - `brcmfmac-s4.conf`: `feature_disable=0x82000` turns off the firmware
    supplicant and SAE of the BCM4335 (firmware from 2013). With them on,
    the 4-way handshake never finishes on WPA2 routers that still offer a
    TKIP group cipher (many ISP routers), and the shell reports a wrong
    password. `roamoff=1` as on other old brcmfmac phones. Needs a reboot,
    not a module reload: reloading leaves the chip dead (`-110`) until the
    next boot.
  - `50-s4-wifi.conf`: NetworkManager without MAC randomisation and Wi-Fi
    power save, PMF optional.
  - `shell.env`: `SLINT_BACKEND=linuxkms-skia-opengl`. The `*-mdp`
    backends write the MSM8226 MDSS registers at `0xfd900000` through
    `/dev/mem`; on APQ8064 (MDP4) that address is something else and the
    screen goes dark. Plain KMS with the GPU works at 60 Hz.
  - `shell.env` also sets `CHEIP_RENDERER=gpu` (the stock GL backend does
    not announce itself, so apps drew on the CPU) and demotes the
    experimental VIDC `v4l2*dec` decoders, which GStreamer picked for
    `<video>` and which failed to start streaming.
  - `60-s4-audio.conf`: the WCD9310 playback PCM takes only 48 kHz S16_LE
    in 8192-16384 frame periods, so 44.1 kHz float audio (YouTube) failed
    `hw_params`. ALSA's default converts in two steps (format, then rate
    into `dmix`). The shell's `/etc/asound.conf` still switches to
    Bluetooth headphones.
  - `s4-cpufreq.start`: `ondemand` instead of the shell's `schedutil`.
    Without frequency invariance on Krait, schedutil kept all four cores
    at 1.89 GHz while 98% idle and the phone got too hot to hold;
    ondemand rests at 384 MHz and speeds up on real load.
  - `s4-backlight.start`: the backlight stays at `bl_power=4` after the
    shell starts (its screen-on path is Lumia-specific); this turns it on
    once after boot. To be replaced by a proper fix.
- [`kernel/`](kernel): `linux-postmarketos-qcom-apq8064` pointed at the
  [apq8064-mainline](https://github.com/apq8064-mainline/linux)
  `s4_staging` branch, with the pmaports config merged with the branch's
  `qcom-apq8064_defconfig` (adds cpufreq, WCD9310/SLIMbus audio, MAX77693
  charger, thermistor; no pmaports option is lost). The pmaports kernel
  (commit `9e45147`) boots too, but its CPUs stay at 384 to 918 MHz with no
  cpufreq and it has no sound card.

## Status

Tested on a GT-I9505 (12/2026).

Works: display (60 Hz), touch, GPU (freedreno, Skia GL), Wi-Fi, audio
(speaker, 44.1 and 48 kHz, several programs at once), headphone jack
detection, Bluetooth (on, scan), charging and battery, USB networking,
power/volume/home keys, the Menu and Back touch keys (with their
light), the flashlight (quick settings), CPU frequency scaling (up
to 1.89 GHz), web browser, YouTube in the browser (360p).

Partly: video playback is choppy (~15 fps; the CPU is not the limit,
the video frame path to the screen still needs work); only s2idle sleep;
the RGB notification LED exists in sysfs but the shell does not use it;
the shell's own screenshots come out black (the screen buffer itself is
fine).

Missing: rotation, light and proximity sensors (not in the kernel device
tree yet), the camera app (the rear camera itself streams 1440x1080
NV21 through `m10mo` and camss; the Camera app is written for the
Lumia), vibration, modem (calls, SMS, mobile
data), GPS, deep sleep.

The Menu and Back touch keys sit on a separate Cypress chip, as in
Samsung's own kernel, not on the touchscreen: the kernel package adds it
on a bit-banged I2C bus (SDA GPIO 33, SCL GPIO 26, interrupt PM8921 GPIO
31, address 0x20) with the mainline `tm2-touchkey` driver
(`coreriver,tc360-touchkey`), and drops the `rmi4-f1a` node, which does
not match this phone.

The rear LED is driven by the camera ISP, not by a LED chip (Samsung's
`jc` driver: category `0x0d`, register `0x29`). The kernel package
gives the `m10mo` driver a `white:torch` LED that starts the ISP when
needed; the shell's flashlight toggle finds it by name.
