#!/usr/bin/env python3
"""Lumia 735 additions to the upstream device tree, applied to the compiled DTB.

Usage: dtb-lumia.py in.dtb out.dtb

1. All four cores: the Windows Phone UEFI parks CPU1-3 with the parking
   protocol (mailbox 0x301000 + n * 0x1000, from the MSM8x26 Lumia ACPI MADT).
   The MPPark memory stays reserved so Linux never overwrites the parked cores.
2. Wi-Fi: the msm8226 dtsi already describes the Pronto core and the WCN3660
   radio but leaves them disabled. Enable them with the PM8226 supplies used by
   the reference design (same as other MSM8926 phones) and the firmware the
   cheip-firmware service copies from the Windows partition.
...
6. Audio: the WCD9306 codec on the SLIMbus (driver in kernel/0008), its MCLK
   pin, supplies and speaker boost, and a QDSP6 sound card ("Lumia 735").
   Added in one piece and test compiled first, so a problem there only
   leaves the phone without a sound card.
"""
import os
import re
import subprocess
import sys

FIRMWARE = "qcom/msm8926/microsoft/superman/wcnss.mbn"
ADSP_FIRMWARE = "qcom/msm8926/microsoft/superman/adsp.mbn"


def block(dts, start):
    """End index (after the closing '};') of the node whose '{' is at or after start."""
    i = dts.index("{", start)
    depth = 0
    for j in range(i, len(dts)):
        if dts[j] == "{":
            depth += 1
        elif dts[j] == "}":
            depth -= 1
            if depth == 0:
                return j + 2
    raise ValueError("unbalanced node")


def set_prop(body, name, value):
    """Set or add 'name = value;' right inside the node text body (first level only)."""
    head_end = body.index("{") + 1
    # only look at properties before the first child node
    first_child = re.search(r"\n\t+[\w@,.-]+ \{", body[head_end:])
    limit = head_end + (first_child.start() if first_child else len(body))
    pat = re.compile(r"\n(\t+)" + re.escape(name) + r"( = [^;]*)?;")
    m = pat.search(body, head_end, limit)
    line = f"{name} = {value};" if value is not None else f"{name};"
    if m:
        return body[: m.start()] + f"\n{m.group(1)}{line}" + body[m.end():]
    indent = re.match(r"\n(\t+)", body[head_end:])
    ind = indent.group(1) if indent else "\t"
    return body[:head_end] + f"\n{ind}{line}" + body[head_end:]


def edit_node(dts, header_regex, fn, start=0):
    m = re.compile(header_regex, re.M).search(dts, start)
    if not m:
        raise SystemExit(f"node not found: {header_regex}")
    end = block(dts, m.start())
    return dts[: m.start()] + fn(dts[m.start():end]) + dts[end:], m.start()


def own_props(body):
    """The node's own properties: its text before the first child node."""
    head_end = body.index("{") + 1
    first_child = re.search(r"\n\t+[\w@,.-]+ \{", body[head_end:])
    return body[head_end: head_end + (first_child.start() if first_child else len(body))]


def new_phandle(dts, taken):
    """A phandle nobody uses yet (also not one handed out in this run)."""
    ph = max({int(x, 16) for x in re.findall(r"phandle = <0x([0-9a-f]+)>", dts)} | taken | {0x100}) + 1
    taken.add(ph)
    return ph


def ensure_phandle(dts, start, taken):
    """Phandle of the node whose header starts at start, adding one if missing."""
    end = block(dts, start)
    body = dts[start:end]
    m = re.search(r"\n\t+phandle = <0x([0-9a-f]+)>;", own_props(body))
    if m:
        return dts, int(m.group(1), 16)
    ph = new_phandle(dts, taken)
    return dts[:start] + set_prop(body, "phandle", f"<{ph:#x}>") + dts[end:], ph


def owner(dts, idx):
    """Start of the line with the header of the node that holds the text at idx
    (for a property written right after its node header, like compatible)."""
    return dts.rfind("\n", 0, dts.rfind("{\n", 0, idx)) + 1


def node_text(name, props, ind, children=""):
    """A node in dtc's own layout; props are 'name = value' strings or flags."""
    lines = [f"{ind}{name} {{"] + [f"{ind}\t{p};" for p in props]
    return "\n".join(lines) + "\n" + children + f"{ind}}};\n"


def add_children(dts, start, make):
    """Append child nodes to the node at start; make(indent) returns their text."""
    end = block(dts, start)
    body = dts[start:end]
    ind = re.match(r"\t*", body).group(0) + "\t"
    close = body.rstrip().rfind("}")
    close = body.rfind("\n", 0, close) + 1
    return dts[:start] + body[:close] + "\n" + make(ind) + body[close:] + dts[end:]


