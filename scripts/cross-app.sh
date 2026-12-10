#!/bin/sh
# Cross-compile a Cheip app that runs as its own program (apps/NAME).
# Usage: cross-app.sh SYSROOT NAME OUT
# CHEIP_ARCH=armv7 (default, Lumia) or aarch64 (64-bit phones), see cross-env.sh
set -e
SYSROOT=$(readlink -f "$1"); NAME=$2; OUT=$(realpath -m "$3")
. "$(dirname "$0")/cross-env.sh"
cd "$(dirname "$0")/../apps/$NAME"
cargo build --release --target $RTARGET
B=$(ls target/$RTARGET/release/cheip-* | grep -v '\.d$' | head -n 1)
cp "$B" "$OUT"
llvm-strip "$OUT"
file "$OUT"
