#!/bin/sh
# Self-contained cross-compile script for Xiaomi Poco F1 (xiaomi-beryllium, aarch64 Alpine musl).
# Builds Alpine v3.24 aarch64 sysroot (if missing) and compiles cheip-shell (device-skia) + cheip-gpuflip.
set -e

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
SYSROOT="${SYSROOT:-$ROOT/.build/sysroot-aarch64}"
DIST="${DIST:-$ROOT/dist-beryllium}"
T=aarch64-alpine-linux-musl

if [ ! -d "$SYSROOT/usr/include" ]; then
	if [ -x "$ROOT/scripts/cross-sysroot-aarch64.sh" ]; then
		mkdir -p "$SYSROOT"
		"$ROOT/scripts/cross-sysroot-aarch64.sh" "$SYSROOT"
	else
		M=https://dl-cdn.alpinelinux.org/alpine/v3.24
		curl -fsSL "$M/main/x86_64/" | grep -o 'apk-tools-static-[0-9][^"]*\.apk' | head -1 > /tmp/apkname-aarch64
		curl -fsSL "$M/main/x86_64/$(cat /tmp/apkname-aarch64)" | tar -xz -C /tmp sbin/apk.static 2>/dev/null || true
		mkdir -p "$SYSROOT"
		/tmp/sbin/apk.static --usermode --arch aarch64 -X "$M/main" -X "$M/community" -U --allow-untrusted --root "$SYSROOT" --initdb --no-scripts \
			add musl-dev gcc g++ libgcc libstdc++-dev eudev-dev libinput-dev libdrm-dev mesa-dev libxkbcommon-dev fontconfig-dev freetype-dev libseat-dev gstreamer-dev gst-plugins-base-dev
		C=$(dirname "$(dirname "$(find "$SYSROOT/usr/include/c++" -path '*/bits/c++config.h' | head -1)")")
		V=$(dirname "$C")
		for t in aarch64-unknown-linux-musl aarch64-linux-musl aarch64-alpine-linux-musl; do
			[ -e "$V/$t" ] || ln -s "$(basename "$C")" "$V/$t"
		done
		G=$(ls -d "$SYSROOT"/usr/lib/gcc/*/ | head -1)
		for t in aarch64-unknown-linux-musl aarch64-linux-musl aarch64-alpine-linux-musl; do
			[ -e "$SYSROOT/usr/lib/gcc/$t" ] || ln -s "$(basename "$G")" "$SYSROOT/usr/lib/gcc/$t"
		done
	fi
fi

mkdir -p "$DIST"
if [ -x "$ROOT/scripts/cross-shell-aarch64.sh" ]; then
	exec "$ROOT/scripts/cross-shell-aarch64.sh" "$SYSROOT" "$DIST/cheip-shell" "$DIST/cheip-gpuflip" strip
fi

SYSROOT=$(readlink -f "$SYSROOT")
OUT=$(realpath -m "$DIST/cheip-shell")
OUT_GPU=$(realpath -m "$DIST/cheip-gpuflip")

cat > /tmp/cc-aarch64 <<EOF
#!/bin/sh
for a do shift; case "\$a" in --target=*|-march=*|-mcpu=*|-I/usr/include/freetype2) ;; *) set -- "\$@" "\$a" ;; esac; done
exec clang --target=$T --sysroot=$SYSROOT -fuse-ld=lld "\$@"
EOF
chmod +x /tmp/cc-aarch64

cat > /tmp/cxx-aarch64 <<EOF
#!/bin/sh
for a do shift; case "\$a" in --target=*|-march=*|-mcpu=*|-I/usr/include/c++*|-I/usr/include/freetype2) ;; *) set -- "\$@" "\$a" ;; esac; done
exec clang++ --target=$T --sysroot=$SYSROOT -Wno-invalid-constexpr -fuse-ld=lld "\$@"
EOF
chmod +x /tmp/cxx-aarch64

export CLANGCC=/tmp/cc-aarch64
export CLANGCXX=/tmp/cxx-aarch64
export CC_aarch64_unknown_linux_musl=/tmp/cc-aarch64
export CXX_aarch64_unknown_linux_musl=/tmp/cxx-aarch64
export AR_aarch64_unknown_linux_musl=llvm-ar
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=/tmp/cc-aarch64
export RUSTFLAGS="-C target-feature=-crt-static"
export CARGO_PROFILE_RELEASE_STRIP=false
export PKG_CONFIG_ALLOW_CROSS=1
export PKG_CONFIG_SYSROOT_DIR="$SYSROOT"
export PKG_CONFIG_LIBDIR="$SYSROOT/usr/lib/pkgconfig:$SYSROOT/usr/share/pkgconfig"
export SDKTARGETSYSROOT="$SYSROOT"
export BINDGEN_EXTRA_CLANG_ARGS="--target=$T --sysroot=$SYSROOT -isystem $SYSROOT/usr/include/c++/15.2.0 -isystem $SYSROOT/usr/include/c++/15.2.0/aarch64-alpine-linux-musl -Wno-invalid-constexpr"

cd "$ROOT/shell"
cargo build --release --target aarch64-unknown-linux-musl --no-default-features --features device-skia --bin cheip-shell
cp target/aarch64-unknown-linux-musl/release/cheip-shell "$OUT"
llvm-strip "$OUT"
file "$OUT"

/tmp/cc-aarch64 -O2 $(pkg-config --cflags libdrm) "$ROOT/tools/gpuflip/gpuflip.c" \
	-o "$OUT_GPU" -lgbm -lEGL -lGLESv2 -ldrm
llvm-strip "$OUT_GPU"
file "$OUT_GPU"
