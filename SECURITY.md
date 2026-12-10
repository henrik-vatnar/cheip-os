# Security

Cheip OS runs on old phones that were never designed for it. This page says
plainly what is protected today, what is not, and what cannot be done on
this hardware. It is updated with every release.

## Reporting a problem

Found a security bug? Do not open a public issue. Write to
cheipstudio@gmail.com with the steps to reproduce it and the version
(Settings > About). You get an answer within a week.

## What protects you

| | 0.6.34 (stable) | 0.6.35 (in testing) |
|---|---|---|
| Updates signed with the project's key, checked before install | yes | yes |
| Debug access (SSH) only over the USB cable, never Wi-Fi | yes | yes |
| Screen lock with a PIN or a pattern | yes | yes |
| Interface and apps run as a normal user, not as root | no | yes |
| Privileged actions only through a small helper with a fixed list of commands | partly | yes |
| Saved passwords (Mail, Wi-Fi) and the Telegram session encrypted with a key unlocked by the PIN | no | yes |
| Store apps (Linux) in a private home folder: they do not see other apps' files | no | yes |
| Browser in a sandbox, away from the system's own data | no | yes |
| Permission switches per app: camera, microphone, network | no | yes |

## Being worked on

- **Full disk encryption.** The phone's data partition encrypted at install
  (dm-crypt), unlocked at start. Needs a new install: whoever moves to it
  starts from an empty phone.
- **A separate user for every app.** Today every app runs as the phone's
  user, inside its own folder and sandbox. Next, each app gets its own
  user, as on Android.

## What these phones cannot do

- **Keys inside a security chip.** Recent phones keep keys in hardware that
  never lets them out. On the old chips Cheip OS runs on, that hardware is
  closed to other systems, so the keys are protected by the PIN only.
- **Verified boot.** The phone cannot check that the system was not
  changed, because the bootloader had to be unlocked to install Cheip OS.

## Compared with Android

On a phone still getting Android security updates, Android is safer: it has
verified boot, hardware keys and years of hardening. Cheip OS is for phones
that no longer get those updates, where the alternative is an old Android
with years of known holes, or a drawer.
