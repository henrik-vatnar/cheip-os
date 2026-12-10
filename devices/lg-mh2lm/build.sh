#!/bin/sh
# Build the LG G8X ThinQ (lg-mh2lm, SM8150) image: this folder's kernel
# patches and config on top of linux-postmarketos-qcom-sm8150, its device
# package, and the Cheip OS shell when the shared system is already built.
#
# Inputs:
#   CHEIP_OUT       directory to write artifacts into. Defaults to
#                   <repo root>/out/lg-mh2lm/ when unset.
#   PMOS_PASSWORD   password for the phone's user in the image (required).
#   PMB             pmbootstrap command. Defaults to pmbootstrap.
#
# Expects pmbootstrap already set up for the device (pmbootstrap init,
# device lg-mh2lm) and GNU sed. When $APORTS/cheip/ holds the shared
# system's packages (cheip-shell, postmarketos-ui-cheip, as the release
# puts them there), the image gets the Cheip OS shell; otherwise it is
# plain postmarketOS with the UI pmbootstrap is set to.
#
# Output:
#   $CHEIP_OUT/boot.img       kernel + device tree + initramfs, for
#                             fastboot boot
#   $CHEIP_OUT/lg-mh2lm.img   rootfs, for fastboot -S 256M flash OP_a
#
# Notes:
#   - kernel/*.patch go into linux-postmarketos-qcom-sm8150 after the
#     package's own patches, numbered from 0004 in their order here.
#   - kernel/config-additions are set in the package's config.
#   - Firmware is not in the image: the device package loads it from the
#     phone's own modem and vendor partitions at boot, read-only.
#   - hexagonrpcd/ replaces Alpine's package of that name (two fixes for
#     the sensor DSP); pmbootstrap builds it as a dependency.
#   - Install steps: README.md and install.json.
set -eu

: "${PMOS_PASSWORD:?set PMOS_PASSWORD}"
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
OUT=${CHEIP_OUT:-$ROOT/out/lg-mh2lm}
PMB=${PMB:-pmbootstrap}

APORTS=$($PMB config aports)
K="$APORTS/device/testing/linux-postmarketos-qcom-sm8150"
CONFIG="$K/config-postmarketos-qcom-sm8150.aarch64"

rm -rf "$APORTS/device/testing/device-lg-mh2lm" "$APORTS/device/testing/hexagonrpcd"
cp -r "$HERE/device-lg-mh2lm" "$APORTS/device/testing/"
# hexagonrpcd with the fixes the sensor DSP needs, see its APKBUILD
cp -r "$HERE/hexagonrpcd" "$APORTS/device/testing/"

# Patches, each listed once in source= before the closing quote
n=4
for f in "$HERE"/kernel/*.patch; do
	p=$(printf '%04d-%s' "$n" "$(basename "$f" | cut -d- -f2-)")
	cp "$f" "$K/$p"
	# a source= entry, not the patch's line in sha512sums=
	grep -qxF "$(printf '\t%s' "$p")" "$K/APKBUILD" ||
		sed -i "/^source=\"/,/^\"/ s|^\"\$|\t$p\n\"|" "$K/APKBUILD"
	n=$((n + 1))
done

# Config: each option replaces the line that sets or unsets it
while IFS= read -r line; do
	case "$line" in CONFIG_*=*) ;; *) continue ;; esac
	opt=${line%%=*}
	sed -i "/^$opt=/d; /^# $opt is not set/d" "$CONFIG"
	echo "$line" >> "$CONFIG"
done < "$HERE/kernel/config-additions"

$PMB checksum linux-postmarketos-qcom-sm8150 device-lg-mh2lm hexagonrpcd

if [ -d "$APORTS/cheip/postmarketos-ui-cheip" ]; then
	$PMB config ui cheip
	$PMB build --arch aarch64 cheip-shell postmarketos-ui-cheip
fi
$PMB -y install --password "$PMOS_PASSWORD"

mkdir -p "$OUT"
EXP=$(mktemp -d)
$PMB export "$EXP"
cp -L "$EXP/boot.img" "$EXP/lg-mh2lm.img" "$OUT/"
rm -rf "$EXP"
ls -l "$OUT"
