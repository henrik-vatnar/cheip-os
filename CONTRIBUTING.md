# Contributing to Cheip OS

Cheip OS is one system for many devices. Anyone can help: people with an
old phone and an afternoon, kernel developers, Rust developers, designers
and translators.

## How the project is split

| Part | What it is | Who changes it |
|---|---|---|
| The shared system | boot screen, shell, system apps, system services, updates: `shell/`, `apps/`, `system/`, `packaging/`, `scripts/` | the project owner, with a release. You can propose changes |
| A device | kernel, boot files, install steps, what works: `devices/<codename>/` | its maintainer, the person who ported it |

Every device runs the same shell and the same apps. A port never changes
them: what a device needs goes in its own folder.

## Ways to help

| I want to | Start here |
|---|---|
| Ask for a device | the [device request form](https://github.com/cheipstudio-cmyk/cheip-os/issues/new?template=device.yml), or vote in [#15](https://github.com/cheipstudio-cmyk/cheip-os/issues/15) |
| Port Cheip OS to my device | [docs/OFFICIAL-PORTS.md](docs/OFFICIAL-PORTS.md), then [docs/PORTING.md](docs/PORTING.md). Never written code: [Port it with Claude](docs/PORT-WITH-CLAUDE.md) |
| Improve a device that is already in | its folder in [devices/](devices/): the README lists what is missing. Talk to its maintainer first |
| Fix or improve the shell or an app | "Shared system" below, and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| Improve one app (Novagram, Maps...) | "Cheip apps" below: each app has its own folder in `apps/` |
| Translate | [docs/guides/TRANSLATE.md](docs/guides/TRANSLATE.md): one file per language in `translations/` |
| Report a bug | an issue with the device, the version (Settings, About phone) and the phone report (below) |

## Device ports

1. Fork, and work only in `devices/<codename>/` (the postmarketOS codename).
2. Open a pull request, draft while you work. It is listed as *in progress*
   on the site, in the installer and by the Telegram bot within the hour.
3. A bot checks it: the **Own folder only** check is green when the pull
   request changes one device folder and nothing else. If something is
   wrong, the bot comments with what to fix.
4. When Cheip OS boots on the real device, mark it *Ready for review*. The
   owner merges it and the device becomes *testing*.
5. After that, your own pull requests to your folder merge by themselves
   once the checks pass. Only the step to `ready` waits for the owner.

What goes in the folder, the statuses and the rules are in
[docs/OFFICIAL-PORTS.md](docs/OFFICIAL-PORTS.md).

If your device needs a change in the shared system (a script that assumes
another phone, a missing 64-bit build, a key the shell ignores), open a
**separate** pull request for it and link it from your port.

## System apps

Every system app (Phone, Messages, Files, Maps, Novagram, Camera, Mail and
the rest) can be improved by anyone. Where each app lives, the rules they all
follow (Rust and Slint, Material 3 with the phone's accent colour, upright
and sideways, fast on 1 GB of RAM, every word translatable) and how two
people avoid working on the same thing without knowing it are in
[docs/SYSTEM-APPS.md](docs/SYSTEM-APPS.md). Never written code? [Do it with Claude](docs/APPS-WITH-CLAUDE.md).

In short:

1. Open an issue "Working on an app" (or comment on the open one of that
   app) before starting.
2. Start from the latest main, keep the pull request small, update it from
   main before the review.
3. Screenshots upright and sideways, a green CI run.
4. The owner approves every change. It reaches phones with the next Cheip OS
   update, together with the rest of the system.

## Shared system

Pull requests to the shared system are welcome and stay open until the
owner tests them on the devices already out there and brings them in with
a release. The **Own folder only** check is red on them on purpose: it only
means "this is not a device pull request".

Rules:

- **No device checks in the shell.** Read what the hardware offers at run
  time (is there a modem, a light sensor, a hardware Back key).
- **Nothing that assumes one phone** in `system/`. A step that only one
  device needs belongs in that device's folder, or runs only when its
  hardware is there.
- Anything needing root goes through `system/cheip-helper` and nothing else.
- It has to stay fast on 1 GB of RAM: no new background services, no
  polling under one second.
- UI changes include before and after screenshots.

Working on the shell:

```sh
cd shell
cargo run                                                  # 360x640 window
cargo test --no-default-features --features screens --lib  # tests
cargo run --release --no-default-features --features screens --bin cheip-screens -- ../screens
```

The last command renders every screen to PNG.

## Getting logs from a phone

- With the phone on USB, a full report is rebuilt every 20 seconds at
  `http://172.16.42.1/log.txt` (`system/cheip-report`).
- SSH over the same cable: `ssh user@172.16.42.1`.
- The last crash: `/sys/fs/pstore` after a restart.

Attach the report to issues and pull requests that touch hardware.

## Pull requests

1. One topic per pull request. One device per pull request.
2. Kernel changes as numbered patch files with a header (what, why, how
   tested), not edits to a kernel tree.
3. Say how you tested: on which device, which version, and what you saw.
4. By sending a pull request you agree to license it under GPL-3.0-or-later.

Releases, the stable channel and the signing key stay with the project
owner. How updates reach phones is in [docs/OTA.md](docs/OTA.md).

## Questions

The [Telegram group](https://t.me/cheipos) (its bot knows the devices and
the guides), an issue, or cheipstudio@gmail.com.
