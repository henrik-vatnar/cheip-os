<p align="center">
  <img src="docs/banner.jpg" alt="Cheip OS on a tablet and two phones: the home with its widgets and the Mail app" width="100%">
</p>

<p align="center">
  <a href="https://cheipstudio-cmyk.github.io/cheip-os/"><b>Website</b></a> ·
  <a href="https://cheipstudio-cmyk.github.io/cheip-os/install.html"><b>Installer</b></a> ·
  <a href="https://cheipstudio-cmyk.github.io/cheip-os/it/">Italiano</a> ·
  <a href="https://cheipstudio-cmyk.github.io/cheip-os/demo/"><b>Live demo</b></a> ·
  <a href="https://t.me/cheipos"><b>Telegram group</b></a> ·
  <a href="https://github.com/cheipstudio-cmyk/cheip-os/releases/latest">Latest release</a> ·
  <a href="https://buymeacoffee.com/M12oPyJwty"><b>Donate</b></a>
</p>

<p align="center">
  <a href="https://buymeacoffee.com/M12oPyJwty"><img src="https://img.shields.io/badge/%E2%9D%A4%20Donate-support%20Cheip%20OS-FFDD00?style=for-the-badge&logo=buymeacoffee&logoColor=black" alt="Donate: support Cheip OS" height="44"></a>
</p>
<p align="center"><b>Cheip OS is made by one developer in his spare time. A donation pays for test phones and keeps old devices out of the bin.</b></p>

**Recycle your old phone.** Cheip OS is an operating system written in Rust on mainline Linux and postmarketOS, tuned to bring end-of-life devices back to life. A healthy detox, a beautiful system, no more e-waste.

