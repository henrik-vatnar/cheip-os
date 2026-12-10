#!/bin/sh
# Builds the Redmi 12 5G kernel and device package with pmbootstrap.
# The release runs it with cheip-shell and postmarketos-ui-cheip already in
# $APORTS/cheip; run by hand, it only needs pmbootstrap init done once.
set -e
D=$(dirname "$(readlink -f "$0")")
APORTS=$(pmbootstrap config aports)
K="$APORTS/device/testing/linux-postmarketos-qcom-sm4450"

mkdir -p "$APORTS/device/testing"
cp -r "$D/pmaports/device-xiaomi-sky" "$D/pmaports/linux-postmarketos-qcom-sm4450" "$APORTS/device/testing/"
cp "$D/kernel/sm4450-xiaomi-sky.dts" "$D/kernel/config-additions" "$D"/kernel/*.patch "$K/"

pmbootstrap checksum linux-postmarketos-qcom-sm4450 device-xiaomi-sky
pmbootstrap build --arch aarch64 linux-postmarketos-qcom-sm4450 device-xiaomi-sky
