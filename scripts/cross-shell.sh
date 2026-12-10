#!/bin/sh
# Cross-compile the shell with the Skia renderer. Usage:
#   cross-shell.sh SYSROOT OUT [strip]
# CHEIP_ARCH=armv7 (default, Lumia) or aarch64 (64-bit phones), see
# cross-env.sh. CHEIP_FEATURES picks the renderer (default device-skia).
set -e
SYSROOT=$(readlink -f "$1"); OUT=$(realpath -m "$2")
. "$(dirname "$0")/cross-env.sh"
cd "$(dirname "$0")/../shell"
cargo build --release --target $RTARGET --no-default-features --features "${CHEIP_FEATURES:-device-skia}" --bin cheip-shell
B=target/$RTARGET/release/cheip-shell
cp $B "$OUT"
[ "${3:-}" = strip ] && llvm-strip "$OUT"
file "$OUT"
