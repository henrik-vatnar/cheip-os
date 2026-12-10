#!/bin/sh
# Builds what the Mi MAX 3 needs besides the shared system: its kernel (the
# postmarketOS sdm660 kernel plus the patches in kernel/) and device package.
#   build.sh <pmaports-dir> <repo-dir>
# pmbootstrap must be installed and initialised. Contains no vendor files.
set -eu
sh "$2/devices/xiaomi-nitrogen/build/prepare-aports.sh" "$1" "$2"
pmbootstrap config device xiaomi-nitrogen
pmbootstrap checksum linux-xiaomi-nitrogen device-xiaomi-nitrogen
pmbootstrap -y build --arch aarch64 linux-xiaomi-nitrogen device-xiaomi-nitrogen
