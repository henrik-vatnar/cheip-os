# Updates, channels and ports

## Who does what

| | Device maintainer | Owner (Cheip Studio) |
|---|---|---|
| Kernel, drivers, device tree, boot chain of one device | yes, in `devices/<codename>/` | only for his own devices |
| Shell, system apps, Store, site, installer | no | yes |
| Releases and the signing key | no | yes |
| Saying a release works on the device | yes (`tested` in `device.json`) | for his own devices |
| Putting a release on the stable channel | no | yes (`STABLE`) |

Nobody touches the other's part.

## How a port becomes official

1. **Fork.** Anyone can fork and work on a phone. Nothing to do for the owner.
2. **Pull request.** The maintainer opens one that adds only `devices/<codename>/` (see [PORTING.md](PORTING.md)). *Device check* runs on it: the folder must be complete and touch nothing else.
3. **Merge, once.** The owner merges the first pull request of a new device. From then on that folder is the maintainer's.
4. **Later changes go in by themselves.** A pull request from the maintainer named in `device.json`, touching only that folder, merges itself when *Device check* is green (*Device merge* workflow). Two things always wait for the owner: anything outside the folder, and moving the device to `ready`.

## Releases and channels

One release, one version, for every device.

**What is in an update.** The update repository has one folder per
processor family (`armv7`, `aarch64`). In each one:

| Package | What | For whom | Made by |
|---|---|---|---|
| `cheip-shell`, `postmarketos-ui-cheip`, `cheip-app-*` | boot screen, shell, system apps, services | every device | the owner |
| `cheip-device-<codename>` (a device's settings and fixes; its kernel later) | what only that device needs | only the phones that have them installed | its maintainer writes them in `devices/<codename>/`, the release builds and signs them |

A phone asks the repository for newer versions of the packages it has. So
every device gets the shared part with every release, and a device gets its
own packages only when its maintainer changed them. Nothing of one device
is ever installed on another.

**The steps.**

1. The owner changes `RELEASE`. The release builds the shell and the apps
   once per processor family and every device's own packages, all signed
   with the one key that lives only in this repository's secrets.
   Maintainers never sign, and their build files run without access to the
   key.
2. The release goes to the **test** channel. Phones with Test updates on
   (Settings, Developer options) get it.
3. Each maintainer installs it and, if it works, sets
   `"tested": "<version>"` in their `device.json` (a pull request that
   merges itself).
4. The owner writes a version in `STABLE`: it goes to the stable channel.

The web installer gives each device its stable version: the same one its
phones get over the air.

## Device status

| `status` | Test channel | Stable channel | Installer |
|---|---|---|---|
| `port` | yes | no | not listed |
| `preview` | yes | no | listed as Preview |
| `ready` | yes | yes, when tested | listed |

## The installer finds the phone

The installer page asks the browser for the phone on the USB cable and matches its name against `site/devices.json` (USB product names, model numbers, fastboot product). It then shows that phone's status and steps, or the way to ask for it. A new device adds its match rules there.

## Unofficial builds

A fork that wants its own channel generates its own key (`scripts/gen-key.sh`), sets it as its own `CHEIP_APK_KEY` secret and points `DEFAULT_MANIFEST` in `shell/src/update.rs` and the repository in `packaging/postmarketos-ui-cheip/postmarketos-ui-cheip.post-install` at its own Pages URL. Its builds must say they are unofficial. Phones running official builds never install them, and the other way round.

## What is built so far

- [x] Channels test and stable, `STABLE` file, installer on stable
- [x] *Device check* and *Device merge* workflows, `devices/` folders, `tested` field
- [x] Installer that recognises the phone
- [x] The shared packages for 64-bit phones in the same repository (`aarch64`)
- [x] A device's own package (`cheip-device-<codename>`) built in a job without the key, then checked and signed
- [ ] A device's kernel built and signed the same way
- [ ] One image per device and the installer reading its `install.json`
- [ ] A broken release held back for one device only (per-device stable versions)
- [ ] The Lumia 735 files moved into `devices/microsoft-superman-lte/`
