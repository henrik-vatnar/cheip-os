#!/bin/sh
# Alpine edge aarch64 sysroot for cross-compiling the shell (with Skia) on an
# x86 CI runner: scripts/cross-sysroot.sh for 64 bit. Usage: DIR
set -e
S=$1
sudo apt-get update -qq && sudo apt-get install -y -qq clang lld llvm libclang-dev pkg-config ninja-build python3 file
M=https://dl-cdn.alpinelinux.org/alpine/edge
curl -fsSL "$M/main/x86_64/" | grep -o 'apk-tools-static-[0-9][^"]*\.apk' | head -1 > /tmp/apkname
curl -fsSL "$M/main/x86_64/$(cat /tmp/apkname)" | tar -xz -C /tmp sbin/apk.static 2>/dev/null || true
mkdir -p "$S"
sudo /tmp/sbin/apk.static --arch aarch64 -X $M/main -X $M/community -U --allow-untrusted --root "$S" --initdb --no-scripts \
	add musl-dev gcc g++ libgcc libstdc++-dev eudev-dev libinput-dev libdrm-dev mesa-dev libxkbcommon-dev fontconfig-dev freetype-dev libseat-dev gstreamer-dev gst-plugins-base-dev
sudo chown -R "$USER" "$S"
# Skia compiles with --target=aarch64-unknown-linux-musl: give that triple the
# Alpine libstdc++ config headers and gcc dir
C=$(dirname "$(dirname "$(find "$S/usr/include/c++" -path '*/bits/c++config.h' | head -1)")")
V=$(dirname "$C")
for t in aarch64-unknown-linux-musl aarch64-linux-musl; do
	[ -e "$V/$t" ] || ln -s "$(basename "$C")" "$V/$t"
done
G=$(ls -d "$S"/usr/lib/gcc/*/ | head -1)
for t in aarch64-unknown-linux-musl aarch64-linux-musl; do
	[ -e "$S/usr/lib/gcc/$t" ] || ln -s "$(basename "$G")" "$S/usr/lib/gcc/$t"
done
