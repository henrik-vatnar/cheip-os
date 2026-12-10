#!/system/bin/sh
# Uses crDroid's IBootControl HAL (same path as an OTA): it swaps every A/B partition GUID.
# Never use qbootctl here: it only swaps a partial list and leaves both slots unbootable.
S=android.hardware.boot.IBootControl/default
slot() { service call $S 1 | sed -n 's/.*00000000 0000000\([01]\).*/\1/p'; }

if ! ls /sys/block | grep -q '^mmcblk'; then
  echo "No microSD card: Cheip OS lives on it. Nothing changed."; exit 1
fi
[ "$(slot)" = 0 ] && { echo "Slot a is already active. Rebooting..."; sleep 2; reboot; }
service call $S 9 i32 0 >/dev/null   # setActiveBootSlot(0)
if [ "$(slot)" != 0 ]; then
  echo "The boot HAL did not switch to slot a. Nothing to reboot into."; exit 1
fi
echo "Slot a active. Rebooting into Cheip OS..."
sleep 2
reboot
