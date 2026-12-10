# Unlock the bootloader, with Claude

The bootloader is the first program that runs when the phone turns on.
Locked, it only starts the system the maker put there. To install Cheip OS
it has to be unlocked. This page covers the common brands, and how to let
Claude walk you through the rest.

**Before anything else:**

- **Unlocking erases the phone** on almost every brand. Back up photos,
  contacts and chats first.
- **Write down the exact model code**: on the label under the battery, in
  the box, or in Settings > About. "Redmi Note 8" is not enough: "M1908C3JG"
  is. Two phones with the same name can have different chips and different
  rules.
- **Charge it above 50%.** A phone that dies halfway through can be left
  unable to start.
- **Only use the maker's own tools or well known open source ones.** Never a
  "one-click unlock" program from a random site: those are the usual way
  people get malware on their computer.

Rules change: makers close and open unlock programs, sometimes per country
or per carrier. If something here no longer matches what you see, tell us
in an issue.

## Ask Claude first

Paste this into Claude (or [Claude Code](https://claude.com/claude-code),
which can also run the commands with you):

```
I want to unlock the bootloader of my <brand and model>, model code
<code>, bought in <country>, carrier <carrier or "unlocked">. It runs
<Android version or Windows Phone version>. Tell me first whether it can be
unlocked at all and what I lose (warranty, data, banking apps, Widevine).
Then give me the steps one at a time and wait for me after each one. Ask me
before any command that writes to the phone. Use only the maker's official
tools or well known open source ones.
```

Claude should tell you if your model cannot be unlocked before you start.
If it does not, ask it directly: "Can this exact model code be unlocked?"

## Brand by brand

### Nokia / Microsoft Lumia (Windows Phone)

- Tool: **WPinternals** (open source, runs on Windows).
- The phone stays on Windows Phone while WPinternals unlocks it, then the
  Cheip OS installer takes over. The Lumia 735 path is in the
  [installer](https://cheipstudio-cmyk.github.io/cheip-os/install.html).
- Back up the whole phone with WPinternals before unlocking: it is the only
  way back to Windows Phone.

### Google Pixel and Nexus

- Settings > About phone: tap Build number 7 times, then Developer options >
  **OEM unlocking**.
- Reboot to the bootloader (Power + Volume Down), then from the computer:
  `fastboot flashing unlock` (older Nexus: `fastboot oem unlock`).
- Phones sold by some carriers (often in the US) have OEM unlocking greyed
  out and cannot be unlocked.

### OnePlus

- Developer options > OEM unlocking, then `fastboot flashing unlock` (older
  models: `fastboot oem unlock`).
- Some recent models sold in some countries need an unlock token from
  OnePlus first. Claude can check for your model code.

### Motorola

- Developer options > OEM unlocking.
- In the bootloader: `fastboot oem get_unlock_data`, paste the text on
  Motorola's unlock page (you need a Motorola account), and use the code
  they email: `fastboot oem unlock <code>`.
- Carrier models (Verizon and others) are usually not eligible.

### Xiaomi, Redmi, POCO

- Bind the phone to your Mi account: Developer options > Mi Unlock status.
- On a Windows computer, Xiaomi's **Mi Unlock** tool. It usually makes you
  wait (days) before it allows the unlock.
- On HyperOS phones the rules got stricter in 2024 (an account level
  requirement and a yearly limit) and differ between Chinese and global
  models. Ask Claude what applies to your model code today.

### Samsung

- No fastboot. Developer options > **OEM unlocking**, then Download mode
  (on most models: phone off, hold Volume Up + Volume Down, plug the cable)
  and a long press on Volume Up to unlock.
- US and Canadian Snapdragon models generally cannot be unlocked.
- Flashing is done with **Odin** (Windows) or **Heimdall** (open source).
- Knox is tripped for good: Samsung Pay and Secure Folder stop working even
  if you go back to the stock system.

### Sony Xperia

- Sony gave unlock codes on its developer site for many models. Dial
  `*#*#7378423#*#*` > Service info > Configuration: "Bootloader unlock
  allowed: Yes" means it can be done.
- Unlocking deletes the camera's DRM keys on some models: back them up
  first if the model allows it.

### LG, Huawei, Honor

- LG closed its unlock service in 2021 and Huawei stopped giving codes in
  2018. Some models can still be unlocked through community exploits.
  Claude can tell you if yours is one of them. Otherwise choose another
  phone.

### Tablets (Lenovo, Samsung Galaxy Tab, others)

- Same rules as the phones of the same brand. Lenovo tablets often unlock
  with `fastboot flashing unlock` after enabling OEM unlocking, but some
  need a code from Lenovo's site.

## After the unlock

Go back to the
[guide to put Cheip OS on your phone](../PORT-WITH-CLAUDE.md#step-4-the-cheip-bootloader):
the next step is the small Cheip bootloader that starts Linux.
