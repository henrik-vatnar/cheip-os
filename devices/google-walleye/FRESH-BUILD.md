# Cheip and Waydroid integration build

These are the recipes for the [integrated development branch](https://github.com/henrik-vatnar/cheip-os/tree/walleye-fresh-system).
Use its shell and shared system sources when reproducing the handset results;
the device-only diff against upstream does not include them. The kernel, modules,
camera runtime and root filesystem can be prepared without the handset. There is
no flash step in the builders. The normal boot image mounts the selected
system partition and `userdata` read-write, even when started with `fastboot boot`.

## Inputs

Use the kernel toolchain and numbered patches described in [README.md](README.md).
The console and musl cross-build Dockerfiles, including the `walleye-cc` wrapper, are
in `cheip-lab/docker/{walleye-console,walleye-cheip}`; the Android boot packer is in
`cheip-lab/tools`. Use a private output directory, not a checkout of an installed root.
The console builder needs the Nura APK public key and the registered `qemu-aarch64`
binfmt handler. The Android client uses the Android LLVM NDK image.
The lab builder definitions and Pixel loader recipe currently live in private
repositories. This is a maintainer build, not yet a self-contained public build.

| Source | Revision / file |
|---|---|
| Linux | `fe6ff8d5d675c01793b9f051d16055dd4aa75244`, plus this directory's `kernel/*.patch` |
| [SMB2 Type-C](https://github.com/samcday/qcom-pmic-typec-smb2) | `4164801fa70216a8687cdfdc57026df740926a14` (Git checkout) |
| [libcamera](https://github.com/libcamera-org/libcamera) | `df8e348d64b4932a0676256ed24f0da3ee9438bc` |
| [sns-reg](https://gitlab.com/msm8996-mainline/sns-reg) | `4d238e5f0baba3fb77456fe2bffbf8e8f18a71a0` |
| [81voltd](https://gitlab.nura.eco/modem/openimsd/81voltd) | `0ea3b9280fcdfea36f53c6703b51c24dda95b12d`, including generated `qmi_imsd.{c,h}` |
| [qsee-supplicant](https://github.com/wrobelda/qsee-supplicant) | `36e06680cf7f690fccbdcd07abc2a64c4bb061d8` |
| [Pixel loader services](https://github.com/henrik-vatnar/pixel2) | `031ea2fa76ff56850b74bdef33c3a98a1db3f0c6`, `bringup/platform24/ram/build-rmtfs`; pins QRTR, RMTFS, TFTP sources and patches |
| Android | walleye LineageOS `22.2-20261127` vendor and system images and the extracted Android runtime APEX filesystem. `hdrplus/extract-runtime` checks all three digests. Android source headers (`system/media`, `prebuilts/vndk/v31`), platform24 `clang-r596125` and musl sysroot for the radio services, Google camera headers from LineageOS `android_hardware_qcom_camera` at `bdff615a22f9913a52ebfc0ad5deaa488c361420`, matching `CameraMetadata.h`. `hdrplus/build-client` checks the camera interface headers. |
| Boot / provisioning | Signed `busybox-static-1.38.0-r9.apk` (aarch64); workstation SSH **public** key. Optional station configuration is provisioned separately. |

Firmware and vendor libraries are extracted locally; they are not included in Git.
At runtime, modem firmware comes from the matching read-only `modem_a`; the sensor
registry and modem calibration come from this handset's read-only partitions and
are copied into RAM. No old root or working B installation supplies these files.

## Build order

1. Build the patched kernel at `/kernel` with output `/out` as in the kernel README;
   also run `make O=/out modules` with the same environment. Save the output in
   the workspace as `kernel/`. Use `build-initramfs BUSYBOX.apk /vendor.img INITRAMFS.gz`
   in the console builder, then `build.sh Image.gz board.dtb INITRAMFS.gz boot_b.img`
   in the Android boot packer.
2. Prepare a second copy of the patched kernel (`/module-linux`) and apply
   `kernel-modules/{installed-module-changes,ipa-system-headers}.patch`.
   Mount the configured kernel output as `/out`, `TYPEC_SOURCE` as the SMB2 checkout,
   and the build workspace as `/stage`. Run `build-extra-modules /stage/modules-extra`
   with `ARCH=arm64 LLVM=1 LOCALVERSION=`. Run `stage-modules /stage` to strip and
   collect the exact startup set without replacing `Image.gz`.
   This includes `walleye-voice-wake.ko` (Linux `12b00f921`), which subscribes
   to QMI VOICE when the service appears. The modem startup script loads it;
   the unplugged idle-sleep helper requires its registered wake source.
3. Export pristine sources into `libcamera/`, `81voltd/`, `sns-reg/`, `qsee-supplicant/`
   under one source directory. In the musl cross builder, `build-native /out /sources`
   builds the media libraries, helpers, microphone plug-in and native services.
   Build `cheip-shell` from `shell/` using `cargo build --locked --release --target
   aarch64-alpine-linux-musl --no-default-features --features device --bin cheip-shell`
   (`CARGO_PROFILE_RELEASE_LTO=false`, `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`);
   place the binary in `/out/cheip-shell`.
4. Run the Pixel loader's `build-rmtfs /out/radio-static ANDROID_SOURCE wlan 1`
   in its glibc build container. Supply exported Linux UAPI headers in its expected
   `artifacts/build-system24/usr/include` (from `make headers_install`). Mount the
   workspace as `/out` and the vendor image as `/vendor.img` in the console builder;
   run `build-radio` and `hardware/hardware/build-groups > /out/groups.conf`.
5. With Python 3.11+, `debugfs` and `readelf`, run `hdrplus/extract-runtime VENDOR.img
   SYSTEM.img RUNTIME.img /out/android-runtime`. Run `hdrplus/build-client ANDROID_SOURCE
   EASEL_HEADERS CameraMetadata.h /out/android-runtime /out/live-capture` from the host.
6. With this repository mounted read-only, use the console builder to run
   `build-base /out/root NURA_KEY_DIR`, `install-userspace /out/root /out`,
   `install-hardware /out/root /out` and `configure-root /out/root SSH_PUBLIC_KEY`.
   `build-root-image /out/root /out/system_b.ext4` removes the temporary emulator,
   creates the `cheip-walleye` filesystem and runs a read-only filesystem check.
   Use Android `img2simg` for `system_b.img` and verify that `simg2img` round-trips
   to the raw ext4 bytes. Record all three image digests.
7. **Fresh installs only:** verify the official Waydroid ARM64 LineageOS 20 VANILLA
   and MAINLINE OTA archive hashes, and unpack `system.img` and `vendor.img`
   into `/guest-images`. In the console builder, run
   `build-data-image /out/root/home /guest-images /out/userdata.ext4`.
   Use `img2simg -s /out/userdata.ext4 /out/userdata.img 4096` in the Android
   packer and verify a `simg2img` round trip before installing. The tested
   partition size is 57,071,874,048 bytes. A new data image replaces all
   previous apps and files; it is not part of a boot/system-only update.

The package repository is rolling. Preserve the installed package list and builder
image IDs alongside each candidate. Generating new filesystem metadata or resolving
different package versions can change an image digest. The normal UI runs as UID
1000; rear HDR+, Wi-Fi and cellular toggling use device actions through `cheip-helper`.
Hardware results from the previous installation are not validation of this build.
