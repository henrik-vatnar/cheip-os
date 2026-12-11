# Cheip OS: notes for Claude Code

Cheip OS is a phone OS built on postmarketOS with its own shell in Rust and
Slint (`shell/`). Its apps are system apps: they ship inside the shell and
reach phones only with a full Cheip OS update, never one by one.

Read before working on an app: `docs/SYSTEM-APPS.md` (where each app lives,
the rules) and `docs/APPS-WITH-CLAUDE.md` (the steps a contributor follows).

## Rules for app work

- Rust for logic, Slint for the interface. No web views for an app's own
  screens, no other languages.
- Colours only from `Theme`, fonts from `Theme.body` / `Theme.display`,
  icons from `Icons`. Material 3 shapes. The user's accent colour must
  follow through, light and dark.
- Works upright, sideways and on tablets (wider than 720px: list and
  content side by side).
- Phones have 1 GB of RAM and a slow CPU: network, disk and decoding off
  the interface thread (`std::thread::spawn`, back with
  `slint::invoke_from_event_loop`); long lists draw only what is visible;
  no timer runs while the app is hidden or the screen is off
  (`ctl_wl::standby()`). Prefer one animation on a container over one per
  item.
- Every user-facing text through `@tr()` in Slint and `tr()` in Rust,
  plain English; then `python3 tools/i18n.py extract` and `update`, and
  the Italian in `translations/it/`.
- Never put API keys, tokens, passwords or signing keys in the code or in
  commits. Users type their own keys in the app. `cheip-os.rsa` and
  anything under `keys/` that is private is never committed.
- A client of someone else's service only through its public API and
  terms.
- No tracking, no analytics, no network call the user would not expect;
  network and position go through `shell/src/perms.rs`.

## Checking work

```
cd shell
cargo check --no-default-features --features screens --lib
cargo test --no-default-features --features screens --lib
cargo build --no-default-features --features screens --bin cheip-screens
CHEIP_ONLY=<app> target/debug/cheip-screens /tmp/shots   # novagram, maps, code, mail...
CHEIP_ONLY=<app> CHEIP_W=1280 CHEIP_H=720 target/debug/cheip-screens /tmp/shots-wide
```

On machines with little memory build with `-j1` or `-j2`. Show the
screenshots to the person before calling the work done.

## Pull requests

One change per pull request, branch up to date with upstream `main`, the
issue it comes from linked, screenshots upright and sideways. The CI run
`Shell (test e screenshot)` must be green. The owner reviews and merges
every change.
