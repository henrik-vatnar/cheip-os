#!/usr/bin/env python3
"""Generate 0002-sm4450-ufs.patch: an SM4450 entry for phy-qcom-qmp-ufs.c with
the UFS PHY tables Xiaomi ships for the Redmi 12 5G (non-G4 rate A, 2nd lane,
rate B), and the PM6450 LDOs UFS and the SD card need for qcom-rpmh-regulator.c.

The tables are converted by register offset from the downstream header
phy-qcom-ufs-qmp-v4-parrot.h (MiCode/Xiaomi_Kernel_OpenSource, sky-t-oss),
so no register name has to be matched by hand.

usage: mk-ufs-patch.py PARROT_H LINUX_SRC OUT_PATCH
"""
import difflib
import re
import sys

# mainline qmp_ufs_offsets (v4): serdes 0, tx 0x400, rx 0x600, tx2 0x800, rx2 0xa00, pcs 0xc00
BLOCKS = [("serdes", 0x000, 0x400), ("tx", 0x400, 0x600), ("rx", 0x600, 0x800),
          ("tx2", 0x800, 0xa00), ("rx2", 0xa00, 0xc00), ("pcs", 0xc00, 0x1000)]


def downstream_tables(text):
    macros = {"COM_OFF": lambda x: x, "PHY_OFF": lambda x: 0xC00 + x,
              "TX_OFF": lambda n, x: 0x400 + 0x400 * n + x,
              "RX_OFF": lambda n, x: 0x600 + 0x400 * n + x}
    regs = {}
    for name, expr in re.findall(r"#define\s+(\w+)\s+((?:COM|PHY|TX|RX)_OFF\([^)]*\))", text):
        m = re.match(r"(\w+)\((.*)\)", expr)
        args = [int(a.strip(), 0) for a in m.group(2).split(",")]
        regs[name] = macros[m.group(1)](*args)
    tables = {}
    for name, body in re.findall(r"phy_calibration (\w+)\[\] = \{(.*?)\};", text, re.S):
        tables[name] = [(regs[r], int(v, 0)) for r, v in
                        re.findall(r"UFS_QCOM_PHY_CAL_ENTRY\((\w+),\s*(0x[0-9A-Fa-f]+)\)", body)]
    return tables


def split(entries):
    out = {b[0]: [] for b in BLOCKS}
    for off, val in entries:
        for name, lo, hi in BLOCKS:
            if lo <= off < hi:
                out[name].append((off - lo, val))
                break
    return out


def c_table(name, entries):
    lines = [f"static const struct qmp_phy_init_tbl {name}[] = {{"]
    lines += [f"\tQMP_PHY_INIT_CFG(0x{o:03x}, 0x{v:02x})," for o, v in entries]
    return "\n".join(lines + ["};", ""])


def phy_patch(src, t):
    a = split(t["phy_cal_table_rate_A_no_g4"])
    l2 = split(t["phy_cal_table_2nd_lane_no_g4"])
    b = split(t["phy_cal_table_rate_B"])
    # SW_PWRDN, SW_RESET and START are done by the driver itself
    a["pcs"] = [e for e in a["pcs"] if e[0] not in (0x04, 0x08, 0x00)]
    assert l2["tx2"] == a["tx"] and l2["rx2"] == a["rx"], "2nd lane differs from lane 1"
    assert not (l2["serdes"] or l2["tx"] or l2["rx"]), "2nd lane table touches lane 1"
    # the 2nd lane table also switches the PCS to 2 lanes (MULTI_LANE_CTRL1)
    a["pcs"] += l2["pcs"]
    assert not (b["tx"] or b["rx"] or b["pcs"]), "rate B touches more than serdes"
    code = "\n".join([
        "/* SM4450 (Ravelin), from the Redmi 12 5G downstream phy-qcom-ufs-qmp-v4-parrot.h */",
        c_table("sm4450_ufsphy_serdes", a["serdes"]),
        c_table("sm4450_ufsphy_hs_b_serdes", b["serdes"]),
        c_table("sm4450_ufsphy_tx", a["tx"]),
        c_table("sm4450_ufsphy_rx", a["rx"]),
        c_table("sm4450_ufsphy_pcs", a["pcs"]),
    ])
    cfg = """static const struct qmp_phy_cfg sm4450_ufsphy_cfg = {
	.lanes			= 2,

	.offsets		= &qmp_ufs_offsets,
	.max_supported_gear	= UFS_HS_G3,

	.tbls = {
		.serdes		= sm4450_ufsphy_serdes,
		.serdes_num	= ARRAY_SIZE(sm4450_ufsphy_serdes),
		.tx		= sm4450_ufsphy_tx,
		.tx_num		= ARRAY_SIZE(sm4450_ufsphy_tx),
		.rx		= sm4450_ufsphy_rx,
		.rx_num		= ARRAY_SIZE(sm4450_ufsphy_rx),
		.pcs		= sm4450_ufsphy_pcs,
		.pcs_num	= ARRAY_SIZE(sm4450_ufsphy_pcs),
	},
	.tbls_hs_b = {
		.serdes		= sm4450_ufsphy_hs_b_serdes,
		.serdes_num	= ARRAY_SIZE(sm4450_ufsphy_hs_b_serdes),
	},
	.vreg_list		= sc7280_ufsphy_vreg_l,
	.num_vregs		= ARRAY_SIZE(sc7280_ufsphy_vreg_l),
	.regs			= ufsphy_v4_regs_layout,
};

"""
    anchor = "static const struct qmp_phy_cfg sc7280_ufsphy_cfg = {"
    assert src.count(anchor) == 1
    src = src.replace(anchor, code + "\n" + cfg + anchor)
    match = """	}, {
		.compatible = "qcom,sc7280-qmp-ufs-phy","""
    assert src.count(match) == 1
    return src.replace(match, """	}, {
		.compatible = "qcom,sm4450-qmp-ufs-phy",
		.data = &sm4450_ufsphy_cfg,
""" + match)


