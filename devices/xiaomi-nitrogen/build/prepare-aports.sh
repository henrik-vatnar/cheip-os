#!/bin/sh
# Builds the local package set for the Mi MAX 3 inside a pmaports clone.
#   prepare-aports.sh <pmaports-dir> <repo-dir>
# - device-xiaomi-nitrogen: from this repo
# - linux-xiaomi-nitrogen: the pmOS sdm660 kernel package plus our patches
# Nothing here contains vendor files.
set -eu
PMA="$1"; REPO="$2"; DEV="$REPO/devices/xiaomi-nitrogen"
SRC="$PMA/device/testing/linux-postmarketos-qcom-sdm660"
DST="$PMA/device/testing/linux-xiaomi-nitrogen"

rm -rf "$DST"; cp -r "$SRC" "$DST"
mv "$DST/config-postmarketos-qcom-sdm660.aarch64" "$DST/config-xiaomi-nitrogen.aarch64"
cp "$DEV"/kernel/*.patch "$DST/"
# optional extra config lines for this device, one per line (CONFIG_X=y)
[ -f "$DEV/kernel/config-additions" ] && cat "$DEV/kernel/config-additions" >> "$DST/config-xiaomi-nitrogen.aarch64"

A="$DST/APKBUILD"
sed -i 's|^_flavor=.*|_flavor="xiaomi-nitrogen"|' "$A"
sed -i '/pmb:kconfigcheck-community/d' "$A"
# source list: the config file and our patches
PATCHES=$(cd "$DST" && ls *.patch | sed 's/^/\t/')
python3 - "$A" "$PATCHES" <<'PY'
import re, sys
a, patches = sys.argv[1], sys.argv[2]
t = open(a).read()
t = re.sub(r'(config-\$_flavor\.aarch64\n)', lambda m: m.group(1) + patches + "\n", t, count=1)
t = re.sub(r'sha512sums="[^"]*"', 'sha512sums=""', t, flags=re.S)
open(a, "w").write(t)
PY
mkdir -p "$PMA/device/testing/device-xiaomi-nitrogen"
cp "$DEV"/pmaports/device-xiaomi-nitrogen/* "$PMA/device/testing/device-xiaomi-nitrogen/"
echo "prepared: $DST"; grep -n -A6 '^source=' "$A"
