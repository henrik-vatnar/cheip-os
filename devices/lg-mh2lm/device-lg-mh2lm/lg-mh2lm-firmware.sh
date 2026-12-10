#!/bin/sh
# SPDX-License-Identifier: MIT
#
# The LG G8X keeps its firmware on its own partitions: modem_X (vfat) and
# vendor_X (ext4) of the slot it booted from. Mount them read-only, ext4
# without replaying its journal, link the blobs under the names the device
# tree asks for, point the kernel's firmware loader there and start the
# DSPs. Nothing is written to the phone's partitions. rmtfs starts the
# modem itself (-s), after this has run; hexagonrpcd-sdsp serves the sensor
# DSP the tree sensors() builds.

BASE=/run/lg-mh2lm-firmware
TARGET=$BASE/target
PREFIX=$TARGET/qcom/sm8150/LG/mh2lm

log() { echo "lg-mh2lm-firmware: $*" | tee /dev/kmsg >&2; }

slot=$(grep -o 'androidboot\.slot_suffix=_[ab]' /proc/cmdline | cut -d= -f2)

# /dev/disk/by-partlabel may not exist yet: look the name up in sysfs
partdev() {
	for p in /sys/class/block/*; do
		if grep -qx "PARTNAME=$1" "$p/uevent" 2>/dev/null; then
			echo "/dev/${p##*/}"
			return 0
		fi
	done
	return 1
}

# name fstype [extra options]
mount_ro() {
	dir=$BASE/$1
	mountpoint -q "$dir" && return 0
	if ! dev=$(partdev "$1"); then
		log "no $1 partition"
		return 1
	fi
	mkdir -p "$dir"
	mount -t "$2" -o "ro,nodev,noexec,nosuid${3:+,$3}" "$dev" "$dir" ||
		log "could not mount $1"
}

link() {
	[ -e "$1" ] || return 0
	mkdir -p "$(dirname "$2")"
	ln -sfn "$1" "$2"
}

# file stem in $1, links every part of it into $PREFIX, .mdt also as .mbn
link_split() {
	for f in "$1".*; do
		[ -e "$f" ] && link "$f" "$PREFIX/${f##*/}"
	done
	link "$1.mdt" "$PREFIX/${1##*/}.mbn"
}

# Little-endian 32-bit number, and zero padding to the next 4 bytes
le32() {
	printf "$(printf '\\%03o\\%03o\\%03o\\%03o' $(($1 & 255)) \
		$(($1 >> 8 & 255)) $(($1 >> 16 & 255)) $(($1 >> 24 & 255)))"
}
pad4() {
	n=$(((4 - $1 % 4) % 4))
	[ "$n" -gt 0 ] && head -c "$n" /dev/zero
	return 0
}

