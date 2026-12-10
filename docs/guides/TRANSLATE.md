# Translate Cheip OS

Cheip OS speaks English and Italian today. Adding your language needs no
code: one text file, filled in line by line.

## How it works

- `translations/cheip-shell.pot` lists every sentence the system shows (the
  template, in English).
- `translations/<language>/LC_MESSAGES/cheip-shell.po` holds one language.
  `<language>` is the two-letter code: `es`, `fr`, `de`, `pt`, `ar`...
- When the system is built, every `.po` file goes inside it. On the phone:
  **Settings > System > Languages**. The language changes at once, without a
  restart.

Each sentence in a `.po` file looks like this:

```
#: shell/ui/weather.slint:166
msgid "Use my location"
msgstr "Usa la mia posizione"
```

`msgid` is the English, `msgstr` is yours. Leave `msgstr ""` empty and that
sentence stays in English.

## Add a language

1. Fork the project on GitHub.
2. Copy `translations/cheip-shell.pot` to
   `translations/<language>/LC_MESSAGES/cheip-shell.po` (create the folders).
   At the top, under `"Content-Type..."`, add a line
   `"Language: <language>\n"`.
3. Fill in the `msgstr` lines. You can do it in any text editor, or in
   [Poedit](https://poedit.net) (free), which shows one sentence at a time.
4. Open a pull request. Title: "Translation: <language>".

Not on GitHub? Send the file in the
[Telegram group](https://t.me/cheipos) and we add it for you.

## Rules that keep it right

- **Keep the spaces at the start and at the end.** `" events"` becomes
  `" eventi"`, not `"eventi"`: the sentence is glued to a number or a name.
- **Some sentences are pieces.** `"Restart the "` and
  `" to finish the update..."` go around the word phone or tablet. The `#:`
  line tells you where a sentence is used: open that file on GitHub to see
  the whole line.
- **Short.** Phone screens are narrow: if your language is longer than the
  English, choose the shorter way to say it.
- **The same word for the same thing** in the whole file (for example
  always the same word for "app").
- **Write like the phone talks to a person**: plain and direct, no
  technical words when an everyday one exists.

## Using Claude

Paste this into Claude together with the `.pot` file:

```
Translate this gettext template of a phone's interface into <language>.
Fill every msgstr, keep msgid as it is, keep the spaces at the start and the
end of every string, keep the "#:" lines, and keep it short: it is shown on
a phone screen. Use the same word for the same thing everywhere. Give me the
whole .po file.
```

Read it through before sending it: Claude does not see the screens, so a
sentence that is a piece of a longer one may need fixing.

## Keeping it up to date

New versions add sentences. To bring your file up to date with the
template (new sentences added empty, old ones dropped, your translations
kept):

```
python3 tools/i18n.py update
python3 tools/i18n.py check
```

`check` shows how much of each language is done.

## What is not translated yet

Most of the system is. Still in English: a few messages that come from
the code itself (some notifications and pop-up messages), the Store's app
descriptions, and the apps that are separate programs (Novagram, the
browser's own pages). They are being moved into the same files.

## For developers

- In `.slint` files, a visible text is written `@tr("...")`. Run
  `python3 tools/i18n.py mark` to wrap new ones, then
  `python3 tools/i18n.py extract` and `update`.
- In Rust, the Settings rows are translated by their helpers (`h`, `nav`,
  `sw`, `val`, ...); anywhere else wrap the text in `crate::i18n::tr("...")`
  so `extract` finds it.
- `shell/build.rs` builds every `.po` into the program, for Slint and for
  `src/i18n.rs`.
