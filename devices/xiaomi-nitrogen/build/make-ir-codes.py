#!/usr/bin/env python3
"""Builds ir-codes.json, the TV code library of the infrared helper (cheip-ir).

    make-ir-codes.py <Flipper-IRDB checkout> <ir-codes.json>

Source: https://github.com/Lucaslhm/Flipper-IRDB (folder TVs), licence CC0-1.0.
Only the protocols the helper can send are taken: NEC, NECext, Samsung32,
RC5, SIRC (12, 15 and 20 bit), RC6. A code set is one remote: a protocol, an
address and the commands of the keys the app has (power volup voldown mute
chup chdown). Raw recordings are kept for the power key only, and only in the
"other" list.
"""
import collections
import json
import os
import re
import sys

KEYS = {
    "power": ("power", "power on", "power off", "on/off", "standby", "pwr", "on_off", "power_toggle"),
    "volup": ("vol_up", "volume_up", "vol+", "volup", "vol_plus", "volume+"),
    "voldown": ("vol_dn", "vol_down", "volume_down", "vol-", "voldown", "vol_minus", "volume-"),
    "mute": ("mute",),
    "chup": ("ch_next", "ch_up", "channel_up", "ch+", "chup", "ch_plus", "program_up"),
    "chdown": ("ch_prev", "ch_down", "channel_down", "ch-", "chdown", "ch_minus", "program_down"),
}
NAMES = {n: k for k, names in KEYS.items() for n in names}
PROTOCOLS = {"NEC": "nec", "NECext": "necext", "Samsung32": "samsung", "RC5": "rc5",
             "SIRC": "sirc", "SIRC15": "sirc15", "SIRC20": "sirc20", "RC6": "rc6"}
# bytes that matter, per protocol: (address, command)
WIDTH = {"nec": (1, 1), "necext": (2, 2), "samsung": (1, 1), "rc5": (1, 1),
         "sirc": (1, 1), "sirc15": (1, 1), "sirc20": (2, 1), "rc6": (1, 1)}
LABEL = {"nec": "NEC", "necext": "NEC ext", "samsung": "Samsung", "rc5": "RC5",
         "sirc": "Sony", "sirc15": "Sony 15", "sirc20": "Sony 20", "rc6": "RC6"}


def blocks(text):
    for blk in text.split("#"):
        d = dict(re.findall(r"^(\w+):\s*(.*)$", blk, re.M))
        if "name" in d:
            yield d


def nice(folder):
    return re.sub(r"(?<=[a-z])(?=[A-Z])", " ", folder)


def parse_file(path):
    """{(protocol, address bytes): {key: command bytes}} and raw power codes"""
    sets, raws = collections.OrderedDict(), []
    for d in blocks(open(path, errors="ignore").read()):
        key = NAMES.get(d["name"].strip().lower())
        if key is None:
            continue
        if d.get("type") == "parsed" and d.get("protocol") in PROTOCOLS:
            proto = PROTOCOLS[d["protocol"]]
            wa, wc = WIDTH[proto]
            a = [int(x, 16) for x in d["address"].split()][:wa]
            c = [int(x, 16) for x in d["command"].split()][:wc]
            sets.setdefault((proto, tuple(a)), {}).setdefault(key, c)
        elif d.get("type") == "raw" and key == "power" and "data" in d:
            data = [int(x) for x in d["data"].split()]
            if 4 <= len(data) <= 400 and sum(data) <= 700000 and all(150 <= x <= 100000 for x in data):
                raws.append({"p": "raw", "f": int(d.get("frequency", 38000)),
                             "k": {"power": data}})
    return sets, raws


def label(proto, a, c):
    return f"{LABEL[proto]} {' '.join('%02X' % x for x in a)}:{' '.join('%02X' % x for x in c)}"


def best_commands(votes):
    """The command most remotes agree on for each key; no two keys share one"""
    chosen, used = {}, set()
    ranked = sorted(((n, k, c) for k, cs in votes.items() for c, n in cs.items()), key=lambda t: -t[0])
    for n, k, c in ranked:
        if k not in chosen and c not in used:
            chosen[k] = list(c)
            used.add(c)
    return {k: chosen[k] for k in KEYS if k in chosen}


def main(root, out):
    brands = collections.OrderedDict()
    files_of = collections.Counter()
    seen = collections.Counter()           # how many remotes use a code set
    other_all = collections.OrderedDict()
    raw_other = collections.OrderedDict()
    for folder in sorted(os.listdir(os.path.join(root, "TVs"))):
        base = os.path.join(root, "TVs", folder)
        if not os.path.isdir(base) or folder in ("Hotels", "Enseo"):
            continue
        mine = collections.OrderedDict()
        for dirpath, _, files in os.walk(base):
            for f in sorted(files):
                if not f.endswith(".ir"):
                    continue
                files_of[nice(folder)] += 1
                sets, raws = parse_file(os.path.join(dirpath, f))
                for (proto, a), keys in sets.items():
                    if "power" not in keys:
                        continue
                    sig = (proto, a, tuple(keys["power"]))
                    seen[sig] += 1
                    cur = mine.setdefault(sig, {"p": proto, "a": list(a), "votes": collections.defaultdict(collections.Counter)})
                    for k, c in keys.items():
                        cur["votes"][k][tuple(c)] += 1
                for r in raws:
                    raw_other.setdefault(tuple(r["k"]["power"]), r)
        if mine:
            ordered = sorted(mine.items(), key=lambda kv: -seen[kv[0]])
            sets = []
            for sig, s in ordered[:10]:
                s["k"] = best_commands(s.pop("votes"))
                s["l"] = label(s["p"], s["a"], s["k"]["power"])
                sets.append(s)
                other_all.setdefault(sig, s)
            brands[nice(folder)] = (0, sets)
    other = [dict(s) for sig, s in sorted(other_all.items(), key=lambda kv: -seen[kv[0]])]
    for i, r in enumerate(raw_other.values(), 1):
        r["l"] = f"Recorded {i}"
        other.append(r)
    data = {
        "source": "Flipper-IRDB, folder TVs, CC0-1.0 (https://github.com/Lucaslhm/Flipper-IRDB)",
        "brands": {b: sets for b, (n, sets) in sorted(brands.items(), key=lambda kv: (-files_of[kv[0]], kv[0]))},
        "other": other,
    }
    with open(out, "w") as f:
        json.dump(data, f, separators=(",", ":"))
    print(len(data["brands"]), "brands,", sum(len(s) for s in data["brands"].values()),
          "code sets,", len(other), "in the list of all")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
