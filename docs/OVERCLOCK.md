# Overclock on your port

Settings > System > Performance has two things:

- **CPU top speed**, a slider. It lists the speeds the kernel reports for the
  processor of that device, so it works on every port with no work from you.
- **Overclock**, a switch. It shows "Not available on this processor" until
  the kernel of your device offers extra "turbo" speeds. This page is about
  making that switch work.

Nothing in Cheip OS is tied to one phone here. The switch appears by itself
when the kernel exposes turbo speeds, and the crash guard below protects every
device the same way.

## What the shell looks for

The switch is offered when both of these are true on the running phone:

```sh
cat /sys/devices/system/cpu/cpufreq/boost                             # the file exists
cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_boost_frequencies    # not empty
```

That is the kernel's standard cpufreq boost. With boost off the kernel never
goes above the normal top speed. With boost on, the turbo speeds join the
slider and are marked "(overclock)".

## What to add: turbo steps in the device tree

On a kernel that uses `cpufreq-dt` (most older Qualcomm, MediaTek, Allwinner
and Rockchip SoCs on mainline), the speeds come from the CPU `operating-points-v2`
table in the device tree. A step is a turbo step when it carries `turbo-mode`:

```dts
cpu_opp_table: opp-table-cpu {
	compatible = "operating-points-v2";
	opp-shared;

	/* the steps your SoC already has stay as they are */
	opp-1190400000 {
		opp-hz = /bits/ 64 <1190400000>;
	};

	/* added: only used while Overclock is on */
	opp-1305600000 {
		opp-hz = /bits/ 64 <1305600000>;
		turbo-mode;
	};
	opp-1401600000 {
		opp-hz = /bits/ 64 <1401600000>;
		turbo-mode;
	};
};
```

Rules that decide whether it works:

1. **The clock must be able to make that speed.** Take the frequencies from
   the PLL or clock table of your SoC's clock driver, not round numbers. A
   speed the clock driver cannot produce is dropped or rounded down, and the
   slider will show a step that changes nothing.
2. **Voltage.** If the table of your SoC has `opp-microvolt` on each step,
   every turbo step needs one too, and the CPU regulator must be allowed to
   reach it (`regulator-max-microvolt`). Too little voltage at a higher speed
   is what freezes a phone. If your table has no voltages (the regulator is
   fixed or handled elsewhere), you cannot raise it this way: stay close to
   the stock top speed.
3. **Small steps.** Add one step of about 8 to 10 percent first, test, then
   the next. The Lumia 735 has four turbo steps above its 1.19 GHz, from
   1.3 to 1.6 GHz. Every chip, and every single unit, is different.
4. **Heat.** Check the thermal zones of your device tree have a trip point
   that slows the CPU. An overclock with no thermal limit is how a phone
   gets hot enough to shut down.

Put the change in the device package of your port (the device tree your
kernel package builds), not in the shared Cheip OS packages.

SoCs whose kernel driver is `qcom-cpufreq-hw` (SDM845 and newer) take their
speed table from the firmware, not from the device tree: there is no turbo
step to add and Overclock stays "Not available" on them. The same goes for
`scmi-cpufreq` and Intel or AMD drivers.

## Test it before you ship it

On the phone, over SSH:

```sh
# the turbo steps are there
cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_boost_frequencies

# by hand, without the switch
echo 1 | doas tee /sys/devices/system/cpu/cpufreq/boost
cat /sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq
```

Then load every core for ten minutes at the new top speed and watch the
temperature:

```sh
for i in 1 2 3 4; do (while :; do :; done) & done
watch -n 5 'cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq /sys/class/thermal/thermal_zone*/temp'
# stop it with: kill $(jobs -p)
```

A freeze, a restart or wrong results in those ten minutes means the step is
too high or its voltage too low. Take it out.

## What Cheip OS does once the switch exists

- **Off by default.** Nobody gets an overclock without turning it on.
- **Test run.** Turning it on arms a test: if the phone restarts before ten
  stable minutes have passed, the next start turns Overclock off again and
  Settings says "Turned off: the phone restarted while testing it".
- **Battery Saver** and the screen-off limits still apply: the turbo speeds
  are only reached with the screen on and Battery Saver off.
- **The slider decides.** With Overclock on, the user still picks the top
  speed. Only the steps at or above 600 MHz are listed.

## Graphics

The graphics overclock in Cheip OS is written for the Lumia 735 only and is
switched off there since it stopped the phone from starting. There is no
general switch for other devices yet. If the GPU of your device has an
`operating-points-v2` table and a devfreq governor, the stock speeds are
already used in full.

## In your pull request

Say in the description which steps you added, the voltage of each, the
temperature you reached in the ten minute test and on which unit. A turbo
step nobody has tested on real hardware is not merged.