Any phone or tablet whose bootloader can be unlocked can run it. It started on a Lumia 735 and the community is bringing it to more phones and tablets: Samsung, OnePlus, Xiaomi, LG, Lenovo, Motorola. The [device list](#devices) updates itself. Every device runs the same shell and apps and gets the same updates.

<p align="center">
  <img src="site/img/novagram-chat.webp" width="19%" alt="Novagram, a Telegram group with reactions and links">
  <img src="site/img/code.webp" width="19%" alt="Code, the editor with an error found by cargo">
  <img src="site/img/code-ai.webp" width="19%" alt="Code, the assistant fixing the error">
  <img src="site/img/code-term.webp" width="19%" alt="Code, the Linux terminal">
  <img src="site/img/novagram-call.webp" width="19%" alt="Novagram, an incoming Telegram call">
</p>
<p align="center">
  <img src="site/img/detox.webp" width="19%" alt="Detox, the apps you keep">
  <img src="site/img/novagram.webp" width="19%" alt="Novagram, the chats">
  <img src="site/img/first-widgets.webp" width="19%" alt="The home with small widgets">
  <img src="site/img/store-android.webp" width="19%" alt="Store, Android apps">
  <img src="site/img/mail.webp" width="19%" alt="Mail, the inbox">
</p>

## What you get

- **A real Linux.** The mainline kernel instead of a vendor kernel frozen years ago, with updates that keep coming over Wi-Fi.
- **Fast on 1 GB.** The home screen and the everyday apps are written in Rust and drawn on the GPU.
- **Android and Linux apps.** One Store with three shelves: Android apps through Waydroid (Aurora Store, F-Droid, VLC, NewPipe), Linux apps (Tuba, Dialect, Console, Chess) and the system's own apps.
- **Yours.** Eleven wallpapers, four icon styles, light and dark, widgets you move like apps, a home grid of 4, 3 or 2 columns.
- **Calm and private.** Detox turns the home quiet. No account, no ads, no analytics.

## Devices

<a href="https://cheipstudio-cmyk.github.io/cheip-os/#works"><img src="https://cheipstudio-cmyk.github.io/cheip-os/devices.svg" alt="Cheip OS devices: official, in testing and in progress, with what works on each" width="100%"></a>

This list updates itself: a pull request for a new device shows up as **in progress**, a merged port as **testing**, and a port becomes **official** once its install steps are tested. Each porter keeps the list of what works on their device in its `device.json`.

Want one ready to go? The **Cheip 735** is a refurbished Lumia 735 with a new battery and a new display, Windows 10 Mobile and Cheip OS side by side: the **Founder Edition** in grey, or the **VIP Edition** with a coloured cover and the Cheip OS logo. Both are in the [shop](https://cheipstudio-cmyk.github.io/cheip-os/#shop).

Something else in a drawer? [Ask for it](https://github.com/cheipstudio-cmyk/cheip-os/issues/new?template=device.yml), or [port it yourself](docs/OFFICIAL-PORTS.md).

## On every device

Current stable version: **0.6.40**.

- Screen and home: widgets, folders, a big clock, portrait and landscape with auto-rotate, every app laid out for a turned phone and for tablets, eleven wallpapers, four icon styles, five icon shapes, light and dark, Night Light, adaptive brightness, gestures or three buttons, smooth GPU graphics, screenshots
- System: quick settings, notifications, lock screen with PIN or pattern, app switcher with memory per app, Do Not Disturb, airplane mode, Detox (one big clock and only the apps you choose), keyboard with copy, paste and clipboard, battery page, compressed swap, signed updates over the air, Windows 10 Mobile kept next to Cheip OS
- Apps: Maps with turn-by-turn guidance and voice, Novagram (Telegram, with calls and voice messages), Store with Android and Linux apps, web browser with tabs (YouTube as a light page, videos in under a second), Mail (Gmail, iCloud, Libero, any IMAP mailbox), Files (photos, videos, PDF, Word), Music, Radio and Podcasts, Clock, Calendar, Notes, Calculator, Weather, Sudoku, 2048, Mines

Calls, SMS and mobile data: the Lumia 735 modem starts and its GPS works without a SIM; reading the SIM is the next step. The Poco F1 port already calls and texts. The camera works on the Mi MAX 3 port, not yet on the Lumia 735.

<p align="center">
<img src="site/img/r/out-l-home.webp" width="46%" alt="Home in landscape"> <img src="site/img/r/out-l-music.webp" width="46%" alt="Music in landscape">
</p>

## Install

Open the [installer](https://cheipstudio-cmyk.github.io/cheip-os/install.html) in Chrome or Edge on a Windows PC, connect the phone and press **Find my phone**: it reads the model and shows the steps for that phone. On the Lumia 735 you need a USB cable and a microSD card; Windows Phone stays on the phone. After the first install, updates arrive on the phone by themselves.

The installer always gives the stable version, the same one phones get over the air.

## Build from source

```sh
cd shell
cargo run                                                    # the shell in a window
cargo test --no-default-features --features screens --lib    # tests
cargo run --release --no-default-features --features screens --bin cheip-screens -- ../screens
```

The last command renders every screen to PNG without a display. The phone image, the packages for 32-bit and 64-bit phones and the signed update repository are built in GitHub Actions. More in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Port it, help build it

News, test builds and help: join the [Telegram group](https://t.me/cheipos).

Cheip OS is one shell on top of a mainline kernel, so most of the work for a new device is the kernel and nothing else. A port lives in its own folder, `devices/<codename>/`, and never changes the shared system. How it all fits: [contributing](CONTRIBUTING.md).

Every system app (Phone, Messages, Files, Maps, Novagram, Camera, Mail...) can be improved by anyone too: where each one lives and the rules they follow are in [docs/SYSTEM-APPS.md](docs/SYSTEM-APPS.md), and [with Claude](docs/APPS-WITH-CLAUDE.md) you can do it without having written code before. Every change is reviewed by the owner and reaches phones with the next Cheip OS update.

- **Never written code? Improve an app or make a new one with Claude:** [step by step guide](docs/APPS-WITH-CLAUDE.md) ([italiano](docs/APPS-WITH-CLAUDE.it.md)), with the messages to paste.
- **Never written code? Port it with Claude:** [step by step guide](docs/PORT-WITH-CLAUDE.md) ([italiano](docs/PORT-WITH-CLAUDE.it.md)). From "will my phone work?" to the Cheip bootloader and Cheip OS on screen, with the messages to paste.
- **Bring it to another phone or tablet, the technical way:** [porting guide](docs/PORTING.md). Any phone with a mainline kernel, 32-bit or 64-bit, from an unlocked bootloader to a pull request. How a port becomes official: [official ports](docs/OFFICIAL-PORTS.md).
- **Hardware of a device that is already in:** each folder in [devices/](devices/) lists what is missing on that device. Talk to its maintainer and send your work to that folder.
- **Unlock the bootloader first:** [brand by brand, with Claude](docs/guides/UNLOCK-BOOTLOADER.md).
- **Modem:** [on a Windows Phone Lumia](docs/guides/MODEM-LUMIA.md) (how the Lumia 735's encrypted modem was brought up) and [on Snapdragon Android phones](docs/guides/MODEM-ANDROID.md).
- **Translate Cheip OS into your language:** [translation guide](docs/guides/TRANSLATE.md). No code needed.
- **Shell and apps:** [architecture](docs/ARCHITECTURE.md) and [development](docs/DEVELOPMENT.md).
- **Security, what is protected and what is not:** [SECURITY.md](SECURITY.md).
- **All the guides:** [docs/guides](docs/guides/README.md).
- **How updates reach each device, and what forks should do:** [updates and channels](docs/OTA.md).

## Credits

[postmarketOS](https://nura.eco) (now Nura) and mainline Linux, [BootShim](https://github.com/imbushuo/boot-shim) and [lk2nd](https://github.com/msm8916-mainline/lk2nd) for the boot chain, [WPInternals](https://github.com/ReneLergner/WPinternals) for the unlock, [fastboot.js](https://github.com/kdrag0n/fastboot.js) for the install over USB, [Slint](https://slint.dev) for the interface toolkit, [Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons) for the app icons.

## License

[GPL-3.0-or-later](LICENSE). Made by [Cheip Studio](https://cheipstudio.org). Not affiliated with any phone maker; device names are trademarks of their owners. Experimental software, use it at your own risk.