def add_sound(dts):
    """WCD9306 codec on the SLIMbus, its clock, supplies and pins, and the
    QDSP6 sound card. Values from the Windows ACPI tables of this phone
    (DSDT \\_SB.ADSP.SLM1.ADCM.AUDD and its PEP power resources) where they
    exist, otherwise from the downstream msm8226 tree (msm8226.dtsi,
    msm8226-qrd.dtsi, sound/soc/msm/msm8226.c)."""
    if "qcom,apq8096-sndcard" in dts and "slim217,e0" in dts:
        return dts
    taken = set()

    # The APR services added by section 5 in older releases had no dai
    # compatibles and no phandles: the q6afe/q6asm dai drivers would never
    # bind and the card could not point at them. Fix them up in place.
    i = dts.index("remoteproc@fe200000 {")
    apr = dts.index("apr {", i)
    ph_dai = {}
    for svc, dais in (("qcom,q6afe", "qcom,q6afe-dais"), ("qcom,q6asm", "qcom,q6asm-dais")):
        s = owner(dts, dts.index(f'compatible = "{svc}";', apr))
        d = dts.index("dais {", s, block(dts, s))
        d = dts.rfind("\n", 0, d) + 1
        e = block(dts, d)
        body = dts[d:e]
        if dais not in body:
            body = set_prop(body, "compatible", f'"{dais}"')
        dts = dts[:d] + body + dts[e:]
        if svc == "qcom,q6asm" and "dai@0 {" not in body:
            # Front ends: MultiMedia1 plays (Q6ASM_DAI_RX = 2), MultiMedia2
            # records (Q6ASM_DAI_TX = 1). q6asm-dai refuses a node with none.
            dts = add_children(dts, d, lambda ind: (
                node_text("dai@0", ["reg = <0x00>", "direction = <0x02>"], ind) + "\n" +
                node_text("dai@1", ["reg = <0x01>", "direction = <0x01>"], ind)))
        dts, ph_dai[svc] = ensure_phandle(dts, d, taken)
    dts, ph_routing = ensure_phandle(dts, owner(dts, dts.index('compatible = "qcom,q6adm-routing";', apr)), taken)

    # PM8226 regulators (RPM). Windows votes these for the codec in the PEP
    # entry of \_SB.ADSP.SLM1.ADCM.AUDD: S4 1.8 V (buck), L6 1.8 V (vdd-h and
    # vdd-px), L4 1.2 V (vdd-cx), L25 1.775 V (buck helper), same rails as
    # the downstream msm8226.dtsi tapan_codec node. Windows also votes S3
    # 1.3 V, which the RPM keeps on anyway.
    rs = dts.index("qcom,rpm-pm8226-regulators")
    rs = dts.rfind("regulators {", 0, rs)
    ph_reg = {}
    for name in ("s4", "l4", "l6", "l25"):
        re_end = block(dts, rs)
        m = re.compile(rf"^\t+{name} \{{", re.M).search(dts, rs, re_end)
        if not m:
            raise ValueError(f"regulator {name} missing")
        dts, ph_reg[name] = ensure_phandle(dts, m.start(), taken)

    m = re.compile(r"^\t+pinctrl@fd510000 \{", re.M).search(dts)
    dts, ph_tlmm = ensure_phandle(dts, m.start(), taken)
    dts, ph_rpmcc = ensure_phandle(dts, owner(dts, dts.index('compatible = "qcom,rpmcc-msm8226')), taken)
    gp = owner(dts, dts.index('compatible = "qcom,pm8226-gpio'))
    dts, ph_pmgpio = ensure_phandle(dts, gp, taken)

    # PMIC GPIO states. GPIO1 carries the 9.6 MHz codec MCLK (DIV_CLK1, its
    # special function 1); GPIO2 switches the 5 V boost of the speaker driver.
    # From the DSDT: the AUDD PEP entry sets PMIC GPIO index 0 (GPIO1) to a
    # special function output and votes PPP_RESOURCE_ID_DIV_CLK_1_A; AUDD
    # _CRS holds \_SB.PM01 pin 0x608 = (0xC1 << 3), the PM8226 GPIO2
    # peripheral, which downstream calls qcom,cdc-vdd-spkr-gpios (QRD
    # board, "5V external supply for speaker"). Electrical settings as the
    # downstream gpio@c000/c100 nodes: VIN3, CMOS, no pull, src func1.
    ph_mclk_pin = new_phandle(dts, taken)
    ph_spk_pin = new_phandle(dts, taken)
    dts = add_children(dts, gp, lambda ind: (
        node_text("cdc-mclk-state", ['pins = "gpio1"', 'function = "func1"', "output-high",
                                     "power-source = <0x03>", "qcom,drive-strength = <0x02>",
                                     "bias-disable", f"phandle = <{ph_mclk_pin:#x}>"], ind)))

    # The speaker amplifier enable is TLMM GPIO 13, not PM8226 GPIO2: AUDD
    # GPNF maps function 7 to the third GpioIo of _CRS (\_SB.GIO0 pin 13)
    # and PPNF turns function 7 on for ACDB device 14, the speaker. Checked
    # on the phone: SPK DAC with GPIO 13 high plays, with GPIO2 it does not.
    tl = re.compile(r"^\t+pinctrl@fd510000 \{", re.M).search(dts).start()
    dts = add_children(dts, tl, lambda ind: node_text("spk-amp-en-state", [
        'pins = "gpio13"', 'function = "gpio"', "drive-strength = <0x02>",
        "bias-disable", "output-low", f"phandle = <{ph_spk_pin:#x}>"], ind))

    root = dts.index("/ {")
    ph_spk = new_phandle(dts, taken)
    ph_ifd = new_phandle(dts, taken)
    ph_codec = new_phandle(dts, taken)

    # Speaker amplifier as a GPIO switched regulator, so the codec turns it
    # on only while the speaker plays (TLMM GPIO 13). 5 V and the 10 ms
    # start up are guesses for an unnamed amplifier chip.
    dts = add_children(dts, root, lambda ind: node_text("spkdrv-regulator", [
        'compatible = "regulator-fixed"', 'regulator-name = "vdd_spkdrv"',
        "regulator-min-microvolt = <0x4c4b40>", "regulator-max-microvolt = <0x4c4b40>",
        f"gpio = <{ph_tlmm:#x} 0x0d 0x00>", "enable-active-high", "startup-delay-us = <0x2710>",
        'pinctrl-names = "default"', f"pinctrl-0 = <{ph_spk_pin:#x}>",
        f"phandle = <{ph_spk:#x}>"], ind))

    # The codec on the SLIMbus. Enumeration addresses from downstream
    # msm8226.dtsi: PGD [00 01 E0 00 17 02] (codec, device index 1) and
    # IFD [00 00 E0 00 17 02] (interface device, index 0), i.e.
    # manufacturer 0x217, product 0xe0. Reset: TLMM GPIO 72, first GpioIo
    # of AUDD _CRS (downstream qcom,cdc-reset-gpio, active low). Interrupt:
    # TLMM GPIO 68, the GpioInt of AUDD _CRS (downstream wcd9xxx-irq, not
    # used by the driver yet, it is here for headset detection later).
    # MCLK: RPM_SMD_DIV_CLK1 (46). Lumia AUDD _CRS also lists TLMM GPIO 13,
    # purpose unknown: left alone.
    ngd = re.compile(r"^\t+ngd@1 \{", re.M).search(dts).start()
    dts = add_children(dts, ngd, lambda ind: (
        node_text("ifd@0,0", ['compatible = "slim217,e0"', "reg = <0x00 0x00>",
                              f"phandle = <{ph_ifd:#x}>"], ind) + "\n" +
        node_text("codec@1,0", [
            'compatible = "slim217,e0"', "reg = <0x01 0x00>",
            f"slim-ifc-dev = <{ph_ifd:#x}>",
            f"reset-gpios = <{ph_tlmm:#x} 0x48 0x01>",
            f"interrupts-extended = <{ph_tlmm:#x} 0x44 0x01>",
            f"clocks = <{ph_rpmcc:#x} 0x2e>", 'clock-names = "mclk"',
            f"vdd-buck-supply = <{ph_reg['s4']:#x}>",
            f"vdd-buck-helper-supply = <{ph_reg['l25']:#x}>",
            f"vdd-h-supply = <{ph_reg['l6']:#x}>",
            f"vdd-px-supply = <{ph_reg['l6']:#x}>",
            f"vdd-cx-supply = <{ph_reg['l4']:#x}>",
            f"vdd-spkdrv-supply = <{ph_spk:#x}>",
            'pinctrl-names = "default"', f"pinctrl-0 = <{ph_mclk_pin:#x}>",
            "#sound-dai-cells = <0x01>", f"phandle = <{ph_codec:#x}>"], ind)))

    # The card: qcom,apq8096-sndcard is the codec agnostic QDSP6 + SLIMbus
    # machine driver. MultiMedia1/2 front ends on q6asm, SLIMBUS_0_RX (2)
    # and SLIMBUS_0_TX (3) back ends on q6afe, codec DAI 0 = AIF1 playback,
    # 1 = AIF1 capture. Mic wiring as the downstream QRD board: handset mic
    # on AMIC1 with MIC BIAS1, headset mic on AMIC2 with MIC BIAS2, second
    # mic on AMIC3 with MIC BIAS1 (not checked on a Lumia yet).
    asm, afe = ph_dai["qcom,q6asm"], ph_dai["qcom,q6afe"]

    def card(ind):
        i2 = ind + "\t"

        def link(name, label, cpu, codec=None):
            kids = node_text("cpu", [f"sound-dai = <{cpu}>"], i2)
            if codec is not None:
                kids += "\n" + node_text("platform", [f"sound-dai = <{ph_routing:#x}>"], i2)
                kids += "\n" + node_text("codec", [f"sound-dai = <{codec}>"], i2)
            return node_text(name, [f'link-name = "{label}"'], ind, kids)

        kids = "\n".join([
            link("mm1-dai-link", "MultiMedia1", f"{asm:#x} 0x00"),
            link("mm2-dai-link", "MultiMedia2", f"{asm:#x} 0x01"),
            link("slim-dai-link", "SLIM Playback", f"{afe:#x} 0x02", f"{ph_codec:#x} 0x00"),
            link("slimcap-dai-link", "SLIM Capture", f"{afe:#x} 0x03", f"{ph_codec:#x} 0x01"),
        ])
        return node_text("sound", [
            'compatible = "qcom,apq8096-sndcard"', 'model = "Lumia 735"',
            'widgets = "Speaker", "Loudspeaker", "Headphone", "Headphones", "Speaker", "Earpiece", '
            '"Microphone", "Handset Mic", "Microphone", "Headset Mic", "Microphone", "Secondary Mic"',
            'audio-routing = "Loudspeaker", "SPK_OUT", "Headphones", "HEADPHONE", "Earpiece", "EAR", '
            '"AMIC1", "Handset Mic", "AMIC1", "MIC BIAS1 External", '
            '"AMIC2", "Headset Mic", "AMIC2", "MIC BIAS2 External", '
            '"AMIC3", "Secondary Mic", "AMIC3", "MIC BIAS1 External"'], ind, "\n" + kids)

    root = dts.index("/ {")
    return add_children(dts, root, card)


