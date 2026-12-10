#!/bin/busybox ash
# One-off rdinit for phones with no card reader: copy pmos.img.gz and its
# .sha256 from the microSD card's FAT partition into RAM, check them, then
# write the image over the whole card. Messages go to the screen (tty0).
# The card is erased; everything else (UFS, crDroid) is never opened.
/bin/busybox --install -s
export PATH=/bin:/sbin:/usr/bin:/usr/sbin
mount -t proc proc /proc; mount -t sysfs sys /sys; mount -t devtmpfs dev /dev
exec > /dev/tty0 2>&1 </dev/null
say() { echo "[sd-writer] $*"; }
stop() { say "$*"; say "nothing written past this point. powering off in 60 s"; sync; sleep 60; poweroff -f; }

CARD=/dev/mmcblk0
say "waiting for the microSD card ($CARD)"
i=0; while [ ! -b ${CARD}p1 ]; do i=$((i+1)); [ $i -gt 30 ] && stop "no ${CARD}p1 after 30 s"; sleep 1; done
# refuse anything that is not an SD card (the internal storage is UFS, sdX)
[ "$(cat /sys/block/mmcblk0/device/type 2>/dev/null)" = SD ] || stop "$CARD is not an SD card"

mkdir -p /mnt; mount -t vfat -o ro ${CARD}p1 /mnt || stop "can't mount ${CARD}p1 as FAT"
[ -f /mnt/pmos.img.gz ] && [ -f /mnt/pmos.img.gz.sha256 ] || { umount /mnt; stop "pmos.img.gz or .sha256 missing on the card"; }
say "copying pmos.img.gz to RAM ($(du -m /mnt/pmos.img.gz | cut -f1) MB)"
mkdir -p /ram; mount -t tmpfs -o size=90% tmpfs /ram
cp /mnt/pmos.img.gz /mnt/pmos.img.gz.sha256 /ram/ || { umount /mnt; stop "copy to RAM failed (too little memory?)"; }
umount /mnt
cd /ram
want=$(cut -d' ' -f1 pmos.img.gz.sha256); got=$(sha256sum pmos.img.gz | cut -d' ' -f1)
[ -n "$want" ] && [ "$want" = "$got" ] || stop "checksum mismatch: $got"
gzip -t pmos.img.gz || stop "gzip test failed"
say "checksum OK. writing the image to $CARD - do not remove the card"
gunzip -c pmos.img.gz | dd of=$CARD bs=4M conv=fsync 2>/tmp/dd.log
rc=$?; tail -1 /tmp/dd.log; sync
[ $rc = 0 ] || { say "WRITE FAILED (dd rc $rc), the card is now unusable until rewritten"; sleep 600; poweroff -f; }
blockdev --rereadpt $CARD 2>/dev/null; sleep 1
say "done:"; ls /dev/mmcblk0*
say "SUCCESS. powering off in 60 s"
sleep 60; poweroff -f
