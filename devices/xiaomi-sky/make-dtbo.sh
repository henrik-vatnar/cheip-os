#!/bin/sh
# Builds dtbo-empty.img: one overlay that matches the phone's board IDs and
# only adds a marker property to /. ABL refuses ("BootLinux Fail") an overlay
# with no fragment at all, so it needs that one harmless fragment. ABL applies the dtbo overlay that matches the board on top
# of the boot DTB; the vendor ones target nodes mainline doesn't have, the
# overlay fails and ABL stops with a black screen. Flash this one to the
# dtbo of the active slot to boot mainline; flash the ROM's dtbo.img back
# to boot Android again.
# usage: make-dtbo.sh OUT.img   (needs dtc and python3)
set -e
OUT=$(realpath -m "${1:-dtbo-empty.img}")
T=$(mktemp -d)
cat > "$T/empty.dts" <<'EOF'
/dts-v1/;
/plugin/;
/ {
	/* root props copied from the stock "Ravelin QRD 4GB DDR" overlay ABL picks */
	model = "Qualcomm Technologies, Inc. Ravelin QRD 4GB DDR";
	compatible = "qcom,ravelin-qrd", "qcom,ravelin", "qcom,qrd";
	qcom,msm-id = <0x25a 0x10000>, <568 0x10000>;
	qcom,board-id = <0x1000b 0x600>;

	fragment@0 {
		target-path = "/";
		__overlay__ {
			cheipos,dtbo = "empty";
		};
	};
};
EOF
dtc -q -@ -I dts -O dtb -o "$T/empty.dtbo" "$T/empty.dts"
python3 - "$T/empty.dtbo" "$OUT" <<'EOF'
import struct, sys
dt = open(sys.argv[1], "rb").read()
hdr, ent = 32, 32
# dt_table_header: magic, total_size, header_size, dt_entry_size, dt_entry_count,
# dt_entries_offset, page_size, version (all big endian)
table = struct.pack(">8I", 0xd7b7ab1e, hdr + ent + len(dt), hdr, ent, 1, hdr, 4096, 0)
# dt_table_entry: dt_size, dt_offset, id, rev, custom[4]
entry = struct.pack(">8I", len(dt), hdr + ent, 0, 0, 0, 0, 0, 0)
open(sys.argv[2], "wb").write(table + entry + dt)
print(sys.argv[2], len(table + entry + dt), "bytes")
EOF
rm -r "$T"