def add_voice(dts):
    """Voice calls: the CS voice services of the ADSP (MVM 9, CVS 10, CVP 11,
    as the msm8916 mainline tree) and a CS-Voice front end on the sound card.
    The modem streams the call to the ADSP; q6voice (kernel/q6voice, out of
    tree) routes it to SLIMBUS_0_RX and takes the mic from SLIMBUS_0_TX."""
    if "qcom,q6voice-dais" in dts or "qcom,apq8096-sndcard" not in dts:
        return dts
    # The card waits for every DAI it names: without the q6voice modules for
    # the running kernel it would never come up, speaker included
    # Off until the modem runs: switched on by /var/lib/cheip/voice
    kver = os.uname().release
    if not os.environ.get("CHEIP_VOICE") and not (
            os.path.exists("/var/lib/cheip/voice")
            and os.path.exists(f"/lib/modules/{kver}/extra/cheip/q6voice-dai.ko")):
        return dts
    taken = set()
    i = dts.index("remoteproc@fe200000 {")
    apr = owner(dts, dts.index('compatible = "qcom,apr-v2";', i))
    ph_v = new_phandle(dts, taken)
    dts = add_children(dts, apr, lambda ind: (
        node_text("service@9", ["reg = <0x09>", 'compatible = "qcom,q6mvm"'], ind,
                  node_text("dais", ['compatible = "qcom,q6voice-dais"', "#sound-dai-cells = <0x00>",
                                     f"phandle = <{ph_v:#x}>"], ind + "\t")) + "\n" +
        node_text("service@a", ["reg = <0x0a>", 'compatible = "qcom,q6cvs"'], ind) + "\n" +
        node_text("service@b", ["reg = <0x0b>", 'compatible = "qcom,q6cvp"'], ind)))
    snd = owner(dts, dts.index('compatible = "qcom,apq8096-sndcard";'))
    return add_children(dts, snd, lambda ind: node_text(
        "voice-dai-link", ['link-name = "CS-Voice"'], ind,
        node_text("cpu", [f"sound-dai = <{ph_v:#x}>"], ind + "\t")))


