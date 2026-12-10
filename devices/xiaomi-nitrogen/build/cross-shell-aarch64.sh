#!/bin/sh
# Cross-compile the shell for aarch64 musl with the Skia renderer
# (scripts/cross-shell.sh for 64 bit). Usage: cross-shell.sh SYSROOT OUT [strip]
set -e
SYSROOT=$(readlink -f "$1"); OUT=$(realpath -m "$2")
T=aarch64-alpine-linux-musl
# Our triple wins: cc-rs adds --target=arm-unknown-..., which clang can't
# match with the Alpine gcc install (no C++ headers)
for c in clang clang++; do
	o=/tmp/cc-a64; [ $c = clang++ ] && o=/tmp/cxx-a64
	cat > $o <<EOF
#!/bin/sh
for a do shift; case "\$a" in --target=*|-march=*|-mfpu=*) ;; *) set -- "\$@" "\$a" ;; esac; done
# libstdc++ 15 constexpr math functions with 128-bit long double: an error
# only in this older host clang
exec $c --target=$T --sysroot=$SYSROOT -fuse-ld=lld -Wno-invalid-constexpr "\$@"
EOF
	chmod +x $o
done
export CC_aarch64_unknown_linux_musl=/tmp/cc-a64
export CXX_aarch64_unknown_linux_musl=/tmp/cxx-a64
export AR_aarch64_unknown_linux_musl=llvm-ar
# Skia's own build calls plain clang unless told otherwise: same wrapper
export CLANGCC=/tmp/cc-a64 CLANGCXX=/tmp/cxx-a64
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=/tmp/cc-a64
export RUSTFLAGS="-C target-feature=-crt-static"
export CARGO_PROFILE_RELEASE_STRIP=false
export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_SYSROOT_DIR=$SYSROOT
export PKG_CONFIG_LIBDIR=$SYSROOT/usr/lib/pkgconfig:$SYSROOT/usr/share/pkgconfig
# skia-bindings: the wrappers already carry target and sysroot
export SDKTARGETSYSROOT=$SYSROOT
export BINDGEN_EXTRA_CLANG_ARGS="--target=$T --sysroot=$SYSROOT -Wno-invalid-constexpr"
cd "$(dirname "$0")/../../../shell"
cargo build --release --target aarch64-unknown-linux-musl --no-default-features --features device-skia --bin cheip-shell
B=target/aarch64-unknown-linux-musl/release/cheip-shell
cp $B "$OUT"
[ "${3:-}" = strip ] && llvm-strip "$OUT"
file "$OUT"
