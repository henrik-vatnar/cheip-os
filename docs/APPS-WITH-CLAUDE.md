# Improve a Cheip OS app, or make a new one, with Claude

You have never written code? Fine. Most of Cheip OS was written this way:
a person who decides what the app should do and tries it, and Claude (an AI
that writes code) writing the code. This guide takes you from "Novagram
should do this" or "Cheip OS needs a Reddit app" to a pull request the
owner can review and put in the next update.

**How long:** an evening for a small change to an existing app, days for a
new app. Claude writes the code. You say what you want, look at the
screenshots, try it and say yes or no.

**What you never risk:** nothing here touches your phone. Everything is
built and checked on your computer and on GitHub. The owner reviews every
change before it reaches anyone's phone.

[Italiano](APPS-WITH-CLAUDE.it.md)

---

## What you need

- **A computer** with Linux, macOS, or Windows with WSL2 (Ubuntu inside
  Windows). Claude can walk you through installing WSL2.
- **Claude**, with [Claude Code](https://claude.com/claude-code): the
  version of Claude that runs commands and edits files on your computer.
- **A GitHub account** (free).
- A Cheip OS phone helps to try the result, but is not required: the
  screenshots are made on the computer.

The repository has a `CLAUDE.md` file at its root. Claude Code reads it by
itself: the rules of the apps (Rust and Slint, Material colours, speed on
1 GB phones, words to translate, no keys in the code) are already in its
head when you start.

---

## Step 1. Your own copy of Cheip OS

On GitHub open
[cheipstudio-cmyk/cheip-os](https://github.com/cheipstudio-cmyk/cheip-os)
and press **Fork**. Then open Claude Code in an empty folder and paste:

```
Clone my fork of Cheip OS (github.com/<my GitHub name>/cheip-os), add the
original cheipstudio-cmyk/cheip-os as "upstream", and install what is
needed to build the shell in shell/ (Rust, the system libraries listed in
.github/workflows/shell.yml). Then run the shell tests once to show me
everything works. Explain each step in one line.
```

The first build takes a while (10 to 30 minutes, once).

---

## Step 2. Say what you are working on

Before writing anything, open an issue on the original repository:

- **Changing an existing app:** template **Working on an app**. The bot
  labels it `app: <name>`. If someone already has an open issue for that
  app, talk to them there first.
- **A new app:** template **New app**: what it does, why it belongs in
  Cheip OS, which service it talks to and how.

This is how two people never end up changing the same app without knowing.

---

## Step 3a. Improve an existing app

Every app and its files are listed in
[SYSTEM-APPS.md](SYSTEM-APPS.md). Paste to Claude, with your words:

```
I want to improve <app> in Cheip OS: <what you want, as precisely as you
can: what you tap, what should happen, what it should look like>.
Issue: <link of your issue>.

First bring my branch up to date with upstream main and make a new branch.
Read docs/SYSTEM-APPS.md and the files of <app>, then tell me in simple
words what you will change before changing it. Follow CLAUDE.md. When done:
cargo check passes, the tests pass, and show me screenshots of the app
upright and sideways (the cheip-screens binary, CHEIP_ONLY=<app> if the
app has a demo there).
```

Look at the screenshots. Say what is wrong ("the button is too small",
"the list should show the date"), Claude fixes it, again until it is right.

---

## Step 3b. Make a new app

A new app lives in `apps/<name>/`, built like Novagram, Maps and Code.
Paste to Claude:

```
I want to make a new app for Cheip OS called <name>: <what it does, the
screens it has, what you tap>. Issue: <link of your issue>.
It talks to <service> through <its official public API> (link to its
terms: <link>).

Build it like apps/novagram, apps/maps and apps/code: Slint interface in
ui/app.slint with its own global, logic in src/ in Rust, a Host struct for
what it asks of the system, network and disk off the interface thread, a
demo mode with sample data for the screenshots, and src/main.rs to run it
on its own on the computer. Material 3 with the system's Theme colours, it
works upright, sideways and on a tablet. Every text through tr().
No API key or password in the code: the user types their own in the app.

Start with a plan: the screens, the files, what each one does. Wait for my
yes before writing it. Then make it, show me screenshots of every screen,
and run cargo check and the tests.
```

Joining the app to the system (`shell/src/ctl_<name>.rs`, the app list in
`shell/src/controller.rs`, `shell/ui/main.slint`) can be in the same pull
request: ask Claude to do it the way `code` is joined (search for `"code"`
in those files). The owner can also do it.

A client of someone else's service (a chat, a forum, a social network)
only through what that service allows: its public API and its terms.
Copying an official app's private protocol can get its users' accounts
banned, and is not merged.

---

## Step 4. The pull request

Paste to Claude:

```
Bring the branch up to date with upstream main, run cargo check and the
tests again, commit with a clear message and push it to my fork. Then open
a pull request on cheipstudio-cmyk/cheip-os with: what changed and why,
the issue it closes, and the screenshots. Use the pull request template.
```

Then:

- The CI checks it builds and makes screenshots. Its run must be green.
- If another open pull request touches the same app, the bot comments on
  both: talk to the other author before going on.
- The owner reviews it, tries it on a phone, and asks for changes or
  merges it. Paste his comments to Claude and say "fix this".
- Once merged it reaches every phone with the next Cheip OS update. Apps
  are never updated one by one: they come with the system, all together.
- Your name goes in the credits: at the bottom of the app's info page and
  in Settings > About. Add yourself to `shell/credits.json` in the pull
  request (your GitHub name, what you did, the app's id), or the owner adds
  you when he merges it.

---

## Things to tell Claude when it goes wrong

| What happens | What to paste |
| --- | --- |
| The build fails | `The build fails with this error: <paste>. Fix it and explain what was wrong in one line.` |
| It works but is slow | `This is too slow for a phone with 1 GB of RAM. Find what runs on the interface thread or draws too much and fix it.` |
| It looks wrong sideways | `Sideways it looks like this: <screenshot>. Make it use the width, list and content side by side like Novagram.` |
| You are not sure what it did | `Explain what you changed, file by file, in simple words.` |
| Your branch is behind | `Bring my branch up to date with upstream main and solve the conflicts keeping both changes.` |

Questions: the [Telegram group](https://t.me/+pj2vFx7Uemw0MTI8) or an
issue on GitHub.
