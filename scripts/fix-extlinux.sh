#!/bin/sh
# lk1st on Lumia has no device DTB bundled, so "fdtdir" can't be resolved:
# point extlinux.conf at the right DTB explicitly. Usage: fix-extlinux.sh disk.img dtb-name
set -eu
IMG="$1"; DTB="$2"
START=$(sfdisk -d "$IMG" | awk -F'[=,]' '/^.*1 :/ {gsub(/ /,"",$2); print $2; exit}')
SIZE=$(sfdisk -d "$IMG" | awk -F'[=,]' '/^.*1 :/ {gsub(/ /,"",$4); print $4; exit}')
TMP=$(mktemp -d)
dd if="$IMG" of="$TMP/boot" bs=512 skip="$START" count="$SIZE" status=none
debugfs -R "cat /extlinux/extlinux.conf" "$TMP/boot" 2>/dev/null > "$TMP/ext.conf"
sed -i -e "s|^\(\s*\)fdtdir .*|\1fdt /$DTB|" "$TMP/ext.conf"
sh "$(dirname "$0")/../system/cheip-cmdline" "$TMP/ext.conf"
# Memory: 0.4.66 lowered VRAM to 96 MB and CMA to 128 MB and text and icons
# came out corrupted (no room left for GPU buffers). Kernel defaults again
# (cma=256m, msm.vram=192m); the zram swap covers the memory pressure
grep -q "fdt /$DTB" "$TMP/ext.conf"
debugfs -w -R "rm /extlinux/extlinux.conf" "$TMP/boot" >/dev/null 2>&1
debugfs -w -R "write $TMP/ext.conf /extlinux/extlinux.conf" "$TMP/boot" >/dev/null 2>&1
debugfs -R "cat /extlinux/extlinux.conf" "$TMP/boot" 2>/dev/null
# All four cores: the Lumia UEFI parks CPU1-3 at the parking protocol mailboxes
# 0x301000 + n * 0x1000 (ACPI MADT of the MSM8x26 Lumias). Keep that memory
# untouched and boot the cores through it (kernel/0001-ARM-qcom-parking-protocol-SMP.patch)
debugfs -R "dump /$DTB $TMP/dtb" "$TMP/boot" >/dev/null 2>&1
patch_dtb() {
	# Only replace the DTB once the new one exists (errexit is off inside "||")
	python3 "$(dirname "$0")/dtb-lumia.py" "$TMP/dtb" "$TMP/dtb.new" && [ -s "$TMP/dtb.new" ] || return 1
	debugfs -w -R "rm /$DTB" "$TMP/boot" >/dev/null 2>&1
	debugfs -w -R "write $TMP/dtb.new /$DTB" "$TMP/boot" >/dev/null 2>&1
}
if [ -s "$TMP/dtb" ]; then
	# Never block the image: without this the phone still boots on one core
	( patch_dtb ) || echo "DTB patch (SMP, Wi-Fi) failed" >&2
else
	echo "DTB /$DTB not found in the boot partition" >&2
fi
# Lumia 830 (tesla) and 640 (makepeace): the same system, their own device
# tree, patched the same way. The web installer points extlinux.conf at them
# by changing the path in place, so each path is exactly as long as the 735's
# (/lum830/..., /l640/... and /xl/...); cheip-bootfix writes the plain name back later
for pair in "qcom-msm8926-microsoft-tesla.dtb lum830" "qcom-msm8226-microsoft-dempsey.dtb l640" "qcom-msm8226-microsoft-makepeace.dtb xl"; do
	set -- $pair
	rm -f "$TMP/odtb" "$TMP/odtb.new"
	debugfs -R "dump /$1 $TMP/odtb" "$TMP/boot" >/dev/null 2>&1
	[ -s "$TMP/odtb" ] || { echo "DTB /$1 not found" >&2; continue; }
	if python3 "$(dirname "$0")/dtb-lumia.py" "$TMP/odtb" "$TMP/odtb.new" >/dev/null 2>&1 && [ -s "$TMP/odtb.new" ]; then
		debugfs -w -R "rm /$1" "$TMP/boot" >/dev/null 2>&1
		debugfs -w -R "write $TMP/odtb.new /$1" "$TMP/boot" >/dev/null 2>&1
	else
		cp "$TMP/odtb" "$TMP/odtb.new"; echo "DTB patch for $1 failed" >&2
	fi
	debugfs -w -R "mkdir /$2" "$TMP/boot" >/dev/null 2>&1
	debugfs -w -R "write $TMP/odtb.new /$2/$1" "$TMP/boot" >/dev/null 2>&1
done
dd if="$TMP/boot" of="$IMG" bs=512 seek="$START" conv=notrunc status=none
rm -rf "$TMP"
