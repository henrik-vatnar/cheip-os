# System apps: how to improve them

Every Cheip OS app (Phone, Messages, Files, Maps, Novagram, Camera, Mail,
Music, Clock, Settings and the rest) is open: anyone can make it better.
The apps are part of the system, so a change reaches phones with the next
Cheip OS update, never as an update of one app.

The owner approves every change. Nothing reaches phones without that review.

Never written code? [Do it with Claude](APPS-WITH-CLAUDE.md)
([italiano](APPS-WITH-CLAUDE.it.md)): the steps and the messages to paste,
for a change to an app and for a new app.

## Where each app lives

| App | Interface | Logic |
|---|---|---|
| Novagram | `apps/novagram/ui/app.slint` | `apps/novagram/src/` (`tg.rs` Telegram, `ui.rs` screen, `call.rs` calls), tied to the system in `shell/src/ctl_novagram.rs` |
| Maps | `apps/maps/ui/app.slint` | `apps/maps/src/`, tied to the system in `shell/src/ctl_maps.rs` |
| Code | `apps/code/ui/app.slint` | `apps/code/src/` (`buffer.rs` the text, `syntax.rs` the colours, `lint.rs` the problems, `ai.rs` the assistant, `term.rs` the terminal), tied to the system in `shell/src/ctl_code.rs` |
| Calculator | `shell/ui/calculator.slint` | `apps/calc/` |
| Phone | `shell/ui/phone.slint` | `shell/src/ctl_comm.rs`, `shell/src/modem.rs` |
| Messages | `shell/ui/messages.slint` | `shell/src/ctl_comm.rs` |
| Files | `shell/ui/files.slint` | `shell/src/ctl_files.rs` |
| Camera | `shell/ui/screens.slint` (Camera) | `shell/src/ctl_camera.rs`, `shell/src/camera.rs` |
| Mail | `shell/ui/mail.slint` | `shell/src/ctl_mail.rs` |
| Music and Radio | `shell/ui/audio.slint` | `shell/src/ctl_audio.rs` |
| Browser | `shell/ui/browser.slint`, `shell/ui/webchrome.slint` | `shell/src/ctl_browser.rs`, `shell/src/ctl_web.rs` |
| Clock | `shell/ui/clock.slint` | `shell/src/ctl_clock.rs` |
| Weather | `shell/ui/weather.slint` | `shell/src/ctl_weather.rs` |
| Store | `shell/ui/store.slint` | `shell/src/ctl_store.rs` |
| Detox | `shell/ui/detox.slint` | `shell/src/ctl_detox.rs` |
| Settings | `shell/ui/settings.slint` | `shell/src/ctl_settings.rs` |
| Games (2048, Tower) | `shell/ui/games.slint` | `shell/src/ctl_games.rs` |

## The rules every app follows

**Language.** Rust for the logic, Slint for the interface. No other
language, no web views for an app's own screens.

**Look: Material 3 with the phone's accent colour.**
- Colours only from `Theme` (`Theme.primary`, `Theme.surface`,
  `Theme.container-high`, `Theme.on-surface`...). Never a fixed colour for
  something the theme has: the user picks the accent in Settings and every
  app follows it, light and dark.
- Fonts from `Theme.body` and `Theme.display`, icons from `Icons`.
- Rounded shapes as in Material 3: cards 24px, chips and buttons fully
  round, lists with 16px of side margin.
- Motion with `Theme.fast`, `Theme.slow` and `Theme.ease`: short and soft,
  never in the way.

**Sizes.** The app works upright and sideways, on a phone of 360px and on a
tablet. Sideways or wider than 720px, a list and its content sit side by
side (Novagram and Maps show how).

**Speed.** Cheip OS runs on phones with 1 GB of RAM and a slow processor.
- Nothing slow on the interface thread: network, disk and decoding go to a
  thread (`std::thread::spawn` or the app's worker) and come back with
  `slint::invoke_from_event_loop`.
- Long lists draw only what is on screen (see the chat list in Novagram).
- No timer runs when the app is not on screen or the screen is off
  (`ctl_wl::standby()`): that is how a phone lasts the day.

**Words.** Every text the user reads goes through `@tr("...")` in Slint and
`tr("...")` in Rust, in plain English. Then `python3 tools/i18n.py extract`
and `update`, and the Italian in `translations/it/`. Short, clear words: a
button says what it does ("Save", not "OK").

**Privacy.** No tracking, no analytics, no network call the user would not
expect. An app that needs the network or the position asks through the
system's permissions (`shell/src/perms.rs`).

**Back key.** The system back closes the app's innermost layer first (a
sheet, a menu, a viewer), then the app: add your layer to the list in
`shell/ui/main.slint` (look for `novagram` there).

## Working on an app without stepping on someone else

Two people changing the same app without knowing it lose work. So:

1. **Say it first.** Before starting, open an issue with the template
   "Working on an app", or comment on the existing one for that app. The
   bot labels it `app: <name>`. The list of open issues with that label is
   who is working on what right now.
2. **Start from the latest main**, and before opening the pull request
   bring your branch up to date (`git pull --rebase upstream main`). A pull
   request that is behind main is not merged until it is updated.
3. **Small pull requests.** One change per pull request, merged within days,
   is far easier to keep in step than a big one that stays open for weeks.
4. **The overlap check.** When a pull request touches an app that another
   open pull request also touches, the bot comments on both with the link
   to the other, so the two authors can talk before the review.

## What the pull request needs

- Screenshots of what changed, upright and sideways, light and dark when
  colours change. The CI makes Novagram and Maps screenshots by itself
  (`screens-apps.zip` in the Shell run).
- `cargo check` in `shell/` passes (the CI checks it, the run must be green).
- The issue it comes from.

The owner reviews every app pull request (CODEOWNERS), checks it on a phone
when it changes how the app behaves, and merges. It reaches phones with the
next Cheip OS update.

## A new app

New apps are welcome too: a new system app, or a client made for Cheip OS
of a service people use (a chat, a forum, a social network), written in
Rust and Slint so it is light and fast on the phone.

1. Open an issue "New app" first: what it does, why it belongs in Cheip OS,
   which service it talks to and how (its official API, and its terms).
2. The app lives in `apps/<name>/`, built like Novagram and Maps:
   - `ui/app.slint`: the interface, with its own global for its data
   - `src/ui.rs`: the screen's logic, with a `Host` struct for what it asks
     of the system (files, sound, position, notifications)
   - `src/` the rest (network, storage), off the interface thread
   - `src/main.rs`: the app on its own, to try it on a computer
     (`cargo run`), and a `demo` mode for the screenshots
   - `Cargo.toml` with only what it needs
3. Joining it to the system (`shell/src/ctl_<name>.rs`, its place in
   `shell/src/controller.rs` and `shell/ui/main.slint`) can be in the same
   pull request or left to the owner.
4. The owner tries it on a phone before it goes into a build. A new app
   comes in the Store as an app to add, never forced on everyone.

A client of someone else's service only through what that service allows:
its public API and its terms. A client that breaks them (for example by
copying the official app's private protocol) can get its users' accounts
banned, and is not merged.
