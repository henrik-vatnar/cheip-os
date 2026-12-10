# Lumia 735 (`microsoft-superman-lte`)

Maintainer: cheipstudio-cmyk. Status: ready. Snapdragon 400 (MSM8926), 1 GB
of RAM, armv7. The first Cheip OS device.

Works: display, touch, Wi-Fi, Bluetooth, sound, charging, GPU, rotation,
USB, vibration. Not yet: calls, SMS and mobile data, camera, deep sleep, NFC.

## Install

With the [web installer](https://cheipstudio-cmyk.github.io/cheip-os/install.html),
from a Windows PC with Chrome or Edge. Cheip OS goes on the microSD card and
Windows 10 Mobile stays on the phone.

## Where its files are

This phone was here before `devices/` existed, so its kernel patches, boot
chain and device tree script still live in `kernel/`, `boot/`, `lk/` and
`scripts/dtb-lumia.py`. They move into this folder with the per-device
release.

## Open hardware work

Each task has two halves: the kernel and the place where the shell shows
it. You can work on either half alone. Open an issue saying what you take.

## Modem: calls, SMS, mobile data, GPS

- Kernel: the MSM8926 modem runs as a remote processor (`qcom_q6v5_mss`),
  `rmtfs` for its storage, QRTR/QMI to talk to it. The memory map comes from
  the ACPI tables (`scripts/dtb-lumia.py`, part 7: MPSS at 0x08000000, MBA,
  RMTFS at 0x0fd80000).
- Firmware: the Windows files are encrypted with Nokia's SSD scheme. The MBA
  (`qcdsp1v28926.mbn`) decrypts through TrustZone (`kernel/ssd`, service 7)
  and boots. The modem image (`qcdsp28926.mbn`) uses a different IV for every
  segment: finding where TrustZone takes them from is the open part.
  `kernel/ssd/ssdtool.py` has the experiments. Never call SCM service 8 (fuses).
- Userspace: ModemManager. If `mmcli -m any` shows the modem, the shell
  already does the rest: SIM PIN screen, Phone, Messages, mobile data with the
  operator's APN, the Location tile.
- Shell: `shell/src/modem.rs` (all `mmcli` calls), `shell/src/ctl_comm.rs`.
- Test: `mmcli -m any`, then a call and an SMS both ways.

## Display

- Today Linux draws into the picture the firmware left running (simpledrm,
  MDP5 pipe RGB0 fed straight by the GPU, `shell/vendor/i-slint-backend-linuxkms-1.19.1/display/mdpdisplay.rs`).
  Nothing can switch the panel off: with the screen "off" it shows black.
  Stopping the timing engine by hand blanks the panel until a restart.
- Wanted: the mainline MSM DRM driver (MDP5 + DSI on msm8226) with a panel
  driver for the Lumia 735 panel: its init and sleep commands come from the
  Windows display driver files on the phone.
- Test: screen off, then `cat /sys/class/drm/card*/dpms` and the battery
  current.

## Audio

- Kernel: `kernel/0008-ASoC-codecs-add-WCD9306.patch` drives the WCD9306
  codec on SLIMbus; the card is in `scripts/dtb-lumia.py`, part 6.
  Speaker, earpiece and headphones play.
- Calls: `kernel/q6voice` (CS voice on the ADSP, ported from msm8916-mainline
  with SLIMBUS_0 mixers) and `system/cheip-voice`. Switched on with
  `/var/lib/cheip/voice` once the modem runs.
- Userspace: ALSA UCM in `system/ucm/`. Shell: `shell/src/ctl_audio.rs`,
  `shell/src/voice.rs`.
- Test: `aplay -l`, `speaker-test`, then the microphone with `arecord`.

## Power: deep sleep and battery

- The phone never suspends, the cores boot with the Windows parking protocol
  so they never power down (no cpuidle), and the display (above) never turns
  off. Wi-Fi goes into power save with the screen off since 0.6.26.
- Wanted: the display off, cpuidle with power collapse (SPM, warm boot
  through TrustZone), then `echo mem > /sys/power/state` and wake on power
  key, calls and alarms.
- Shell: `shell/src/ctl_battery.rs`, screen off in `shell/src/controller.rs`,
  `system/cheip-helper` (`ui on|off`).
- Test: battery percentage after 3 hours with the screen off.

## NFC

- Kernel: NXP PN547 (ACPI `NFC1`): I2C5 (0xf9927000) at address 0x28, IRQ
  TLMM GPIO 21 rising, enable GPIO 20, firmware GPIO 22, supply S4. Mainline
  driver `nxp-nci-i2c` (`compatible = "nxp,pn547", "nxp,nxp-nci-i2c"`); the
  kernel config needs `CONFIG_NFC_NXP_NCI_I2C`.
- Userspace: `neard`.
- Shell: nothing yet. A Settings switch and reading tags are the first step;
  payments are out of scope.

## Wireless charging

- The receiver usually charges the battery on its own. The work is in
  reporting it: the charger driver or a GPIO tells Linux whether the power
  comes from a pad, and it shows in `/sys/class/power_supply`.
- Shell: `shell/src/ctl_battery.rs` and the battery screen in Settings
  ("Charging wirelessly").
- Test: on a Qi pad, `cat /sys/class/power_supply/*/uevent`.

## Camera

- Kernel: the CSI/ISP drivers (`qcom-camss`) and a driver for the sensor.
- Userspace: libcamera.
- Shell: the Camera app (`CameraApp` in `shell/ui/apps.slint`) already has the screen; it needs a
  stream.