def main():
    src, dst = sys.argv[1], sys.argv[2]
    dts = subprocess.run(["dtc", "-q", "-I", "dtb", "-O", "dts", src], check=True, capture_output=True, text=True).stdout

    used = {int(x, 16) for x in re.findall(r"phandle = <0x([0-9a-f]+)>", dts)}
    nxt = max(used or {0}) + 1

    # --- 1. SMP through the parking protocol --------------------------------
    for n in range(4):
        def cpu(body, n=n):
            body = set_prop(body, "enable-method", '"microsoft,parking-protocol"')
            return set_prop(body, "cpu-release-addr", f"<{0x301000 + n * 0x1000:#x}>")
        dts, _ = edit_node(dts, rf"^\t\tcpu@{n} \{{", cpu)
    if "mppark@300000" not in dts:
        dts, _ = edit_node(dts, r"^\treserved-memory \{", lambda b: b[:-3] + "\n\t\tmppark@300000 {\n\t\t\treg = <0x300000 0x40000>;\n\t\t\tno-map;\n\t\t};\n\t};\n")

    # --- 1b. Accelerometer ----------------------------------------------------
    # The chip at 0x1e answers WHO_AM_I 0x14: a Kionix KX022-1020. Mainline has
    # no driver under that name, but kxcjk-1013 drives the KX023-1025, which has
    # the same register map, so it goes by that name. Only that name: the I2C
    # device takes its name from the first compatible, and with "kx022-1020"
    # first the driver found no match in its table and gave up (-ENODEV), so
    # auto-rotate never had a sensor (04/12)
    dts = dts.replace('compatible = "kionix,kx022-1020", "kionix,kx023-1025";', 'compatible = "kionix,kx023-1025";')
    dts = dts.replace('compatible = "kionix,kx022-1020";', 'compatible = "kionix,kx023-1025";')
    # The Lumia 830 has no Kionix at 0x1e: nothing answers there, the chip it
    # has at 0x6a (WHO_AM_I 0x61) is not identified yet (#144). Off, so the
    # kernel stops failing on it at every boot
    if '"microsoft,tesla"' in dts and re.search(r"^\t+accelerometer@1e \{", dts, re.M):
        dts, _ = edit_node(dts, r"^\t+accelerometer@1e \{", lambda b: set_prop(b, "status", '"disabled"'))

    # --- 2. Wi-Fi (Pronto + WCN3660) ----------------------------------------
    # Phandles of the PM8226 LDOs in the RPM regulators node
    reg_start = dts.index("qcom,rpm-pm8226-regulators")
    reg_node_start = dts.rfind("regulators {", 0, reg_start)
    reg_end = block(dts, reg_node_start)
    # Windows (DSDT, \_SB.RIVA power votes) also keeps L13 at 1.8 V for the
    # Wi-Fi chip; the Linux DT leaves it out, so add it
    if not re.compile(r"^\t+l13 \{", re.M).search(dts, reg_node_start, reg_end):
        l8 = re.compile(r"^(\t+)l8 \{", re.M).search(dts, reg_node_start, reg_end)
        ind = l8.group(1)
        node = (f"{ind}l13 {{\n{ind}\tregulator-min-microvolt = <1800000>;\n"
                f"{ind}\tregulator-max-microvolt = <1800000>;\n{ind}\tregulator-always-on;\n{ind}}};\n")
        dts = dts[: l8.start()] + node + dts[l8.start():]
        reg_end += len(node)
    ph = {}
    for ldo in ["l3", "l6", "l8", "l10", "l16", "l24"]:
        m = re.compile(rf"^(\t+){ldo} \{{", re.M).search(dts, reg_node_start, reg_end)
        if not m:
            raise SystemExit(f"regulator {ldo} missing")
        end = block(dts, m.start())
        body = dts[m.start():end]
        p = re.search(r"phandle = <0x([0-9a-f]+)>", body)
        if p:
            ph[ldo] = int(p.group(1), 16)
        else:
            ph[ldo] = nxt
            nxt += 1
            body = set_prop(body, "phandle", f"<{ph[ldo]:#x}>")
            dts = dts[: m.start()] + body + dts[end:]
            reg_end += len(body) - (end - m.start())

    def pronto(body):
        body = set_prop(body, "status", '"okay"')
        body = set_prop(body, "firmware-name", f'"{FIRMWARE}"')
        body = set_prop(body, "vddmx-supply", f"<{ph['l3']:#x}>")
        body = set_prop(body, "vddpx-supply", f"<{ph['l6']:#x}>")
        i = body.index("iris {")
        e = block(body, i)
        iris = body[i:e]
        iris = set_prop(iris, "vddxo-supply", f"<{ph['l10']:#x}>")
        iris = set_prop(iris, "vddrfa-supply", f"<{ph['l24']:#x}>")
        iris = set_prop(iris, "vddpa-supply", f"<{ph['l16']:#x}>")
        # Lumia 735 Wi-Fi is single band 2.4 GHz: WCN3620, 19.2 MHz XO (the
        # SoC default "wcn3660a" programs the 48 MHz XO). Digital rail 1.8 V
        # like the other WCN3620 phones, from L8 (Windows votes L8 and L13)
        iris = set_prop(iris, "compatible", '"qcom,wcn3620"')
        iris = set_prop(iris, "vdddig-supply", f"<{ph['l8']:#x}>")
        body = body[:i] + iris + body[e:]
        i = body.index("wcnss {")
        e = block(body, i)
        body = body[:i] + set_prop(body[i:e], "status", '"okay"') + body[e:]
        return body

    dts, _ = edit_node(dts, r"^\t\tremoteproc@fb204000 \{", pronto)

    # --- 2b. Charger: the same settings as the other MSM8226 phones upstream --
    # Without them the PMIC keeps what Windows left, including a minimum input
    # voltage that makes it throttle the charger current to almost nothing.
    # Values from Nokia's own charging profile for the BV-T5A (EFIESP
    # battery.json / BATTERY.PROVISION): VBAT max 4350 mV, IBAT max 1100 mA,
    # 1050 mA between 10 and 45 C, input collapse limit 4300 mV. The stop
    # voltage is kept at 4300 mV (about 98%) in case the battery is not original.
    def charger(body):
        body = set_prop(body, "qcom,fast-charge-safe-voltage", "<4350000>")
        body = set_prop(body, "qcom,fast-charge-high-threshold-voltage", "<4300000>")
        body = set_prop(body, "qcom,fast-charge-safe-current", "<1050000>")
        body = set_prop(body, "qcom,auto-recharge-threshold-voltage", "<4200000>")
        body = set_prop(body, "qcom,minimum-input-voltage", "<4300000>")
        body = set_prop(body, "qcom,fast-charge-current-limit", "<1000000>")
        return set_prop(body, "usb-charge-current-limit", "<1000000>")
    dts, _ = edit_node(dts, r"^\t+charger@1000 \{", charger)

    # --- 3. Real battery voltage (VBAT_SNS) for the battery level -----------
    # Upstream only lists vph_pwr, the system rail: on the charger it reads the
    # charger output instead of the battery, so the level was guesswork.
    if "vbat_sns" not in dts:
        def vadc(body):
            return body[:-3] + "\n\t\t\t\t\tchannel@6 {\n\t\t\t\t\t\treg = <0x06>;\n\t\t\t\t\t\tqcom,pre-scaling = <0x01 0x03>;\n\t\t\t\t\t\tlabel = \"vbat_sns\";\n\t\t\t\t\t};\n\t\t\t\t};\n"
        dts, _ = edit_node(dts, r"^\t+adc@3100 \{", vadc)

    # --- 3b. CPU up to 1.19 GHz (MSM8926): upstream stops the table at
    # 787.2 MHz although the A7 PLL table goes to 1.4 GHz. The shell caps the
    # speed at 787.2 MHz again at boot until /var/lib/cheip/cpu-fast exists
    # (tested on the phone first: a wrong voltage would hang it)
    # --- 3b'. Overclock (0.6.13): 1.3, 1.4, 1.5 and 1.6 GHz as "turbo" steps (the
    # A7 PLL table in the same device tree goes to 1.78 GHz). The kernel
    # only uses them while cpufreq boost is on (Settings > System > Overclock);
    # off by default, and the shell turns it off again after a crash
    def cpu_opp(body):
        for hz in (998400000, 1094400000, 1190400000):
            if f"opp-{hz} " not in body:
                body = body[:-3] + f"\n\t\topp-{hz} {{\n\t\t\topp-hz = <0x00 {hz:#x}>;\n\t\t}};\n\t}};\n"
        for hz in (1305600000, 1401600000, 1497600000, 1593600000):
            if f"opp-{hz} " not in body:
                body = body[:-3] + f"\n\t\topp-{hz} {{\n\t\t\topp-hz = <0x00 {hz:#x}>;\n\t\t\tturbo-mode;\n\t\t}};\n\t}};\n"
        return body
    try:
        dts, _ = edit_node(dts, r"^\topp-table-cpu \{", cpu_opp)
    except (Exception, SystemExit) as e:  # never lose SMP and Wi-Fi over this
        print(f"CPU OPP not added: {e}", file=sys.stderr)

    # --- 3b''. Deep sleep (opt-in, Settings > System): the CPU cores power
    # down when idle (SPM "standalone power collapse") instead of only
    # waiting for interrupts. The SAW nodes are already in the tree; this adds
    # the idle state. Off by default and off again by itself after a crash
    # Deep sleep and the graphics overclock hung the kernel at start on the
    # Lumia 735 (03/12), before any guard could run: never written into the
    # device tree any more, and taken out of older ones
    UNSAFE_DT = False
    if UNSAFE_DT and os.path.exists("/var/lib/cheip/deepsleep") and "qcom,idle-state-spc" not in dts:
        spc_ph = max(used | {0x100}) + 0x50
        used.add(spc_ph)
        def cpus(body):
            body = body[:-3] + (f"\n\t\tidle-states {{\n\t\t\tspc {{\n\t\t\t\tcompatible = \"qcom,idle-state-spc\";\n"
                                f"\t\t\t\tentry-latency-us = <0x96>;\n\t\t\t\texit-latency-us = <0xc8>;\n"
                                f"\t\t\t\tmin-residency-us = <0x7d0>;\n\t\t\t\tphandle = <{spc_ph:#x}>;\n\t\t\t}};\n\t\t}};\n") + body[-3:]
            return re.sub(r"(\n(\t\t)cpu@[0-3] \{)", lambda m: m.group(1) + f"\n\t\t\tcpu-idle-states = <{spc_ph:#x}>;", body)
        try:
            dts, _ = edit_node(dts, r"^\tcpus \{", cpus)
        except (Exception, SystemExit) as e:
            print(f"deep sleep not added: {e}", file=sys.stderr)
    elif (not UNSAFE_DT or not os.path.exists("/var/lib/cheip/deepsleep")) and "qcom,idle-state-spc" in dts:
        dts = re.sub(r"\n\t*cpu-idle-states = <0x[0-9a-f]+>;", "", dts)
        dts = re.sub(r"\n\t*idle-states \{\s*spc \{[^}]*\};\s*\};", "", dts)

    # --- 3d. The other two I2C buses Windows uses (BLSP1 QUP4 and QUP5): on,
    # so the light and proximity sensor can be found (Settings, scan on boot)
    for addr in ("f9926000", "f9927000"):
        try:
            dts, _ = edit_node(dts, rf"^\t\ti2c@{addr} \{{", lambda b: set_prop(b, "status", '"okay"'))
        except (Exception, SystemExit) as e:
            print(f"i2c {addr} not enabled: {e}", file=sys.stderr)

    # --- 3c. Touchscreen: give the Synaptics chip time after power on. Without
    # it the first read after a warm reboot got no answer (-ENXIO) and there
    # was no touch at all until a cold start
    try:
        dts, _ = edit_node(dts, r"^\t+touchscreen@4b \{", lambda b: set_prop(b, "syna,startup-delay-ms", "<0xc8>"))
    except (Exception, SystemExit) as e:
        print(f"touch delay not added: {e}", file=sys.stderr)

    # --- 4. GPU: Adreno 305B, render only -------------------------------------
    # MDSS stays off (the screen is the UEFI framebuffer); the kernel patch
    # 0002 registers the GPU as a headless msm device
    # Graphics overclock (Settings > System > Overclock, applied at the next
    # restart): the Adreno 305 core clock comes from the RPM; one step above
    # the stock 450 MHz. Off again by itself after a crash (cheip-helper)
    def gpu(b):
        b = set_prop(b, "status", '"okay"')
        if UNSAFE_DT and os.path.exists("/var/lib/cheip/oc-gpu") and "opp-533333333" not in b:
            i = b.index("opp-table {")
            e = block(b, i)
            t = b[i:e]
            t = t[:-3] + "\n\t\t\t\topp-533333333 {\n\t\t\t\t\topp-hz = <0x00 0x1fca0555>;\n\t\t\t\t};\n" + t[-3:]
            b = b[:i] + t + b[e:]
        elif (not UNSAFE_DT or not os.path.exists("/var/lib/cheip/oc-gpu")) and "opp-533333333" in b:
            # overclock switched off: the extra step goes away again
            b = re.sub(r"\n\t*opp-533333333 \{[^}]*\};", "", b)
        return b
    try:
        dts, _ = edit_node(dts, r"^\t\tgpu@fdb00000 \{", gpu)
    except (Exception, SystemExit) as e:
        print(f"GPU overclock not added: {e}", file=sys.stderr)
        dts, _ = edit_node(dts, r"^\t\tgpu@fdb00000 \{", lambda b: set_prop(b, "status", '"okay"'))

    # --- 5. Audio DSP (LPASS / ADSP) and its APR services ---------------------
    # The msm8226 dtsi describes the ADSP but leaves it disabled. Windows keeps
    # its firmware (qcadsp8626.mbn) in MainOS: cheip-firmware copies it. The
    # codec (WCD9306) sits behind it on SLIMbus (DSDT \_SB.ADSP.SLM1 at
    # 0xfe12f000, IRQ 163), so the DSP and APR have to run first.
    try:
        def adsp(body):
            body = set_prop(body, "status", '"okay"')
            body = set_prop(body, "firmware-name", f'"{ADSP_FIRMWARE}"')
            i = body.index("smd-edge {")
            e = block(body, i)
            edge = body[i:e]
            if "apr {" not in edge:
                apr = ("\n\t\t\t\tapr {\n"
                       "\t\t\t\t\tcompatible = \"qcom,apr-v2\";\n"
                       "\t\t\t\t\tqcom,smd-channels = \"apr_audio_svc\";\n"
                       "\t\t\t\t\tqcom,domain = <0x04>;\n"
                       "\t\t\t\t\t#address-cells = <0x01>;\n"
                       "\t\t\t\t\t#size-cells = <0x00>;\n"
                       "\t\t\t\t\tservice@3 {\n"
                       "\t\t\t\t\t\treg = <0x03>;\n"
                       "\t\t\t\t\t\tcompatible = \"qcom,q6core\";\n"
                       "\t\t\t\t\t};\n"
                       # 0.6.13: the Windows ADSP firmware answers APR (q6core
                       # came up on the phone), so the audio services follow:
                       # front end streams (asm), routing (adm), ports (afe)
                       "\t\t\t\t\tservice@4 {\n"
                       "\t\t\t\t\t\treg = <0x04>;\n"
                       "\t\t\t\t\t\tcompatible = \"qcom,q6afe\";\n"
                       "\t\t\t\t\t\tdais {\n"
                       "\t\t\t\t\t\t\tcompatible = \"qcom,q6afe-dais\";\n"
                       "\t\t\t\t\t\t\t#address-cells = <0x01>;\n"
                       "\t\t\t\t\t\t\t#size-cells = <0x00>;\n"
                       "\t\t\t\t\t\t\t#sound-dai-cells = <0x01>;\n"
                       "\t\t\t\t\t\t};\n"
                       "\t\t\t\t\t};\n"
                       "\t\t\t\t\tservice@7 {\n"
                       "\t\t\t\t\t\treg = <0x07>;\n"
                       "\t\t\t\t\t\tcompatible = \"qcom,q6asm\";\n"
                       "\t\t\t\t\t\tdais {\n"
                       "\t\t\t\t\t\t\tcompatible = \"qcom,q6asm-dais\";\n"
                       "\t\t\t\t\t\t\t#address-cells = <0x01>;\n"
                       "\t\t\t\t\t\t\t#size-cells = <0x00>;\n"
                       "\t\t\t\t\t\t\t#sound-dai-cells = <0x01>;\n"
                       # front ends: MultiMedia1 plays, MultiMedia2 records
                       "\t\t\t\t\t\t\tdai@0 {\n"
                       "\t\t\t\t\t\t\t\treg = <0x00>;\n"
                       "\t\t\t\t\t\t\t\tdirection = <0x02>;\n"
                       "\t\t\t\t\t\t\t};\n"
                       "\t\t\t\t\t\t\tdai@1 {\n"
                       "\t\t\t\t\t\t\t\treg = <0x01>;\n"
                       "\t\t\t\t\t\t\t\tdirection = <0x01>;\n"
                       "\t\t\t\t\t\t\t};\n"
                       "\t\t\t\t\t\t};\n"
                       "\t\t\t\t\t};\n"
                       "\t\t\t\t\tservice@8 {\n"
                       "\t\t\t\t\t\treg = <0x08>;\n"
                       "\t\t\t\t\t\tcompatible = \"qcom,q6adm\";\n"
                       "\t\t\t\t\t\trouting {\n"
                       "\t\t\t\t\t\t\tcompatible = \"qcom,q6adm-routing\";\n"
                       "\t\t\t\t\t\t\t#sound-dai-cells = <0x00>;\n"
                       "\t\t\t\t\t\t};\n"
                       "\t\t\t\t\t};\n"
                       "\t\t\t\t};\n")
                edge = edge[:-3] + apr + edge[-3:]
            return body[:i] + edge + body[e:]
        dts, _ = edit_node(dts, r"^\t\tremoteproc@fe200000 \{", adsp)
        audio = "ADSP + APR"
        # SLIMbus to the WCD9306 codec: the ADSP frames the bus, Linux joins
        # as a satellite through the NGD controller, its messages over BAM.
        # Addresses and interrupts from the downstream msm8226 tree. The
        # codec (WCD9306) and the sound card go under it in section 6
        if "qcom,slim-ngd-v1.5.0" not in dts:
            bam_ph = max(used | {0x100}) + 0x40
            used.add(bam_ph)
            def soc(body):
                nodes = (
                    f"\n\t\tdma-controller@fe104000 {{\n"
                    f"\t\t\tcompatible = \"qcom,bam-v1.4.0\";\n"
                    f"\t\t\treg = <0xfe104000 0x20000>;\n"
                    f"\t\t\tinterrupts = <0x00 0xa4 0x04>;\n"
                    f"\t\t\t#dma-cells = <0x01>;\n"
                    f"\t\t\tqcom,ee = <0x01>;\n"
                    f"\t\t\tqcom,num-ees = <0x02>;\n"
                    f"\t\t\tnum-channels = <0x1f>;\n"
                    f"\t\t\tqcom,controlled-remotely;\n"
                    f"\t\t\tphandle = <{bam_ph:#x}>;\n"
                    f"\t\t}};\n"
                    f"\n\t\tslim-ngd@fe12f000 {{\n"
                    f"\t\t\tcompatible = \"qcom,slim-ngd-v1.5.0\";\n"
                    f"\t\t\treg = <0xfe12f000 0x35000>;\n"
                    f"\t\t\tinterrupts = <0x00 0xa3 0x04>;\n"
                    f"\t\t\tdmas = <{bam_ph:#x} 0x03 {bam_ph:#x} 0x04>;\n"
                    f"\t\t\tdma-names = \"rx\", \"tx\";\n"
                    f"\t\t\t#address-cells = <0x01>;\n"
                    f"\t\t\t#size-cells = <0x00>;\n"
                    f"\t\t\tngd@1 {{\n"
                    f"\t\t\t\treg = <0x01>;\n"
                    f"\t\t\t\t#address-cells = <0x02>;\n"
                    f"\t\t\t\t#size-cells = <0x00>;\n"
                    f"\t\t\t}};\n"
                    f"\t\t}};\n"
                )
                return body[:-3] + nodes + body[-3:]
            try:
                dts, _ = edit_node(dts, r"^\tsoc \{", soc)
                audio += " + SLIMbus"
            except (Exception, SystemExit) as e:
                print(f"SLIMbus not added: {e}", file=sys.stderr)
    except (Exception, SystemExit) as e:
        audio = f"no ADSP ({e})"
        print(f"ADSP not enabled: {e}", file=sys.stderr)

    # --- 6. Codec (WCD9306) and the sound card ------------------------------
    # Built on a copy and test compiled first: if anything is off, the DTB
    # keeps everything above and just has no sound card
    if "remoteproc@fe200000" in dts and "qcom,slim-ngd-v1.5.0" in dts:
        try:
            new = add_sound(dts)
            if new != dts:
                test = subprocess.run(["dtc", "-q", "-I", "dts", "-O", "dtb", "-o", "/dev/null", "-"],
                                      input=new, text=True, capture_output=True)
                if test.returncode:
                    raise ValueError(test.stderr.strip()[:300])
                dts = new
            audio += " + WCD9306 + sound card"
        except (Exception, SystemExit) as e:
            print(f"sound card not added: {e}", file=sys.stderr)
        try:
            new = add_voice(dts)
            if new != dts:
                test = subprocess.run(["dtc", "-q", "-I", "dts", "-O", "dtb", "-o", "/dev/null", "-"],
                                      input=new, text=True, capture_output=True)
                if test.returncode:
                    raise ValueError(test.stderr.strip()[:300])
                dts = new
            if "qcom,q6voice-dais" in dts:
                audio += " + voice"
        except (Exception, SystemExit) as e:
            print(f"voice not added: {e}", file=sys.stderr)

    # --- 7. Modem (MSS, Hexagon Q6) ------------------------------------------
    # Supplies as the mainline msm8926 boards (htc-memul): MX on L3, PLL on L8,
    # the modem's own rail on S5. Firmware from Windows (cheip-firmware copies
    # it only once the modem is switched on): qcdsp1v28926.mbn is the MBA,
    # qcdsp28926.mbn the modem itself (one ELF, segments inside). Without the
    # files the remoteproc just fails to start, nothing else changes
    modem = "modem off"
    try:
        m = re.compile(r"^\t+remoteproc@fc880000 \{", re.M).search(dts)
        if not m:
            raise ValueError("no remoteproc@fc880000")
        rs = dts.rfind("regulators {", 0, dts.index("qcom,rpm-pm8226-regulators"))
        s5 = re.compile(r"^(\t+)s5 \{", re.M).search(dts, rs, block(dts, rs))
        if not s5:
            raise ValueError("no s5 regulator")
        dts, ph_s5 = ensure_phandle(dts, s5.start(), set(int(x, 16) for x in re.findall(r"phandle = <0x([0-9a-f]+)>", dts)))
        m = re.compile(r"^\t+remoteproc@fc880000 \{", re.M).search(dts)
        end = block(dts, m.start())
        body = dts[m.start():end]
        body = set_prop(body, "mx-supply", f"<{ph['l3']:#x}>")
        body = set_prop(body, "pll-supply", f"<{ph['l8']:#x}>")
        body = set_prop(body, "mss-supply", f"<{ph_s5:#x}>")
        body = set_prop(body, "firmware-name", '"qcom/msm8926/microsoft/superman/mba.b00", "qcom/msm8926/microsoft/superman/modem.mbn"')
        body = set_prop(body, "status", '"okay"')
        new = dts[:m.start()] + body + dts[end:]
        # Memory as Windows lays it out (PLAT\ACPI\dsdt.aml): the modem
        # ELF is linked at 0x08000000 (not relocatable), the MBA at
        # 0x0fe00000, and RFS0 (remote file system, rmtfs) shares
        # 0x0fd80000-0x0ff00000 with the MBA, which is done by then
        mp = re.compile(r"^(\t+)mpss@8000000 \{", re.M).search(new)
        mb = re.compile(r"^(\t+)mba@(d100000|fe00000) \{", re.M).search(new)
        if not mp or not mb:
            raise ValueError("no mpss/mba reserved memory")
        e = block(new, mp.start())
        new = new[:mp.start()] + set_prop(new[mp.start():e], "status", '"okay"') + new[e:]
        mb = re.compile(r"^(\t+)mba@(d100000|fe00000) \{", re.M).search(new)
        e = block(new, mb.start())
        mbody = new[mb.start():e].replace("mba@d100000 {", "mba@fe00000 {", 1)
        mbody = set_prop(mbody, "reg", "<0xfe00000 0x100000>")
        mbody = set_prop(mbody, "status", '"okay"')
        new = new[:mb.start()] + mbody + new[e:]
        if "rmtfs@" not in new:
            new, _ = edit_node(new, r"^\treserved-memory \{", lambda b: b[:-3] + "\n\t\trmtfs@fd80000 {\n\t\t\tcompatible = \"qcom,rmtfs-mem\";\n\t\t\treg = <0xfd80000 0x180000>;\n\t\t\tno-map;\n\t\t\tqcom,client-id = <0x01>;\n\t\t};\n\t};\n")
        test = subprocess.run(["dtc", "-q", "-I", "dts", "-O", "dtb", "-o", "/dev/null", "-"], input=new, text=True, capture_output=True)
        if test.returncode:
            raise ValueError(test.stderr.strip()[:300])
        dts = new
        modem = "modem (MSS) enabled"
    except (Exception, SystemExit) as e:
        print(f"modem not enabled: {e}", file=sys.stderr)

    out = subprocess.run(["dtc", "-q", "-I", "dts", "-O", "dtb", "-o", dst, "-"], input=dts, text=True, capture_output=True)
    if out.returncode:
        raise SystemExit(out.stderr)
    print(f"DTB patched: SMP parking protocol, GPU, Wi-Fi pronto enabled (supplies {ph}), {audio}, {modem}")


if __name__ == "__main__":
    main()
