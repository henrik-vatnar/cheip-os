#!/bin/sh
# Shared by cross-shell.sh and cross-app.sh: compiler wrappers and cargo
# variables for one target, picked by CHEIP_ARCH (armv7, the default, or
# aarch64). Sourced with SYSROOT set; sets RTARGET (the Rust target).
#
# armv7:   Lumia 735 and other Snapdragon 400 phones, Cortex-A7 with NEON
# aarch64: 64-bit phones (LG G8X, Snapdragon 855, Mi MAX 3). Tuned for
#          Cortex-A53: ARMv8.0, so it runs on every 64-bit ARM core. A
#          Cortex-A55 target (ARMv8.2) emits LSE atomics (ldadd, cas) that
#          crash with "Illegal instruction" on the Snapdragon 636/660 cores

CHEIP_ARCH=${CHEIP_ARCH:-armv7}
case "$CHEIP_ARCH" in
	armv7)
		T=armv7-alpine-linux-musleabihf
		RTARGET=armv7-unknown-linux-musleabihf
		CPUFLAGS="-mcpu=cortex-a7 -mfpu=neon-vfpv4 -mfloat-abi=hard"
		RUSTCPU="-C target-cpu=cortex-a7 -C target-feature=+neon,+vfp4"
		;;
	aarch64)
		T=aarch64-alpine-linux-musl
		RTARGET=aarch64-unknown-linux-musl
		CPUFLAGS="-mcpu=cortex-a53"
		RUSTCPU="-C target-cpu=cortex-a53"
		;;
	*) echo "CHEIP_ARCH must be armv7 or aarch64, not $CHEIP_ARCH" >&2; exit 1 ;;
esac

# Our triple wins: cc-rs adds --target=<rust triple>, which clang can't
# match with the Alpine gcc install (no C++ headers)
for c in clang clang++; do
	o=/tmp/cc-$CHEIP_ARCH; [ $c = clang++ ] && o=/tmp/cxx-$CHEIP_ARCH
	cat > $o <<EOF
#!/bin/sh
for a do shift; case "\$a" in --target=*|-march=*|-mfpu=*|-mcpu=*) ;; *) set -- "\$@" "\$a" ;; esac; done
exec $c --target=$T --sysroot=$SYSROOT $CPUFLAGS -fuse-ld=lld "\$@"
EOF
	chmod +x $o
done

V=$(echo "$RTARGET" | tr - _)
U=$(echo "$V" | tr a-z A-Z)
export "CC_$V=/tmp/cc-$CHEIP_ARCH"
export "CXX_$V=/tmp/cxx-$CHEIP_ARCH"
export "AR_$V=llvm-ar"
export "CARGO_TARGET_${U}_LINKER=/tmp/cc-$CHEIP_ARCH"
export RUSTFLAGS="-C target-feature=-crt-static $RUSTCPU"
export CARGO_PROFILE_RELEASE_STRIP=false
export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_SYSROOT_DIR=$SYSROOT
export PKG_CONFIG_LIBDIR=$SYSROOT/usr/lib/pkgconfig:$SYSROOT/usr/share/pkgconfig
# skia-bindings: the wrappers already carry target and sysroot
export SDKTARGETSYSROOT=$SYSROOT
export BINDGEN_EXTRA_CLANG_ARGS="--target=$T --sysroot=$SYSROOT"
