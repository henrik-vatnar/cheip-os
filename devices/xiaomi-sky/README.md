# Redmi 12 5G (`xiaomi-sky`)

Also sold as Redmi Note 12R and POCO M6 Pro 5G. Snapdragon 4 Gen 2
(SM4450), arm64, 1080x2460 screen, UFS storage, microSD.
Tested on a XIG03 (au, Japan), mainline 6.18.

## Status

pmOS boots from the microSD card on slot a, next to Android on slot b, to a
login with USB networking (`ssh user@172.16.42.1`) and Wi-Fi. The screen
shows the text console through the bootloader framebuffer; touch works, the
panel driver and the GPU are not there yet.

Works: UFS, microSD, USB peripheral mode, Wi-Fi, battery and charger (ADSP),
touch, vibration, backlight brightness, torch, buttons, reboot to bootloader, switching to Android and back.
Partial: Bluetooth (starts, scanning crashes the chip), screen (console only).
Per component, with the reasons: [STATUS.md](STATUS.md).

| Path | What it is |
|---|---|
| `kernel/sm4450-xiaomi-sky.dts` | device tree on top of upstream `sm4450.dtsi` |
| `kernel/*.patch` | kernel patches, each with what, why and how tested |
| `kernel/config-additions` | merged on top of the arm64 `defconfig` |
| `pmaports/linux-postmarketos-qcom-sm4450` | mainline kernel package |
| `pmaports/device-xiaomi-sky` | device package: `deviceinfo`, ADSP and USB services, charge limit, slot switching |
| `build.sh` | copies both into pmaports and builds them |
| `tools/` | bring-up helpers; `gpt-slots.py` checks a partition table dump, `magisk-switch-cheipos/` is the Android side of slot switching, `sd-writer/` writes the image to the card on phones with no card reader |

## Install (by hand)

You need: Mi Unlock (the waiting period applies), a Linux PC with
pmbootstrap, a microSD card of 16 GB or more, and Android working on slot b.

Things this phone does differently:

- **`fastboot boot` does not work** on this bootloader: images have to be
  flashed. Cheip OS uses slot a (`boot_a`, `dtbo_a`); Android on slot b is
  not touched.
- **`dtbo_a` must be erased.** The bootloader applies the vendor overlay on
  top of the boot DTB; it does not fit mainline and the phone stays black.
- **The boot LUN has to match the slot.** `fastboot --set-active` handles it.

```sh
sh devices/xiaomi-sky/build.sh
pmbootstrap init                      # device: xiaomi-sky (see docs/PORTING.md step 3)
pmbootstrap install --sdcard=/dev/sdX # the microSD card in a card reader
# phone in fastboot (power + volume down):
fastboot flash boot_a <work>/chroot_rootfs_xiaomi-sky/boot/boot.img
fastboot erase dtbo_a
fastboot --set-active=a
fastboot reboot
```

After the first boot, copy the firmware from the phone's own partitions
(ADSP from `modem_a` for battery and charging, Wi-Fi, Bluetooth): which file
goes where is in [STATUS.md](STATUS.md). It is not in git.

No card reader: `tools/sd-writer/` builds a one-off boot image that copies
`pmos.img.gz` from the card's FAT partition into RAM and writes it to the
card.

Back to Android: `fastboot --set-active=b`. Once Cheip OS runs, switching
needs no PC:

- **Cheip OS to Android:** hold Volume Up for 3 s and release, or run
  `switch-crdroid`.
- **Android to Cheip OS** (rooted Android): install
  `tools/magisk-switch-cheipos` as a Magisk module and press its Action
  button.

Both do what Android's boot HAL does: swap the type GUIDs of every A/B
partition and set the UFS boot LUN. Do not use `qbootctl -s` on this
phone: it swaps only part of the partitions and the bootloader then refuses
both slots. If that ever happens, a GPT backup flashed with
`fastboot flash partition:N gpt_bothN.bin` brings it back, so dump the
partition tables (first and last MiB of each `/dev/block/sdX`) before
experimenting.

## Charge limit (optional)

Keeps the battery between 75 % and 80 % instead of 100 %, which ages it
less. It is off by default. While the limit holds, the phone runs from the
battery even with the cable in.

It needs the kernel patch on the `xiaomi-sky-charge-limit` branch of
[manjuu08/cheip-os](https://github.com/manjuu08/cheip-os/tree/xiaomi-sky-charge-limit):
Xiaomi's charger firmware ignores the mainline "stop charging" property, and
the branch switches to Xiaomi's own charger input suspend. Build from that
branch (`sh devices/xiaomi-sky/build.sh`), install the kernel package on the
phone and flash its new `/boot/boot.img` to `boot_a`, then turn it on:

```sh
sudo sed -i 's/^CHARGE_STOP=.*/CHARGE_STOP=80/' /etc/charge-limit.conf
sudo systemctl restart xiaomi-sky-charge-limit
```

Off again: `CHARGE_STOP=100`, then the same restart. Check it with
`cat /sys/class/power_supply/qcom-battmgr-bat/charge_behaviour`
(`[inhibit-charge]` above the limit).

## Notes

The vendor kernel source is on Xiaomi's GitHub
(`MiCode/Xiaomi_Kernel_OpenSource`, branch `sky-t-oss`); the board DTS there
holds the register addresses, GPIOs and regulators. Firmware (ADSP, Wi-Fi,
Bluetooth, touch) comes from the phone's own partitions and is not in git.
