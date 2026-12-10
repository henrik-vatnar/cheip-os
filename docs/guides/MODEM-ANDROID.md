# The modem on Snapdragon Android phones

On a Snapdragon phone that ran Android, the modem is a separate processor
inside the chip with its own firmware. Linux loads that firmware, gives it
the memory it needs, and talks to it over QMI. Cheip OS's Phone, Messages,
mobile data and GPS all go through ModemManager, so once ModemManager sees
the modem, the rest of the system works the same on every phone.

## What you need

| Piece | Where it comes from |
|---|---|
| Modem firmware (`modem.mbn` or `modem.mdt` + `.bNN`, `mba.mbn` on older chips) | The phone's own `modem` (NON-HLOS) partition. Never shared between phones |
| The modem node in the device tree (`remoteproc_mpss` or `mss`), with its memory regions | Mainline, or your device's patches |
| `rmtfs` | Serves the modem's partitions (modemst1, modemst2, fsg, fsc) |
| `qrtr`, `pd-mapper`, `tqftpserv` | Newer chips (sdm845 and later) |
| ModemManager 1.20 or later | Talks to the modem over QMI |

postmarketOS's `msm-firmware-loader` mounts the firmware partition at
start and links the files where the kernel looks: in a Cheip OS port the
device package depends on it.

## Steps

1. **Back up modemst1, modemst2, fsg and fsc** before the modem ever runs
   under Linux. They hold the IMEI and calibration. Keep the backup off the
   phone.
2. Enable the modem node in your device tree, with the firmware names your
   phone uses (look in the firmware partition: `ls /lib/firmware/...`).
3. Start `rmtfs` (and `pd-mapper` and `tqftpserv` on newer chips), then
   start the remoteproc. In `dmesg` you should see the modem booting and a
   `wwan0qmi0` (or `/dev/wwan0*`) port.
4. `mmcli -L` lists the modem. `mmcli -m any` shows SIM, signal and
   operator.
5. Calls need the audio path too: the modem's voice goes through the audio
   DSP. That part is per chip; ask in an issue before starting it.

## Ask Claude

```
My phone is <model>, codename <codename>, chip <chip>. Help me bring up
the modem in my Cheip OS port: check the device tree for the modem node,
find the firmware files in the firmware partition, back up modemst1,
modemst2, fsg and fsc first, then start rmtfs and the modem and read dmesg
with me. Ask before every command that writes to the phone.
```

## When it does not work

- **"SIM missing" with a SIM in:** often the SIM supply or the SIM pins.
  On some phones the modem needs a regulator that Linux turns off as
  "unused" 30 seconds after start: try `regulator_ignore_unused` on the
  kernel command line to find out.
- **The modem crashes right after start:** wrong memory regions in the
  device tree, or firmware from another phone.
- **No QMI port:** `qcom_bam_dmux` (older chips) or `qrtr` (newer chips)
  missing from the kernel.
