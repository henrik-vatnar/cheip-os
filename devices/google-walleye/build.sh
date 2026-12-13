#!/bin/sh
# Offline boot image assembly for the guarded Pixel root filesystems.
set -eu
if [ "$#" != 4 ]; then
    echo "Usage: build.sh Image.gz board.dtb walleye-initramfs.gz new-boot.img" >&2
    echo "Use the guarded ramdisk from build-initramfs or the exact installed reference." >&2
    exit 2
fi
test ! -e "$4"
out=$(cd "$(dirname "$4")" && pwd)/$(basename "$4")
tmp=$(mktemp -d "$(dirname "$out")/.walleye-boot.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
kernel_sha=$(sha256sum "$1" | cut -d' ' -f1)
guard=ufshcd_core.walleye_system_b_rw=1
case "$kernel_sha" in
    116084797c36e244ca475d65e6a10dcf99a4a4e576973b711c2c8cd48cb4206b) ;; # installed kernel
    faf7d988382a42be1cec27ed4193fd24fb74524f05f6e9f21d8de3ed68ec2aa8) ;; # PCIe suspend/resume
    e5e35cf426e2830a732b152e0eeef4d3f90b75543d209153cf83e1f80ba76b87|\
    10c3729f15d66bc9a7776248140285d3296a55314f67c945a4388e3992251353)
        guard=ufshcd_core.walleye_shared_data_rw=1 ;;
    *) echo 'Unexpected walleye kernel' >&2; exit 1 ;;
esac
cat "$1" "$2" > "$tmp/kernel-dtb"
cp "$3" "$tmp/ramdisk"
# Refuse a generic postmarketOS ramdisk: it lacks the device and partition guards.
test "$(sha256sum "$2" | cut -d' ' -f1)" = aa92c1499b674a696d9a95ca85bf6f10dac5cd3f494641305b4395e03adfc1c8
cd "$tmp"
if [ "$guard" = ufshcd_core.walleye_shared_data_rw=1 ]; then
    echo '89a2a3f689908d312eda077d7a391d1875c5b779fe225a77e0a399e348b9fde7  ramdisk' | sha256sum -c
else
case "$(sha256sum ramdisk | cut -d' ' -f1)" in
    148bdf691eaf7870cf75c32f36bc8d0a7ec89f30dc6b287ed21017fe65030fed) ;; # installed reference
    654deb99cd961d538f6c7dc88874347d5efcfc6f2b45ae56b18f5845b4740f50) ;; # build-initramfs
    *) echo 'Unexpected slot-B ramdisk' >&2; exit 1 ;;
esac
fi
test "$(wc -c < kernel-dtb)" -lt "$((0x1000000 - 0x8000 - 524288))"
cmdline="clk_ignore_unused ignore_loglevel panic=5 androidboot.dtbo_idx=3 initramfs_async=0 rdinit=/init rootfstype=tmpfs console=tty0 printk.devkmsg=on $guard pd_ignore_unused"
mkbootimg --header_version 0 --base 0 --kernel_offset 0x8000 \
    --ramdisk_offset 0x1000000 --tags_offset 0x100 --second_offset 0 \
    --pagesize 4096 --os_version 15.0.0 --os_patch_level 2026-11 \
    --cmdline "$cmdline" --kernel kernel-dtb --ramdisk ramdisk -o boot.img
avbtool add_hash_footer --image boot.img --partition_name boot --partition_size 33554432 \
    --algorithm NONE --salt "$(sha256sum kernel-dtb | cut -d' ' -f1)"
avbtool verify_image --image boot.img
unpack_bootimg --boot_img boot.img --out check >/dev/null
cmp kernel-dtb check/kernel
cmp ramdisk check/ramdisk
ln boot.img "$out"
sha256sum "$out"
