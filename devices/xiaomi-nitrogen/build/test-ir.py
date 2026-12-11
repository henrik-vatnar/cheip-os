#!/usr/bin/env python3
"""Checks the infrared helper (cheip-ir) and its code library on a computer.

    test-ir.py <cheip-ir> <ir-codes.json>
"""
import importlib.machinery
import importlib.util
import json
import os
import sys
import tempfile

helper, db = sys.argv[1], sys.argv[2]
tmp = tempfile.mkdtemp()
os.environ.update(CHEIP_IR_DB=db, CHEIP_IR_USER=os.path.join(tmp, "user.json"),
                  CHEIP_IR_TOGGLE=os.path.join(tmp, "toggle"))
loader = importlib.machinery.SourceFileLoader("ir", helper)
spec = importlib.util.spec_from_loader("ir", loader)
ir = importlib.util.module_from_spec(spec)
loader.exec_module(ir)
sent = []
ir.emit = lambda carrier, pulses: sent.append((carrier, pulses))


def run(*args):
    out = []
    ir.print = lambda *a, **k: out.append(" ".join(map(str, a)))
    try:
        ir.main(list(args))
        return 0, "\n".join(out)
    except SystemExit as e:
        return 1, str(e)
    finally:
        del ir.print


def check_pulses(name, carrier, pulses):
    assert pulses and len(pulses) % 2 == 1, (name, "must end on a pulse")
    assert all(isinstance(p, int) and 150 <= p <= 120000 for p in pulses), (name, "odd duration")
    assert 30000 <= carrier <= 60000, (name, carrier)
    assert sum(pulses) < 700000, (name, "longer than 0.7 s")


# every code set of the library makes a sane signal for every key it has
lib = json.load(open(db))
count = 0
for tv_sets in list(lib["brands"].values()) + [lib["other"]]:
    for s in tv_sets:
        for key in s["k"]:
            for _ in range(2):          # RC5 and RC6 toggle
                carrier, pulses = ir.signal(s, key)
                check_pulses(s["l"] + " " + key, carrier, pulses)
                count += 1
print(count, "signals look right")

# known frames
assert ir.nec(0x04, 0x08)[:2] == [9000, 4500] and len(ir.nec(0x04, 0x08)) == 67
assert ir.nec(0x07, 0x02, True)[:2] == [4500, 4500]
assert len(ir.rc5(0, 12, 0)) % 2 == 1
f = ir.sirc(5, 1, 21)
assert f[0] == 2400 and len(f) == 3 * 25 + 2, len(f)
r6 = ir.rc6(0, 12, 0)
# leader 3555 + start, 3 mode, 8 address, 8 command bits (888 each) + toggle bit (1778)
assert r6[:2] == [2666, 889] and abs(sum(r6) - (3555 + 20 * 888 + 1778)) < 900, sum(r6)

# list, sets, send, marks
code, out = run("list")
names = out.split("\n")
assert code == 0 and names[0] == "Samsung" and names[-1] == ir.OTHER, names[:3]
code, out = run("sets", "Samsung")
assert code == 0 and out.split("\n")[0] == "0\tSamsung 07:02\t", out
sent.clear()
assert run("send", "Samsung", "power")[0] == 0 and sent
assert run("send", "Samsung", "volup", "1")[0] == 0
assert run("send", "Samsung", "nokey")[0] == 1
assert run("send", "Nobody", "power")[0] == 1
assert run("send", "Samsung", "power", "99")[0] == 1
assert run("mark", "Samsung", "1", "ok")[0] == 0
assert run("sets", "Samsung")[1].split("\n")[1].endswith("\tok")
sent.clear()
run("send", "Samsung", "power")      # no set given: the one marked ok
assert sent[0][1] == ir.signal(lib["brands"]["Samsung"][1], "power")[1]
assert run("mark", "Samsung", "1", "clear")[0] == 0
assert run("sets", "Samsung")[1].split("\n")[1].endswith("\t")

# your own TV
assert run("custom", "add", "Linsar", "nec", "0x00", "12", "-", "-", "-")[0] == 0
code, out = run("list")
assert out.split("\n")[0] == "Linsar", out[:30]
assert run("sets", "Linsar")[1] == "0\tYours\t"
sent.clear()
assert run("send", "Linsar", "power")[0] == 0 and sent
assert run("send", "Linsar", "volup")[0] == 1               # no such key
assert run("custom", "add", "Linsar", "nec", "00", "12")[0] == 1   # name taken
assert run("custom", "add", "Bad", "nec", "ZZ", "12")[0] == 1
assert run("custom", "add", "Bad", "nec", "100", "12")[0] == 1
assert run("custom", "add", "Bad", "nope", "00", "12")[0] == 1
assert run("custom", "add", "Ext", "necext", "04 F4", "08 F7")[0] == 0
assert run("custom", "del", "Linsar")[0] == 0 and "Linsar" not in run("list")[1]
assert run("custom", "del", "Linsar")[0] == 1
# the guided search: candidates, try one, keep the one that worked
code, out = run("cands", "Samsung")
rows = out.split("\n")
assert code == 0 and rows[0].startswith("b:Samsung:0\t") and len(rows) > 90, (code, rows[:2], len(rows))
assert len({r.split("\t")[0] for r in rows}) == len(rows)             # ids are unique
assert run("cands")[1].split("\n")[0].startswith("o:")                  # unknown brand: all, best first
sent.clear()
assert run("try", rows[0].split("\t")[0], "power")[0] == 0 and sent
assert run("try", "o:99999", "power")[0] == 1 and run("try", "zzz", "power")[0] == 1
assert run("try", rows[0].split("\t")[0], "nokey")[0] == 1
first = rows[0].split("\t")[0]
assert run("custom", "save", "My TV", first, "power", "volup")[0] == 0
assert "My TV" in run("list")[1].split("\n")[:3]
sent.clear()
assert run("send", "My TV", "volup")[0] == 0 and run("send", "My TV", "mute")[0] == 1
assert run("custom", "save", "My TV", first, "power")[0] == 1             # name taken
assert run("custom", "save", "Other", first, "volup")[0] == 1             # power must work
assert run("custom", "save", "Raw", [r for r in rows if r.startswith("o:")][-1].split("\t")[0], "power")[0] == 0
assert run("custom", "del", "My TV")[0] == 0 and run("custom", "del", "Raw")[0] == 0
print("helper commands work")
