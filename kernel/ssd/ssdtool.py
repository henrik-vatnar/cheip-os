#!/usr/bin/python3
# Talks to /dev/cheip_ssd (cheip_ssd.ko): TrustZone SSD calls
import fcntl, os, struct, ctypes, sys

FMT = "<8IQ"
IOC = (3 << 30) | (struct.calcsize(FMT) << 16) | (ord("S") << 8) | 1
fd = os.open("/dev/cheip_ssd", os.O_RDWR)

def call(op, data=b"", ctx=0, last=0, status=0, out1=0):
    buf = ctypes.create_string_buffer(bytes(data), max(len(data), 1))
    io = bytearray(struct.pack(FMT, op, len(data), ctx, last, 0, status, out1, 0, ctypes.addressof(buf)))
    fcntl.ioctl(fd, IOC, io, True)
    v = struct.unpack(FMT, bytes(io))
    return {"ret": v[4], "status": v[5], "out1": v[6], "out2": v[7], "data": buf.raw[:len(data)]}

if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "info":
        r = call(0); print("info ret", r["ret"], "parse avail", r["out1"], "decrypt avail", r["out2"])
    elif cmd == "parse":
        f, off, ln = sys.argv[2], int(sys.argv[3], 0), int(sys.argv[4], 0)
        d = open(f, "rb").read()[off:off + ln]
        r = call(1, d)
        print("parse ret", r["ret"], "status", r["status"], "ctx", r["out1"], "md_end", hex(r["out2"]))
    elif cmd == "mba":
        # parse the metadata, decrypt what follows it in one go
        f, off, ln, out = sys.argv[2], int(sys.argv[3], 0), int(sys.argv[4], 0), sys.argv[5]
        d = open(f, "rb").read()[off:off + ln]
        r = call(1, d[:8192])
        print("parse status", r["status"], "ctx", r["out1"], "md_end", hex(r["out2"]))
        if r["ret"] or r["status"] != 0:
            sys.exit(1)
        enc = d[r["out2"]:]
        pad = (-len(enc)) % 16
        chunk = int(sys.argv[6], 0) if len(sys.argv) > 6 else len(enc)
        limit = int(sys.argv[7], 0) if len(sys.argv) > 7 else len(enc)
        enc = (enc + b"\0" * pad)[:limit]
        res = b""
        for i in range(0, len(enc), chunk):
            part = enc[i:i + chunk]
            last = 1 if i + chunk >= len(enc) else 0
            r2 = call(2, part, ctx=r["out1"], last=last)
            print("frag", hex(i), len(part), "last", last, "ret", r2["ret"], "status", r2["status"], flush=True)
            if r2["ret"] or r2["status"]:
                break
            res += r2["data"]
        open(out, "wb").write(res)
    elif cmd == "segtest":
        import math, collections
        f = sys.argv[2]; d = open(f, "rb").read()
        def ent(b):
            c = collections.Counter(b); n = len(b) or 1
            return round(-sum(v / n * math.log2(v / n) for v in c.values()), 3)
        md = d[int(sys.argv[3], 0):int(sys.argv[4], 0)]
        for spec in sys.argv[5:]:
            off, ln = [int(x, 0) for x in spec.split(":")]
            r = call(1, md)
            enc = d[off:off + ln]
            print("seg", hex(off), "len", hex(ln), "raw ent", ent(enc), "tail raw", d[off + ln - 8:off + ln + 24].hex())
            out = b""
            for i in range(0, len(enc), 0x10000):
                part = enc[i:i + 0x10000]
                r2 = call(2, part, ctx=r["out1"], last=1 if i + 0x10000 >= len(enc) else 0)
                if r2["ret"] or r2["status"]:
                    print("  decrypt ret", r2["ret"], "status", r2["status"]); break
                out += r2["data"]
            print("  parse", r["status"], "ctx", r["out1"], "dec ent", ent(out), "head", out[:32].hex(), "tail", out[-16:].hex())
    elif cmd == "chain":
        # one context for several segments in a row: does CBC carry on?
        f = sys.argv[2]; d = open(f, "rb").read()
        md = d[int(sys.argv[3], 0):int(sys.argv[4], 0)]
        r = call(1, md)
        specs = sys.argv[5:]
        for k, spec in enumerate(specs):
            off, ln = [int(x, 0) for x in spec.split(":")]
            full = ln - ln % 16
            enc = d[off:off + full]
            out = b""
            for i in range(0, len(enc), 0x10000):
                part = enc[i:i + 0x10000]
                last = 1 if (k == len(specs) - 1 and i + 0x10000 >= len(enc)) else 0
                r2 = call(2, part, ctx=r["out1"], last=last)
                if r2["ret"] or r2["status"]:
                    print("  decrypt ret", r2["ret"], "status", r2["status"]); break
                out += r2["data"]
            print("seg", hex(off), "head", out[:48].hex(), "plain tail", d[off + full:off + ln].hex())
    elif cmd == "ivhunt":
        import base64, struct as st
        f = sys.argv[2]; d = open(f, "rb").read()
        md = d[int(sys.argv[3], 0):int(sys.argv[4], 0)]
        iv = base64.b64decode(sys.argv[5])
        phoff, = st.unpack_from("<I", d, 28); n, = st.unpack_from("<H", d, 44)
        segs = []
        for i in range(n):
            t, off, va, pa, fs, ms, fl, al = st.unpack_from("<8I", d, phoff + i * 32)
            if t == 1 and fs >= 32 and (fl >> 24) & 7 != 2:
                segs.append((i, off, pa, fs))
        prevs = {}
        for i, off, pa, fs in segs:
            r = call(1, md)
            r2 = call(2, d[off:off + 32], ctx=r["out1"], last=1)
            dc0 = bytes(a ^ b for a, b in zip(r2["data"][:16], iv))
            full = fs - fs % 16
            lastc = d[off + full - 16:off + full]
            prevs[i] = lastc
            hit = d.find(dc0)
            print(i, hex(off), hex(pa), hex(fs), "D(C0)", dc0.hex(), "found at", hex(hit) if hit >= 0 else "-", "2nd plain", r2["data"][16:32].hex(), flush=True)
        # does the IV come from the previous segment's last cipher block (P0 = 0)?
        keys = [s[0] for s in segs]
        for a in keys:
            for b in keys:
                pass
    elif cmd == "hashtest":
        import hashlib, struct as st
        f = sys.argv[2]; d = open(f, "rb").read()
        md = d[int(sys.argv[3], 0):int(sys.argv[4], 0)]
        phoff, = st.unpack_from("<I", d, 28); n, = st.unpack_from("<H", d, 44)
        ph = [st.unpack_from("<8I", d, phoff + i * 32) for i in range(n)]
        hoff = [p[1] for p in ph if (p[6] >> 24) & 7 == 2][0]
        hs = d[hoff + 40:hoff + 40 + 32 * n]
        print("ELF header hash ok", hashlib.sha256(d[:ph[0][4]]).digest() == hs[:32], "len0", hex(ph[0][4]))
        for i in [int(x) for x in sys.argv[5:]]:
            t, off, va, pa, fs, ms, fl, al = ph[i]
            raw = d[off:off + fs]
            full = fs - fs % 16
            r = call(1, md)
            out = b""
            for j in range(0, full, 0x10000):
                part = raw[j:min(j + 0x10000, full)]
                r2 = call(2, part, ctx=r["out1"], last=1 if j + 0x10000 >= full else 0)
                out += r2["data"]
            dec = out + raw[full:]
            z = bytes(16) + dec[16:]
            want = hs[32 * i:32 * i + 32]
            print(i, "cipher", hashlib.sha256(raw).digest() == want, "dec(iv xml)", hashlib.sha256(dec).digest() == want, "first block 0", hashlib.sha256(z).digest() == want, flush=True)
    elif cmd == "ivrel":
        import base64
        f = sys.argv[2]; d = open(f, "rb").read()
        md = d[int(sys.argv[3], 0):int(sys.argv[4], 0)]
        iv = base64.b64decode(sys.argv[5])
        for spec in sys.argv[6:]:
            k, h = spec.split(":"); v = bytes.fromhex(h)
            r = call(1, md)
            r2 = call(2, v, ctx=r["out1"], last=1)
            x = bytes(a ^ b for a, b in zip(r2["data"], iv))  # D(IV_k)
            print(k, "D(IVk)", x.hex(), "D(IVk)^IVxml", bytes(a ^ b for a, b in zip(x, iv)).hex(), "in file at", hex(d.find(v)), flush=True)
    elif cmd == "chain2":
        # whole segments (not cut to 16 bytes) as fragments of one context
        f = sys.argv[2]; d = open(f, "rb").read()
        md = d[int(sys.argv[3], 0):int(sys.argv[4], 0)]
        r = call(1, md)
        specs = sys.argv[5:]
        for k, spec in enumerate(specs):
            off, ln = [int(x, 0) for x in spec.split(":")]
            out = b""
            for i in range(0, ln, 0x10000):
                part = d[off + i:off + min(i + 0x10000, ln)]
                r2 = call(2, part, ctx=r["out1"], last=0)
                if r2["ret"] or r2["status"]:
                    print("  decrypt ret", r2["ret"], "status", r2["status"]); break
                out += r2["data"]
            print("seg", hex(off), "head", out[:32].hex(), "tail", out[-8:].hex(), flush=True)
    elif cmd == "modem":
        # The whole modem image, as Windows' qcpil8626.sys does it (12/2026):
        # ONE metadata parse per boot (a second one answers 4, then hangs),
        # then every load segment in order through SSD command 8 with six
        # words: context, load-segment number (counted over PT_LOAD segments
        # that are not the hash segment), last, 0, length, address. Lengths
        # must be whole 16-byte blocks: the last few bytes of a segment are
        # not encrypted. Every segment is checked against the hash table.
        import hashlib
        f, out_path = sys.argv[2], sys.argv[3]
        d = bytearray(open(f, "rb").read())
        phoff, = struct.unpack_from("<I", d, 28); n, = struct.unpack_from("<H", d, 44)
        ph = [struct.unpack_from("<8I", d, phoff + i * 32) for i in range(n)]
        hoff = [p[1] for p in ph if (p[6] >> 24) & 7 == 2][0]
        hs = bytes(d[hoff + 40:hoff + 40 + 32 * n])
        x = bytes(d).find(b"<?xml"); e = bytes(d).find(b"</SSD_METADATA>", x) + len("</SSD_METADATA>")
        r = call(1, bytes(d[x:e]))
        print("parse", r["ret"], r["status"], "ctx", r["out1"], flush=True)
        if r["ret"] or r["status"]:
            sys.exit(1)
        ctx, k, bad, CH = r["out1"], -1, 0, 0x40000
        for i, p in enumerate(ph):
            t, off, va, pa, fs, ms, fl, al = p
            if t != 1 or (fl >> 24) & 7 == 2:
                continue
            k += 1
            raw = bytes(d[off:off + fs]); want = hs[32 * i:32 * i + 32]
            if fs == 0 or hashlib.sha256(raw).digest() == want:
                continue
            full = fs - fs % 16; out = b""
            for j in range(0, full, CH):
                part = raw[j:min(j + CH, full)]
                payload = struct.pack("<6I", ctx, k, 1 if j + CH >= full else 0, 0, len(part), 0xF00DF00D) + bytes(40) + part
                r2 = call(6, payload, last=8)
                if r2["ret"] or r2["status"]:
                    break
                out += r2["data"][64:64 + len(part)]
            out += raw[full:]
            ok = hashlib.sha256(out).digest() == want
            print("segment", i, "ok" if ok else "FAILED", flush=True)
            if ok:
                d[off:off + fs] = out
            else:
                bad += 1
        if bad:
            sys.exit(1)
        open(out_path, "wb").write(d)
        print("written", out_path)
    elif cmd == "avail":
        svc = int(sys.argv[2], 0)
        print("svc", svc, "available:", [c for c in range(0, 64) if call(4, ctx=svc, last=c)["out1"] == 1])
    elif cmd == "cmd8":
        f = sys.argv[2]; d = open(f, "rb").read()
        md = d[0x2cc8:0x33ac]
        off, ln = int(sys.argv[3], 0), int(sys.argv[4], 0)
        for layout in (0, 1, 2):
            for seg in [int(x) for x in sys.argv[5].split(",")]:
                r = call(1, md)
                r2 = call(5, d[off:off + ln], ctx=r["out1"], last=1, status=layout, out1=seg)
                print("layout", layout, "seg", seg, "ret", r2["ret"], "status", r2["status"], "head", r2["data"][:32].hex(), flush=True)
    elif cmd == "six":
        # svc 7, command argv[3], words argv[4] (comma list, P = data address,
        # C = context from a fresh parse), data = file[off:off+len]
        f = sys.argv[2]; d = open(f, "rb").read()
        cmdid = int(sys.argv[3], 0)
        off, ln = int(sys.argv[5], 0), int(sys.argv[6], 0)
        r = call(1, d[0x2cc8:0x33ac])
        words = []
        for w in sys.argv[4].split(","):
            words.append(0xF00DF00D if w == "P" else r["out1"] if w == "C" else (ln if w == "L" else int(w, 0)))
        payload = struct.pack("<6I", *words) + bytes(40) + d[off:off + ln]
        r2 = call(6, payload, last=cmdid)
        print("cmd", cmdid, "words", sys.argv[4], "ret", r2["ret"], "status", r2["status"], r2["out1"], "head", r2["data"][64:96].hex(), flush=True)
