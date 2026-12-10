# Bring up the modem of a Windows Phone Lumia

On a Lumia the modem firmware is in the Windows Phone partition (MainOS),
and it is **encrypted**: Qualcomm "secure software download" (SSD), AES-128
in CBC mode, with the key wrapped for the phone's TrustZone. Only the phone
itself can decrypt it. This guide is how the Lumia 735 (msm8926) got its
modem running in Cheip OS 0.6.35, written so the same can be done on other
Lumias.

Status on the 735: the modem decrypts, boots, and ModemManager sees it with
its IMEI. **The SIM is not read yet** (the modem answers "SIM busy"). See
"Open problems" at the end.

## 1. Find the files

In MainOS, `Windows/System32`:

| File | What it is |
|---|---|
| `qcdsp1v2<chip>.mbn` | The MBA (modem boot authenticator): one ELF segment, already plain |
| `qcdsp2<chip>.mbn` | The modem (MPSS), about 50 MB, encrypted |
| `DRIVERS/qcpil<chip>.sys` | Windows' loader. It shows how the decryption is asked |

`system/cheip-firmware` copies them (read only) when
`/var/lib/cheip/modem-on` exists. The kernel wants the MBA as the bare code
(`mba.b00`, extracted from the ELF) and the modem as `modem.mbn`.

**Back up the modem's own partitions first** (MODEM_FS1, MODEM_FS2,
MODEM_FSG, MODEM_FSC). They hold the IMEI and the radio calibration, and
the modem writes to them once it runs. `cheip-firmware` does this once, into
`/var/lib/cheip/modem-backup`.

## 2. Decrypt it on the phone

`kernel/ssd/cheip_ssd.ko` gives root a device, `/dev/cheip_ssd`, that makes
the TrustZone SSD calls. `kernel/ssd/ssdtool.py` drives it:

```
insmod cheip_ssd.ko
python3 ssdtool.py modem qcdsp28926.mbn modem-dec.mbn
```

What we learned, the hard way:

- **The crypto engine needs its clocks on** (CE1 core, AHB, AXI) or the
  first SSD call hangs the phone. The module turns them on.
- **Windows does not use the "decrypt fragment" call (SSD command 7) for
  the modem.** It uses **SSD command 8** with six words: metadata context,
  load-segment number, last fragment, 0, length, address. Found by reading
  `qcpil8626.sys`: with command 7 the first block of every segment came out
  wrong, because every segment has its own IV.
- **The load-segment number** counts the ELF's PT_LOAD segments, leaving out
  the hash segment, from 0.
- **Only whole 16-byte blocks.** A segment whose length is not a multiple of
  16 keeps its last few bytes as they are (they are not encrypted).
- **One metadata parse per boot.** A second parse in the same boot answers
  status 4, and the one after that hangs a CPU core inside the TrustZone.
  Decrypt everything in one run, and reboot before trying again.
- **Run it in the background with a log** (`nohup`, every step written and
  synced to a file first). A hung TrustZone call freezes the SSH session,
  but the log survives a reboot.
- **Check every segment** against the hash table in the ELF's hash segment.
  `ssdtool.py` writes the file only if every segment matches.
- **Never call SCM service 8.** It is the fuse service: a wrong call can
  blow fuses in the chip, for good. SSD is service 7.

## 3. Boot it

```
cp modem-dec.mbn /lib/firmware/qcom/<chip>/microsoft/<codename>/modem.mbn
touch /var/lib/cheip/modem-on
```

At the next start `cheip-firmware` starts `rmtfs` (it serves the modem's
partitions), rmtfs starts the modem, and ModemManager finds it on the QMI
port. In `dmesg`: "MBA booted", then `wwan0qmi0` attached.
`mmcli -L` lists the modem.

## 4. GPS without a SIM

With no SIM, ModemManager marks the modem `failed: sim-missing` and leaves
it in the `shutting-down` operating mode: its GPS never starts that way.
The modem itself is fine. `cheip-helper modem gps-on` talks to it directly
over QMI (through `qmi-proxy`, ModemManager untouched): it puts the modem
in `low-power` (the radio off, the GPS allowed, like airplane mode), starts
a location session and writes the last NMEA line to `/run/cheip-gnss/nmea`.
The shell reads the fix from there when ModemManager has none, so Maps and
Weather find you without a SIM. It stops by itself three minutes after the
last request. By hand:

```
qmicli -p -d /dev/wwan0qmi0 --dms-set-operating-mode=low-power
qmicli -p -d /dev/wwan0qmi0 --loc-start --client-no-release-cid   # note the CID
qmicli -p -d /dev/wwan0qmi0 --loc-follow-nmea --client-cid=N --client-no-release-cid
```

The first fix needs the sky: without mobile data there is no assistance,
so a cold start outdoors takes a few minutes. Indoors the NMEA lines come
but stay empty.

## Open problems

- **SIM busy on the 735.** `AT+CPIN?` answers `+CME ERROR: 14` for ever.
  The modem sets up three of the SIM pins (GPIO 57 to 59, function 1); GPIO
  60 stays a plain input and GPIO 87 is an output held low. Windows' SIM
  configuration (`/nv/item_files/modem/uim/uimdrv/uim_hw_config`, written
  from DPP at the factory) lists the pins. Next step: decode that file to
  learn what GPIO 60 and 87 do, before touching them.
- **Decrypting by itself at the first start.** Today it is done by hand.
  The plan: `cheip-firmware` runs `ssdtool.py modem` once, at a start where
  nothing else used the SSD service, and keeps the result.