def regulator_patch(src):
    data = """/* shortcut: only the PM6450 LDOs UFS, SD card, USB and Wi-Fi use; add the rest with their types later */
static const struct rpmh_vreg_init_data pm6450_vreg_data[] = {
	RPMH_VREG("ldo5",   "ldo%s5",  &pmic5_nldo,      NULL),
	RPMH_VREG("ldo11",  "ldo%s11", &pmic5_nldo,      NULL),
	RPMH_VREG("ldo13",  "ldo%s13", &pmic5_nldo,      NULL),
	RPMH_VREG("ldo14",  "ldo%s14", &pmic5_nldo,      NULL),
	RPMH_VREG("ldo16",  "ldo%s16", &pmic5_nldo,      NULL),
	RPMH_VREG("ldo19",  "ldo%s19", &pmic5_pldo,      NULL),
	RPMH_VREG("ldo23",  "ldo%s23", &pmic5_pldo,      NULL),
	RPMH_VREG("ldo24",  "ldo%s24", &pmic5_pldo,      NULL),
	RPMH_VREG("ldo25",  "ldo%s25", &pmic5_pldo,      NULL),
	RPMH_VREG("ldo28",  "ldo%s28", &pmic5_pldo,      NULL),
	/* PBS switches: the SD card LDOs (L24B, L28B) only turn on through these */
	RPMH_VREG("pbs-sd",  "vrm.sd", &pmic5_pbs,       NULL),
	RPMH_VREG("pbs-px2", "vrm.px2", &pmic5_pbs,       NULL),
	{}
};

"""
    anchor = "static const struct rpmh_vreg_init_data pm6350_vreg_data[] = {"
    assert src.count(anchor) == 1
    src = src.replace(anchor, data + anchor)
    pbs_ops = """/*
 * PBS resources (downstream RPMH_REGULATOR_TYPE_PBS) live in the VRM block and
 * take one vote, the enable state, at offset 0 rather than 4. A PBS vote starts
 * the PMIC sequence that powers a HW controlled LDO, e.g. the SD card's.
 */
static int rpmh_regulator_pbs_set_enable_state(struct regulator_dev *rdev,
					       bool enable)
{
	struct rpmh_vreg *vreg = rdev_get_drvdata(rdev);
	struct tcs_cmd cmd = {
		.addr = vreg->addr,
		.data = enable,
	};
	int ret;

	ret = rpmh_regulator_send_request(vreg, &cmd, enable);
	if (!ret)
		vreg->enabled = enable;

	return ret;
}

static int rpmh_regulator_pbs_enable(struct regulator_dev *rdev)
{
	return rpmh_regulator_pbs_set_enable_state(rdev, true);
}

static int rpmh_regulator_pbs_disable(struct regulator_dev *rdev)
{
	return rpmh_regulator_pbs_set_enable_state(rdev, false);
}

static const struct regulator_ops rpmh_regulator_pbs_ops = {
	.enable			= rpmh_regulator_pbs_enable,
	.disable		= rpmh_regulator_pbs_disable,
	.is_enabled		= rpmh_regulator_is_enabled,
};

"""
    anchor = "static const struct regulator_ops rpmh_regulator_xob_ops = {"
    assert src.count(anchor) == 1
    src = src.replace(anchor, pbs_ops + anchor)
    hw = """/* XOB type so a fixed regulator-min/max-microvolt becomes its fixed_uV */
static const struct rpmh_vreg_hw_data pmic5_pbs = {
	.regulator_type = XOB,
	.ops = &rpmh_regulator_pbs_ops,
};

"""
    anchor = "static const struct rpmh_vreg_hw_data pmic4_lvs = {"
    assert src.count(anchor) == 1
    src = src.replace(anchor, hw + anchor)
    match = """	{
		.compatible = "qcom,pm6350-rpmh-regulators","""
    assert src.count(match) == 1
    return src.replace(match, """	{
		.compatible = "qcom,pm6450-rpmh-regulators",
		.data = pm6450_vreg_data,
	},
""" + match)


def main(parrot_h, linux, out):
    t = downstream_tables(open(parrot_h).read())
    diff = []
    for rel, fn in (("drivers/phy/qualcomm/phy-qcom-qmp-ufs.c", lambda s: phy_patch(s, t)),
                    ("drivers/regulator/qcom-rpmh-regulator.c", regulator_patch)):
        old = open(f"{linux}/{rel}").read()
        new = fn(old)
        diff += difflib.unified_diff(old.splitlines(True), new.splitlines(True),
                                     f"a/{rel}", f"b/{rel}")
    open(out, "w", newline="\n").write(
        "From: Cheip OS <noreply@cheipos>\nSubject: [PATCH] sm4450: UFS PHY tables and PM6450 LDOs\n\n"
        + __doc__.split("\n\n")[0] + "\n---\n" + "".join(diff))
    print(out, "written")


if __name__ == "__main__":
    main(*sys.argv[1:4])
