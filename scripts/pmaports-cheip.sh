#!/bin/sh
# Put the Cheip OS packages (shell, UI, apps) into a pmaports checkout, so
# pmbootstrap can build an image with Cheip OS for any device:
#
#   pmbootstrap init                      # pick your device
#   sh scripts/pmaports-cheip.sh          # from the cheip-os checkout
#   pmbootstrap install ...               # as for any postmarketOS image
#
# Usage: pmaports-cheip.sh [PMAPORTS_DIR]
# Without the argument, the pmaports folder pmbootstrap is set up with.
# The source is the last commit (git archive HEAD): commit your changes first.
set -e
cd "$(dirname "$0")/.."
A=${1:-$(pmbootstrap config aports 2>/dev/null | tail -n 1)}
[ -d "$A" ] || { echo "pmaports folder not found: give it as the first argument" >&2; exit 1; }
VER=$(tr -d ' \n' < RELEASE)
D="$A/cheip"
mkdir -p "$D"
rm -rf "$D/cheip-shell" "$D/postmarketos-ui-cheip" "$D/cheip-app-calculator"
cp -r packaging/cheip-shell packaging/postmarketos-ui-cheip packaging/cheip-app-calculator "$D/"
sed -i "s/^pkgver=.*/pkgver=$VER/" "$D/cheip-shell/APKBUILD" "$D/postmarketos-ui-cheip/APKBUILD"
sed -i "s/^_osver=.*/_osver=$VER/" "$D/cheip-app-calculator/APKBUILD"
git archive --format=tar.gz --prefix="cheip-os-$VER/" -o "$D/cheip-shell/cheip-os-$VER.tar.gz" HEAD
cp "$D/cheip-shell/cheip-os-$VER.tar.gz" "$D/cheip-app-calculator/"
cp keys/cheip-os.rsa.pub "$D/postmarketos-ui-cheip/"
pmbootstrap checksum cheip-shell postmarketos-ui-cheip cheip-app-calculator
pmbootstrap config ui cheip
echo "Cheip OS $VER is in $D, and the UI is set to cheip."
echo "These packages are built and signed by you: such an image is for testing,"
echo "and gets no official updates."