# One board element: name and data, in ath10k's board-2.bin layout
board_ie() {
	nlen=${#1}
	dlen=$(wc -c < "$2")
	le32 0 # ATH10K_BD_IE_BOARD
	le32 $((8 + nlen + (4 - nlen % 4) % 4 + 8 + dlen))
	le32 0 # ATH10K_BD_IE_BOARD_NAME
	le32 "$nlen"
	printf '%s' "$1"
	pad4 "$nlen"
	le32 1 # ATH10K_BD_IE_BOARD_DATA
	le32 "$dlen"
	cat "$2"
	pad4 "$dlen"
}

# The WLAN firmware needs LG's board data (bdwlan.bin on the modem
# partition, what LG's own driver leaves the firmware to load). ath10k
# sends one itself and looks in board-2.bin first; the one from
# linux-firmware has no entry for this chip and falls back to a generic
# one, which the firmware cannot bring the radio up with: "SRPLL lock
# failed", then a modem crash. Build a board-2.bin with LG's under the
# names ath10k asks for; the firmware path set below comes first.
make_board2() {
	mkdir -p "$(dirname "$2")"
	{
		printf 'QCA-ATH10K-BOARD\0\0\0\0'
		board_ie "bus=snoc,qmi-board-id=ff,qmi-chip-id=30224" "$1"
		board_ie "bus=snoc,qmi-board-id=ff" "$1"
	} > "$2"
}

link_all() {
	mountpoint -q "$BASE" ||
		{ mkdir -p "$BASE" && mount -t tmpfs -o mode=755,nodev,noexec,nosuid none "$BASE"; }

	mount_ro "modem$slot" vfat
	mount_ro "vendor$slot" ext4 noload

	img=$BASE/modem$slot/image
	for fw in adsp cdsp slpi modem venus ipa_fws; do
		link_split "$img/$fw"
	done
	link "$img/wlanmdsp.mbn" "$PREFIX/wlanmdsp.mbn"
	link "$img/modem_pr" "$PREFIX/modem_pr"

	vfw=$BASE/vendor$slot/firmware
	link_split "$vfw/a640_zap"

	# GPU microcode from firmware-qcom-adreno-a640, or else LG's copy
	for f in a630_sqe.fw a640_gmu.bin; do
		ls /lib/firmware/qcom/"$f"* >/dev/null 2>&1 ||
			link "$vfw/$f" "$TARGET/qcom/$f"
	done

	# Wi-Fi board data: LG's own, see make_board2
	[ -e "$img/bdwlan.bin" ] && make_board2 "$img/bdwlan.bin" \
		"$TARGET/ath10k/WCN3990/hw1.0/board-2.bin"

	# Bluetooth patch and NV data matched to this phone
	link "$vfw/crbtfw21.tlv" "$TARGET/qca/crbtfw21.tlv"
	link "$vfw/crnv21.bin" "$TARGET/qca/crnv21.bin"

	printf '%s' "$TARGET" > /sys/module/firmware_class/parameters/path
	log "firmware from modem$slot and vendor$slot"

	sensors
}

# The sensor DSP (SLPI) asks hexagonrpcd for its libraries (dsp_X), its
# configuration (vendor_X) and its registry (the sns partition). Build the
# tree hexagonrpcd serves (hexagonrpcd-sdsp.conf points there). hexagonrpcd
# runs as its own user and the registry belongs to Android's system user,
# mode 600: serve a copy in RAM. The DSP's writes to it are refused.
sensors() {
	mount_ro "dsp$slot" ext4 noload
	mount_ro sns ext4 noload

	root=$BASE/hexagonrpc
	etc=$BASE/vendor$slot/etc
	rm -rf "$root"
	mkdir -p "$root/sensors"
	if [ -d "$BASE/sns/sensors/registry/registry" ]; then
		cp -r "$BASE/sns/sensors/registry/registry" "$root/sensors/registry"
		chmod -R a+rX "$root/sensors/registry"
	else
		log "no sensor registry on sns"
	fi
	link "$BASE/dsp$slot" "$root/dsp"
	link "$etc/acdbdata" "$root/acdb"
	link "$etc/sensors/registry/config" "$root/sensors/config"
	link "$etc/sensors/sns_reg_config" "$root/sensors/sns_reg.conf"
	link /sys/devices/soc0 "$root/socinfo"
}

# The sound card comes up once the ADSP runs. Route the first front end to
# the two CS35L41 amplifiers on SEC MI2S (bottom speaker left, earpiece
# right) and the handset mic (AMIC1 on the WCD9340) to the second, with the
# levels of LG's audio HAL for its paths that bypass the amplifiers' DSP:
# AMP PCM Gain 17, Digital PCM Volume 817 (0 dB), ADC1 Volume 6. Then open
# the softvol of lg-mh2lm-alsa.conf once, which creates "Master".
audio() {
	i=0
	until grep -q ThinQ /proc/asound/cards 2>/dev/null; do
		i=$((i + 1))
		[ "$i" -gt 60 ] && { log "no sound card"; return 1; }
		sleep 1
	done
	set_ctl() { amixer -q -c ThinQ cset name="$1" "$2" || log "audio: $1 failed"; }

	set_ctl "SEC_MI2S_RX Audio Mixer MultiMedia1" on
	for s in L R; do
		set_ctl "$s PCM Source" ASP
		set_ctl "$s Analog PCM Volume" 17
		set_ctl "$s Digital PCM Volume" 817
	done

	set_ctl "AMIC MUX0" ADC1
	set_ctl "ADC MUX0" AMIC
	set_ctl "CDC_IF TX0 MUX" DEC0
	set_ctl "AIF1_CAP Mixer SLIM TX0" on
	set_ctl "ADC1 Volume" 6
	set_ctl "MultiMedia2 Mixer SLIMBUS_0_TX" on

	aplay -q -D lg_play -t raw -f S16_LE -r 48000 -c 2 -s 4800 /dev/zero ||
		log "audio: no Master volume"
	# softvol starts at its top, 0 dB: start halfway instead
	amixer -q -c ThinQ -M set Master 50%
	log "audio: speakers and mic routed"
}

# Bluetooth asked for its patch at probe, before it was linked here, and
# gave up: probe it again now
bt_reprobe() {
	drv=/sys/bus/serial/drivers/hci_uart_qca
	for d in "$drv"/serial*; do
		[ -e "$d" ] || continue
		echo "${d##*/}" > "$drv/unbind"
		echo "${d##*/}" > "$drv/bind" || log "bluetooth did not probe again"
	done
}

# The IPA (mobile data) loads its firmware at probe, which failed before
# it was linked here. Probe it again before rmtfs starts the modem.
ipa_reprobe() {
	drv=/sys/bus/platform/drivers/ipa
	[ -d "$drv" ] || return 0
	for d in /sys/bus/platform/devices/*.ipa; do
		[ -e "$d" ] || continue
		[ -e "$d/driver" ] && continue
		echo "${d##*/}" > "$drv/bind" || log "IPA did not probe again"
	done
}

start() {
	link_all
	ipa_reprobe
	bt_reprobe
	audio </dev/null >/dev/null 2>&1 &

	# The DSPs tried to boot at probe, before the firmware was here
	for r in /sys/class/remoteproc/remoteproc*; do
		[ -e "$r/state" ] || continue
		case "$(cat "$r/name")" in
			modem) continue ;; # rmtfs starts it, once it serves the EFS
		esac
		if [ "$(cat "$r/state")" = offline ]; then
			echo start > "$r/state" 2>/dev/null ||
				log "$(cat "$r/name") did not start"
		fi
	done
}

case "${1:-start}" in
	start) start ;;
	link) link_all ;; # firmware in place, nothing started
	audio) audio ;;
	*) echo "usage: $0 [start|link|audio]" >&2; exit 1 ;;
esac
