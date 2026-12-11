# Cheip OS changelog

Short notes for people, shown on the phone before an update. Technical details live in the git history.

## 0.6.42
- Notification shade like Android: the first pull shows four quick settings over the notifications, pulling again opens them all with the brightness, following the finger. Notifications open with an arrow to the whole text with Reply and Play under it, and slide away under the finger, the others closing the gap
- Keyboard: hold a letter for its accents (é, ç, ñ, ã, ő and more), slide onto one and let go; a second page of symbols ($ [ ] { } \ | ~ ^ % < > and more) for the terminal
- USB file transfer: files copied from a computer land in your own folders, so Music and Files see them (they went into the system user's folder on some phones)
- Remote: new look, like a real remote, upright and sideways
- App info pages no longer go under the 3-button navigation bar when the phone is sideways
- Lumia web installer: the boot menu is only written on the Lumias Cheip OS supports
- Credits: everyone helping on GitHub (ports, apps, translations, testing) at the bottom of each app's info page and in Settings > About
- Galaxy S4, Nexus 5 and OnePlus 6T: their own fixes reach the phone with updates again (the release had left them out)

## 0.6.41
- Security: system scripts that run as root no longer write through fixed names in /tmp (a local app could plant a link there); /dev/mem only reaches hardware registers, never memory; USB repair access for the developer is off unless switched on in Settings > Developer options. Thanks to the independent researcher who reported it
- Lumias: every part starts on its own: sound no longer waits for Wi-Fi, Wi-Fi, sound and modem can be switched off on purpose for testing, and the phone log starts with one line per part
- Lumia 830: the motion sensor the shared device tree declares (not on this phone) is off
- Hungarian (Magyar), complete, thanks to vigkrisztian
- Redmi 12 5G: all the audio (speaker without hiss, earpiece, mics, headphone jack), display and touch after sleep
- Settings > System: "Sleep with the screen off" switch on phones that support it (Mi MAX 3)

## 0.6.40
- Xiaomi Mi MAX 3: the interface starts (the 64-bit build now runs on every 64-bit processor, the Snapdragon 636/660 included), Wi-Fi, both speakers, the headphone jack and the infrared remote work
- Remote, a new app on phones with an infrared blaster: power, volume, mute and channels for about 100 TV brands, your own TVs, a test screen to find the right codes
- Automatic sleep on phones that support it: with the screen off and nothing going on, the phone sleeps and wakes up in time for alarms, timers and reminders; never during a call, music, Maps guidance or a Novagram call
- Lumia web installer: the boot files are on the site again (the 640 XL setup stopped with "not on the site yet")

## 0.6.39
- Maps: guiding in 3D, the road ahead seen from behind the car with the buildings standing up, the way in blue, day and night looks; a 2D/3D button on the guidance bar
- Notifications: Reply opens a card at the top with the message and the field, the keyboard opens under it and no longer covers what you write; Reply and Play are real buttons with an icon, also on the notification that drops in from the top
- Lumia: the interface stays on the graphics chip after changing the display size (three changes in a row left it drawing with the processor until a restart: slow and hard on the battery)
- Novagram: the photos of the chats load reliably (one stuck photo held up all the others), the list of chats is tried again when it does not come the first time, a clear message when a profile photo is not JPG or PNG
- Novagram and Maps: the Cheip OS loader wherever they wait

## 0.6.38
- Wi-Fi: joining a network with a password from Settings works again (since 0.6.36 it said "Connection failed" on every phone)
- Battery Saver with each phone's own numbers: how many cores stay on and the top speed come from its processor (half the cores on the Lumias, only the efficient cores on big.LITTLE phones), and Settings says them
- Camera: the preview shows again on the phones that use libcamera's software processing (OnePlus 6T, LG G8X)
- Lumia 830, Lumia 640 LTE and Lumia 640 XL: Cheip OS installs on them from the web installer, with their own device tree
- LG G8X: the one-click install starts the phone without the computer
- One-click install from the web installer for the OnePlus 6T, the LG G8X and the Xiaomi Mi MAX 3

## 0.6.37
- Code, a new app in the Store for people who write code: an editor with colours for 16 languages, tabs, undo, find and replace, brackets and indents done for you; errors found as you write and by the real tools (cargo, Python, Node, gcc, shell); an assistant that explains and fixes the file with your own Anthropic or OpenAI key; a Linux terminal inside the app; files shared or exported in one tap
- Novagram: profile photos everywhere, your own photo changed from the app, the profile of a person, group or channel with its bio, a tap on a quote jumps to that message, swipe a message to the left to answer it, reactions, links that open in the Browser
- Novagram: answer a message or play a voice message from the notification, its own photo viewer (pinch, double tap, swipe between photos), video player and music bar
- Novagram: a call coming in while you are in another app shows as a banner at the top with the Novagram mark; mute, block, clear or leave a chat from its menu
- Home: the pages follow the finger and settle in one smooth move, the icons no longer animate one by one when the page turns

## 0.6.36
- Maps: the kinds of places (restaurants, cafés, supermarkets, fuel, pharmacies, parking, hotels) show as red dots around you, the nearest first, from OpenStreetMap; a tap on a dot opens the place. Tap the same kind again to clear them
- Maps: your position comes only from the GPS or from the Wi-Fi networks around you, never guessed from the internet connection (it could put you in another town)
- Battery: Maps left open with the screen off no longer keeps the GPS and the position lookups going (it could empty the battery in a night)
- Search results stand on the map as red dots too

## 0.6.35
- Maps, the official map of Cheip OS: the map of OpenStreetMap drawn on the phone, places and addresses, kinds of places one tap away, the way by car, on foot or by bike, guidance turn by turn with a voice, sideways too. In the Store, to add
- Novagram calls: call the person of a chat, calls coming in ring over everything, end-to-end encrypted with Telegram's own call engine
- GPS also without a SIM, and the position from the Wi-Fi around when the GPS has no fix yet (Maps, Weather)
- Lock screen: the PIN opens at its last digit, no OK key
- Show frame rate (Developer options) shows the frames per second again
- Novagram and Maps laid out for a turned phone and tablets
- Lumia 735: the modem starts. Its firmware, locked by Windows Phone, is unlocked on the phone itself and the modem comes up with its IMEI. Calls, texts and mobile data still to be tried with a SIM
- A SIM put in while the phone is on is found within a minute (its PIN screen comes up), and after the PIN the phone joins the network by itself
- Detox: Phone and Messages always on its screen, no longer in the list to choose from; all its apps the same size
- Lock screen: the PIN pad and the pattern in the middle of the screen
- Browser: a video in full screen hides the address bar and the status bar; YouTube videos start sooner
- Every ported device gets this update, each with its own packages: the shell and the apps are the same for all, the kernel and the fixes of a device come from its own folder. 64-bit phones get their own build
- Novagram, a Telegram client made for Cheip OS: sign in, chats, groups and channels, messages, photos, sending, notifications, the system's colours and fonts. In the Store, to add. First version
- Novagram: voice messages, recorded holding the microphone (slide left to throw away, up to keep recording hands free) and played with their waveform; photos and files sent from the phone's folders; a long press chooses messages to reply to, copy, forward or delete; bots' buttons and keyboards; a new chat with your Telegram contacts or anyone's @name; files saved to Downloads; pictures on the whole screen; Share from other apps asks which chat. In the phone's language. Telegram calls are announced, answering them in Novagram comes later
- Mail 1.1: search in a folder, stars, move to a folder, Cc and Bcc, a draft is kept when you close, a notification for new mail if you turn it on in the app's settings, clearer words when something goes wrong
- App updates on their own: a new version of one app shows in the Store with its own Update button and progress
- Tablets: Settings says tablet where it said phone, Wallpaper & home shows the real sideways home, and Home grid has its own choice of columns
- Display size in Settings, Display & touch: small, default or large
- Gestures with the screen turned sideways work from the bar: a finger on the very edge of the glass was not felt at all
- Sheets show all of their content: the app list of Detox scrolls to its end with Done in reach, Install is there for an APK opened in Files, the file and widget pickers keep their buttons
- Browser: a tap on a file the page cannot show (an APK, a zip) downloads it, with its progress in the notification shade
- Browser on tablets: tabs on top, a toolbar with back, forward, reload and the address, and the pages sites make for computers
- Browser, YouTube: one helper per video at low priority (two used to start and take a third of the memory)
- Files: an APK of an app you already have says Update
- About: the device name can be changed; Bluetooth and the network show it
- Folders open smoothly with Android apps inside
- Camera, the look of Camera Lite: flash, self-timer (3 or 10 seconds), 4:3 or 16:9 and a grid on top, every lens as a pill over the picture, Photo and Video under it, a round thumbnail of the last shot. On phones whose camera Linux can drive
- Settings, Notifications: a switch for every app under Do Not Disturb (Store, Browser, Files, System and updates and the rest)
- Camera on its side: the chips in a column on the left, the picture over the whole height; a level line as an option
- RAM swap follows the device: the slider goes up to its own memory (6 GB on a 6 GB phone, 1 GB on the Lumia), and a new install starts at half of it
- Sound on the Lumia 735: videos in the browser play (the sound card refused the player's format, so they never started), and two sounds can play at once
- Saved passwords are encrypted: the mail password lives in a vault whose key only your PIN or pattern opens, at the first unlock after a restart. The PIN itself is no longer kept as a quick hash. With no screen lock they are encrypted too, but without a secret of yours behind them: Settings, Security says which of the two you have
- Linux apps from the Store cannot read the data of Cheip OS' own apps (preferences, mail, the Telegram session, the browser's cookies), and no program can read the interface's memory
- The Telegram session of Novagram is sealed with the same key as the passwords
- The browser is kept out of the mail, the Telegram session and the preferences too
- Every Linux app from the Store has a home of its own: its settings, logins and caches are its alone, no other app sees them. Documents, Downloads, Pictures, Music and Videos stay shared. Apps installed before start fresh (sign in again)
- Permissions for every app, in Settings > Apps > the app: camera, microphone, network and notifications with a switch each. Cheip OS' own apps obey them, Linux apps from the Store are held to them by their sandbox (camera and microphone start off), Android apps show what they ask for and are switched in Android itself
- Running as the phone's normal user, completed: joining and forgetting Wi-Fi networks, auto-rotate and automatic brightness on phones that use the sensor service, Ready at start for Android
- Settings on every phone: the overclock line shows that phone's own top speed, deep sleep shows what the processor really does
- New options in the gear of Mail, Clock (snooze length), Notes (sort by) and Calendar (reminder for new events)

## 0.6.34
- New Mail app: inbox and folders, reading with attachments, reply, reply all, forward, write. Gmail (with an app password), iCloud, Yahoo, Libero, Virgilio, Aruba, Tiscali and any IMAP mailbox. It talks only to your mail server and only while it is open
- Browser, YouTube: home and search are a light page of their own (results in about 2 seconds), and videos start in under a second. YouTube had started refusing most videos to the player Cheip OS used, so the browser waited for the slow fallback and stayed on "Opening the video". If a video really cannot play, a page says so with a Try again button
- Browser: smoother pages. The browser was freeing its caches and collecting memory all the time on the phone, then decoding the same pictures again
- More free RAM with nothing open: Android no longer starts by itself after boot and the browser is no longer kept loaded in the background (about 400 MB together). Settings, Android apps, Ready at start brings the old behaviour back for whoever wants Android apps to open faster
- Battery with the screen off: the processor stays at its lowest speed with the extra cores off, the graphics chip at its lowest step
- Fixed: the system could think the screen was still off after turning it on, which kept Wi-Fi in power save and made pages stop loading

## 0.6.33
- Android apps open and stay usable: the shell no longer shut Android down when the fixed graphics memory was full (the kernel takes the rest from the reserve since 0.6.31), and no longer paused Android under an app that was opening again
- Android in pause keeps its memory for 3 minutes, so going back to an app is quick; after that its memory goes to the compressed swap
- More free RAM: graphics memory reserved at start 64 MB (it was 192 MB in 0.6.30). On the Lumia 735, free RAM at the home went from 130 to over 400 MB
- Memory rules for the compressed swap, as on Android and ChromeOS: idle app memory is compressed before the files apps run from are dropped (reading them back from the microSD kept the processor waiting)
- Mesa's shader compiler is no longer locked in RAM by the shell (20 MB)
- Browser: YouTube videos play straight from their file with the system player, without YouTube's scripts (they kept the processor busy for two minutes)
- Recent apps: the memory bar is RAM plus swap again, with Android and the swap shown
- Volume: the lowest steps are really quiet for the browser, Android and Linux apps too

## 0.6.32
- RAM: a sleeping Android (no Android app open) now really gives its memory back: it goes into the compressed swap instead of staying in RAM
- RAM: 64 MB more for apps. The graphics memory reserved at start is 128 MB again; what Android or the browser need beyond it is taken only while they use it
- Recent apps: the RAM bar shows Android again, and the swap has its own line that is never cut
- Volume: the lowest steps are really quiet. Browser, Android and Linux apps followed the ring volume when it was higher than the media volume
- Site: one system for every old phone and tablet, the devices first

## 0.6.31
- Closing an app: the home icons stay still while the window flies back into its icon (they jumped a few pixels at the end)
- App icons sink when pressed and spring back with a small bounce
- Panels (sheets) open with a long soft deceleration and close quickly, as in Material 3

## 0.6.30
- Graphics memory no longer runs out: buffers that do not fit in the fixed 192 MB block now come from the rest of the reserved memory. The browser on the GPU, YouTube and Android no longer make the screen flash or the apps crash
- Android apps draw on the GPU again: an Android that had fallen back to drawing on the processor (apps stuck on their first screen) gets the GPU back
- Android gives its RAM back when no Android app is open: its memory goes into the compressed swap and comes back fast when you open an app
- Volume: the sound chip refused every change (negative levels read as options), so it stayed loud and music crackled. The slider now really moves it
- Browser: videos play (YouTube). GStreamer could not load its decoders inside the browser's sandbox

- Sound & vibration: alarms and timers have their own volume and three alarm sounds to choose from (Sunrise, Bells, Wake up), with a preview
- Music no longer crackles at full volume: the top of the slider is lower on the speaker and on headphones
- The unlock tick plays when you really unlock (swipe or PIN), not when the screen wakes
- Screenshots and the pictures in recent apps are no longer dark: the brightness and Night Light layers stay out of them
- Recent apps: the bar is the RAM only, with the real split between system and Android (Android counted its shared memory once per app, so the system looked like 1 MB); the swap has its own line
- The swap file on the microSD is gone: only the compressed swap in RAM, up to 1 GB. A file left by an older version is removed at start
- Android goes to sleep through lxc directly: the old command took a whole core for seconds
- Linux apps: tapping a terminal (Console) or a field that already had the focus opens the keyboard

- New system sounds: soft ticks for lock and unlock, a two-note sound when the charger goes in and out, a gentler low battery, three new notification tones and three ringtones
- Alarms and timers ring with their own sound (a rising bell), not the ringtone
- Landscape: every sheet that does not fit (Calendar's new event and the others) scrolls, its buttons are always reachable
- Landscape: the home gesture on the bar has a taller strip and needs a longer swipe for the recent apps, a home swipe no longer turns into nothing
- Lock and unlock: two soft ticks instead of the beeps
- Location: the switch in Settings is the same as the tile in quick settings
- The shell no longer restarts when the graphics memory is full for a moment (Android and the browser open): it skips a frame instead
- Linux apps: a secret store for logins, Flare no longer stops at start; GTK apps on the GPU renderer by its current name
- Linux apps: a dialog (an error, a question) is shown and gets the touches; before, it stayed hidden and the app ignored every touch
- Smooth again: the shell stays in RAM as a whole (0.6.26 let its memory go to the swap to save RAM, and every touch waited for it), and a sleeping Android is no longer pushed to swap by hand (opening it again took minutes)
- New wallpapers in Material shapes instead of the blurred ones: Bloom (flowers), Aurora (waves at night), Ember (warm stripes), Ocean (rings of blue), Moss (pebbles), Dusk (sunset hills), Midnight (black for OLED)
- Keyboard: the edit bar says what each key does (Select all, Copy, Cut, Paste, Clipboard)
- RAM swap up to 1 GB, all compressed in RAM: no swap file on the microSD any more (it made the phone stall)
- Settings > System: one line for the swap, the same total as the widget and the recent apps

## 0.6.26
- Sound from the loudspeaker: the amplifier is switched by its own line (found in the Windows tables), the codec starts by itself at boot, the volume keys work on speaker, earpiece and headphones. A tap outside the volume panel closes it
- Songs opened from Files play in the Music player: on the lock screen and in the shade, they stop when the player is closed. Tapping the player there opens what is playing
- Settings > System > Date & time: Time zone opens the list of zones, Set time automatically is there too
- Android: apps are no longer closed when you go home (the graphics memory was read wrong). Android sleeps 8 s after you leave it and its apps stay as they were. Download, Pictures, Music and Documents are the same folders in Android and in Files. Uninstalled apps no longer come back
- Two fingers reach the browser and Android apps: pinch to zoom and pan
- Browser: drawn with the GPU, smoother scrolling. Cookies and logins are kept (no more cookie questions every time). A download asks where it goes (Downloads, Pictures, Music, Documents or a folder in them), with a notification when it is ready. Sending a file to a site opens the same Cheip OS picker. Bookmarks (a row under the address, hold one to remove it) and Add to home screen with a name and an icon. Pages no longer open hugely zoomed. Faster pages in the browser settings: half the resolution, much less work
- Linux apps: drawn with the GPU, menus and dropdowns stay on screen, no keyboard over an open menu. Open and Save use the Cheip OS picker. Dialect starts again. New in the Store: Warp, Flare, Dino, Komikku, Solanum
- Keyboard: icons, Copy and Cut after Select all, Paste and a clipboard with the last 5 copied texts (from apps and web pages too). Keys type the moment you touch them, backspace repeats when held and works in web pages. Shorter in landscape
- Landscape: the home has the date on one line at the top and the apps across the whole width (the big clock stays a panel on the left), a centred dock. Detox with the clock on the left, Messages with Start chat on the right, 2048 with the score beside the board. Timer, Stopwatch, time pickers, Camera, Phone, Store and Radio fixed; the tabs on the left always change the right side. Easier gestures from the bar
- Home: hold an app in the dock and drag it to swap places. In a folder, hold an app for its menu; hold a folder to edit the home or delete the folder (its apps stay). The clock widget answers a long press in landscape
- Status bar: Do Not Disturb and Bluetooth icons, mobile network with bars and 4G/3G/2G (ready for the modem)
- Colours: the theme colour only on icons, buttons and highlights, backgrounds and cards stay neutral. New AMOLED black with the Lumia colours. Detox follows the theme colour. The home key of the three buttons fills and turns under the finger
- RAM swap (was RAM boost): 1 to 4 GB, the first GB compressed in memory, the rest a file on storage
- Clock: your own time zone is the first clock (no more New York, London and Tokyo by default), every other city has a remove button and Add a city is at the end of the list. In landscape the world clock, the alarm ringing and the call screen are laid out side by side, the music player shows the title again, the shade no longer cuts the brightness slider
- Screenshots: power and volume down together, the screen flashes and the picture goes to Pictures > Screenshots (Files > Images)
- Browser: hold a word to select it, keep holding and move to select more; Copy, Select all and Search over the page
- SIM: the SIM PIN (or PUK) screen comes first after the start when the card asks for it. Location tile in quick settings for the GPS
- Android sleeping in the background gives its memory to the compressed swap at once: much less RAM used at the home
- Files: with Show hidden files on, system folders (.cache, .config, .local) can be looked at but not deleted, renamed or moved
- Night Light much softer. The charging bolt sits in the middle of the battery. Delete dialogs no longer put the text under the buttons, the last app of the Detox list is no longer cut off, and going home closes every sheet and popup left open
- Less memory: 64 MB more free when Android is not set up, about 37 MB less for the shell (only the chosen wallpaper is kept in memory), and the shell's unused memory can go to the compressed swap
- Battery: with the screen off the Wi-Fi goes into power save (it was always fully on), much less drain at night
- Calls, texts, mobile data and GPS: the parts on the Cheip OS side are ready (call audio through the earpiece, loudspeaker and mic, SIM PIN, automatic mobile data with the operator's settings, Location tile). They work once the modem starts: the modem itself is not on yet

## 0.6.25
- Time zone: pick it in Settings > System > Date & time, in Clock, and at the first start (before the date and the time). Every zone of the world, searchable
- Set time automatically (from the internet) can be turned off, then Set date and time by hand
- Lock screen and PIN pad turn too: clock on the left, notifications and unlock on the right, nothing under the shortcuts
- Recent apps in landscape: a row of landscape cards, swipe sideways to move, up to close
- Audio: found why the codec crashed the phone when switched on (a kernel bug in the SLIMbus register access). Fixed in the kernel, the codec stays off until it is tested

## 0.6.24
- Browser: it could stay frozen on a grey page (started in the background, then paused before its window was up). Fixed
- Android apps: the memory guard closed them as soon as RAM looked full, with the swap still empty (Aurora never opened). Now it waits until the swap is really used
- Auto-rotate: left and right were swapped; the turn is smoother. The home and the notification shade turn too (with auto-rotate on)
- Three-button navigation in landscape: a column on the right instead of a stretched bar; on tablets the keys stay together
- Notification shade in landscape: quick settings on the left, notifications on the right
- Store, Files, Music, Radio and Weather on a turned phone or a tablet: menu on the left, content on the right; the full player puts the cover beside the controls

## 0.6.23
- Landscape and tablets: the home keeps the big clock as a panel on the left, more columns of apps and a dock sized to its icons
- Settings and Messages show the list and the open page side by side
- Phone and Clock move their tabs to a rail on the left; Notes adds columns as the screen widens
- Calculator, Phone keypad, 2048 and Detox keep a phone size in landscape instead of stretching
- Browser: kept ready in the background only if you use it
- Graphics memory: 128 MB only once Android is set up, 64 MB otherwise, so the system has more RAM

## 0.6.22
- Android starts in about 4 minutes the first time and then stays ready: no boot animation (it alone took 400 MB and a core), graphics on the GPU again, and its memory manager works, so Android closes its own background apps like an Android Go phone
- One Android app at a time on 1 GB: opening one stops the others. Out of Android for 20 seconds, its apps stop and Android sleeps. If graphics memory runs low, Android is shut down before the home screen loses its icons
- Twice the graphics memory for apps (128 MB)
- Installing an APK from Files or the Store waits until Android is really up, and the app's icon is on the home screen when it says installed
- Standby: with the screen off every app stops except the ones kept awake in Settings > Battery, and Android sleeps. All back the moment you unlock
- Lighter system: no system log written to the card all day, no debug reports every few seconds, no accessibility services nobody uses
- Auto-rotate: the accelerometer is found (it had the wrong name and never started)
- Photos and PDF pages: pinch or double tap to zoom, drag to move. A rotate button in every viewer
- Browser: the keyboard opens only when you tap a text field, and sites see a normal phone browser
- Folders: an app opened from a folder closes back into the folder
- Landscape: Camera, Calculator, Calendar, Phone keypad and Clock rearranged

## 0.6.21
- Browser, Linux apps and Android start again. The home screen's window system locked up as soon as an app connected (a check added for the browser's GPU option waited on itself), so every outside app waited for ever with the wheel turning
- Browser opens instantly: its engine is ready in standby a minute after start, with no page loaded and no CPU used, until you open it
- Android is stopped if its background start does not finish in 7 minutes, instead of running all night
- Loading: the Cheip star turning, everywhere
- Folders open out of their icon and fold back into it, apps appearing one after the other
- Opening and closing apps: longer, softer movement, and the app is built once the window is open (no more jump half way)
- Small widgets: the pencil customizes that widget only, with its own options

## 0.6.20
- Overclock for real: with it on, a busy phone now goes to 1.4 or 1.6 GHz (the system never asked for more than 1.19 GHz)

## 0.6.19
- Audio chip: the driver no longer talks to it. On the Lumia 735 that first contact crashed the system about a minute after start; sound stays off until it is fixed properly
- Wi-Fi icon back in the status bar: Wi-Fi comes up after the home screen and was read as off
- Cheip logo at start again on phones repaired from the installer (the boot image is rebuilt once)

## 0.6.18
- Deep sleep and graphics overclock are off and can no longer be turned on: on the Lumia 735 they stopped the phone from starting. If one was on, this update takes it out of the boot files
- Restart and Power off: a dark screen with the turning wheel, and they never wait on the boot files for more than 20 seconds (they could hang)
- File transfer on or off keeps the cable network up

## 0.6.17
- Overclock for real: the CPU slider could not save its speed, so the phone stayed at 1.19 GHz. Graphics overclock has its own switch
- File transfer: the PC writes into the same folders Files shows (it used another user's home), and Files reads the storage again every time it opens
- Bluetooth search and pairing through the system (they were refused, nothing was found)
- Small widgets get the same Customize sheet as the big clock: glass or solid, colour, text size, what they show; pencil and X on each in edit mode
- Home: a sideways swipe over a widget turns the page; widgets move to another page held at the screen edge; phone-sized dock icons in every grid; the widget picker and Customize sheets are not cut at the bottom
- Recent apps and memory widgets: swap in its own colour
- Power pressed twice: off by default, no more camera on a single press
- One turning wheel everywhere, shown long enough to see (overclock, deep sleep, Bluetooth, Wi-Fi)
- Frame rate in Display (the panel's rate by default, Dynamic to try)

## 0.6.16
- Everything in 0.6.15 (its build got stuck), plus:
- Big clock never cut: the readings that fit, taking turns every few seconds with a slide; short readings on small screens, rows that fit by default
- Settings checked page by page: no switches that do nothing, no cut text, a turning wheel while Wi-Fi, Bluetooth, updates and resets work, the PIN kept after resetting preferences, Developer options reachable, Restart into Windows only where Windows is installed
- Folders and sheets smoother

## 0.6.15
- First start: the big clock on the home with Settings, Files, Browser and Store under it, dock with Phone, Messages and Camera
- Big clock: hold it for the X and the pencil; customize glass or solid background, colour, clock size and the three readings. Small widgets and the big clock live together; the widget picker scrolls, with previews
- Home grid 4 x 4, 4 x 3, 3 x 4, 3 x 3 or 2 big columns, icons always fit their cell; edit mode with Done and + Widget in place of the dock
- Back to the home: widgets and app rows come in one after the other; lighter dock hop, smoother app open and close
- Sheets from the bottom follow the finger and close with a swipe or a tap outside; the calendar event sheet has readable chips and buttons
- Settings: every switch works again (USB file transfer, overclock, Bluetooth, deep sleep did nothing when tapped). Gestures (what pressing power twice opens) reachable from System and Display. Developer options reachable, no fake switches, a turning wheel while things apply
- Display: adaptive brightness and auto-rotate, the brightness slider follows at once
- Auto-rotate works with the phone's accelerometer
- File transfer: the PC sees the whole microSD next to the usual folders
- Android: wakes up from sleep for real, so apps open and install again
- Browser no longer closed while it starts or sits in the background with normal memory
- Recent apps: RAM plus swap, split in system, Android and swap; the memory widgets do the same; no snackbar when closing an app
- Battery: per app list with a turning wheel, icons in place
- Sound: the three modes across the page, big sliders
- Audio: the codec is found on the bus since 0.6.14; it is now started after the bus settles, retried with its clock on

## 0.6.14
- Audio: driver for the phone's sound chip (WCD9306), the sound card "Lumia 735" with speaker, earpiece, headphones and the three mics, turned on at start. First version: if you hear nothing, the logs tell us what to fix
- Volume buttons move the real speaker and headphone gain, never above 0 dB so it does not distort
- Deep sleep for the CPU (Settings > System), tested on the first start and off by itself after a crash
- Graphics overclock guarded the same way
- The two extra I2C buses are on and scanned at start, to find the light sensor
- Pin icon visible again in notes and menus

## 0.6.13
- Notes: checklist notes next to text notes, ticked items at the bottom
- Files: new folder, select many, copy, move, rename and delete, with a busy wheel
- Phone and Messages redone like a Pixel: keypad with letters and contact matches, recents by day, contact sheets, favorites, in-call screen; conversations with search, grouped bubbles, delivery state and resend
- Storage: what uses the most space, app by app and folder by folder
- Browser: only the changed parts of the page are copied and uploaded, frames paced to the screen, the engine frees memory sooner on 1 GB phones (one loaded tab). The GPU option works now and turns itself off if it fails
- Home: a big clock widget with up to three things you pick; 4, 3 or 2 columns and three icon sizes; apps move between pages by dragging to the edge; drag apps out of a folder
- New app icons (Fluent), the Store bag centred
- Gestures follow the finger 1:1, a quick flick closes, going back down keeps the app open
- Sound: the three ring modes with their icons, always matching the volume panel; sliders without lag
- Overclock (Settings > System): CPU steps up to 1.6 GHz and graphics at 533 MHz from the next start; off by itself after a crash
- Battery Saver and the CPU slider update cores and clocks at once, with a turning wheel while they apply; no fixed MHz labels
- Bluetooth and airplane mode switch for real (they failed without the right permissions)
- Android: drawn on the GPU (back to the CPU by itself if it does not start), started in the background and kept asleep, faster first start
- Audio, groundwork: the audio DSP answers with the Windows firmware; its services and the SLIMbus to the codec are set up. The codec driver is next
- Website: story told while you scroll, 3D gallery of the new screens, installer only for the Lumia 735

## 0.6.12
- Recent apps: a RAM bar (used and free, theme colour up to 70%, yellow to 90%, red above), how much each app takes in the corner of its card, "X MB freed" right after closing one, and the home memory widget follows at once. Apps the system closed to free memory stay with a red "Killed" and start again when opened. Cards stay below the status bar
- Volume like Android: ring and system sounds, and media. The media bar shows while music, radio, a video or an app plays; Silent and Vibrate mute only the first
- Auto-rotate: apps turn with the phone, with an animation; the home stays upright. Quick settings tile and a switch in Display. Needs the accelerometer driver, in the kernel of this update
- Adaptive brightness: quick settings tile and a switch in Display. This phone has no light sensor, so it follows the time of day; moving the slider shifts it
- Folders on the home: drop an app on another. Tap the name to rename it, hold an app to take it out
- Battery: screen on time and the apps that used the most since unplugged. Keep running in standby: every app in a list, Phone and Messages always
- Detox: quick settings tile, can't be uninstalled. On the lock screen a "Detox on" label; only the apps that may still reach you show notification icons
- The dock hops into place when you unlock or go home; a light tick when the gesture reaches the recent apps
- Snackbars: a compact dark pill, text on two lines instead of cut
- Security & privacy no longer repeats System update
- The 0.6.11 image failed to build (it tried to put a Store app inside): fixed

## 0.6.11
- Recent apps: the last app picture is kept in /tmp and logged, to find over the cable why the cards come out black

## 0.6.10
- Battery and memory: the browser no longer starts in the background at boot. Kept ready, it held about 370 MB and a quarter of a core all the time, so the CPU sat at top speed (85% of the time, read on the phone) and memory never came back. Now an outside app that goes to the background is paused (no CPU at all) and closed after three minutes there
- Audio: the audio DSP was never started (looked for the wrong name). It now starts after Wi-Fi; its firmware fits its memory (checked on the phone). Speaker and headphones still need the codec driver
- Lock screen shortcuts: any app, the flashlight or none, chosen from a list. Notifications on the lock screen: a list of the three choices. Every list row in Settings opens a list instead of cycling on tap
- Press power twice: opens the app you choose (or the flashlight, or nothing) in Settings, Gestures. Behind a PIN only the camera opens before unlocking

## 0.6.9
- Browser and outside apps: each frame converted four pixels at a time (was one byte at a time)

## 0.6.8
- Detox: every clock style takes the colour you pick (Stack, Shapes, Analog and the others used the theme's containers)
- Detox: the night clock starts on the charger also when the battery is full or charging is paused
- Detox: no pull-down panel and no notification icons, in the status bar and on the lock screen

## 0.6.7
- Calculator back to the built-in one, instant and smooth (the separate package did not open on the phone)
- Quick settings: edit the tiles (pencil button): tap − to remove, + to add, hold and drag to move, Reset for the original set
- Night Light: a switch right in Display & touch, plus its settings page
- RAM boost: moving the slider updates the memory widget and the System page at once. It never leaves swap off half way any more (0.6.4 to 0.6.6 could, when the kernel had no "lzo" compression)
- System page in order: general, Memory (RAM boost and what it is doing now), Performance, More
- Recent apps: no more black cards. A thin outline, and when the app picture is missing a large icon with the name

## 0.6.6
- The Calculator package really builds now (0.6.5 kept the built-in copy: its package failed on a build check)

## 0.6.5
- First Cheip app as a package of its own: the Calculator (cheip-app-calculator 1.0.0). It runs as its own program in the shell's compositor, follows your theme live, keeps the soft haptic. Uninstalling it removes the package, getting it from the Store downloads it, and it gets updates on its own version. Phones updated from older builds fetch it once in the background; without it the built-in copy keeps working

## 0.6.4
- Settings: "Security & lock screen" (PIN, pattern, the two lock screen shortcuts) and "Location" on the main page; Night Light in Display & touch
- Extra RAM: only the size you choose (postmarketOS' own compressed swap added to it: 1106 MB with 512 set). System shows Extra RAM and the swap file apart
- Memory widget: RAM and swap added up on one line
- Uninstall window taller: the red button no longer covers the text
- Widget list: opens without freezing the phone (the icons stop wobbling under it)
- Recent apps: a card whose picture came out black shows the app's icon instead
- Detox: the colours scroll sideways
- Browser: page painting on three cores; "Faster scrolling (GPU)" to try in the browser's settings
- Touch haptics shorter and softer, like stock phones

## 0.6.3
- Battery with the screen off: nothing is drawn under the black screen any more (0.6.0 kept redrawing the whole interface behind it), the clock, battery and hardware readings slow down to every 20 to 30 seconds, the charger and kernel log checks to once a minute
- Night Light tile in quick settings, in sync with Settings, Display, Night Light

## 0.6.2
- Battery Saver: the quick settings tile and Settings always agree (turning it off from the tile left it on in Settings)
- Battery Saver on: two cores and 787 MHz at once, and Settings, System says so (Cores "2 of 4 on, Battery Saver", the speed slider replaced by what the saver is doing)

## 0.6.1
- Wi-Fi fixed: from 0.5.10 the kernel started the audio DSP on its own at boot, before Wi-Fi, and the Wi-Fi chip could stop answering (no networks found). Now the DSP starts only after Wi-Fi is up, only if its firmware fits the memory kept for it, and it switches itself off for good if Wi-Fi breaks after it
- Settings, Network: if the Wi-Fi chip is not answering, "Restart the Wi-Fi chip" brings it back without a reboot
- Kernel: the SLIMbus controller msm8226 really has, the next step for the speaker

## 0.6.0
- Detox redone: twelve clock styles in your colour (the outline one now shows everywhere), a neon start, the apps chosen from a list in a sheet (smooth, no long page), the gear scrolls with the page. On the Detox home one moon in the middle: tap for the night clock, hold to leave. The hint blinks for five seconds, then goes
- Night clock with date and next alarm, moving against burn-in; sideways bedside clock
- Lock screen like a modern phone: notification icons with a preview, the player, your two shortcuts. PIN and pattern over your wallpaper, blurred
- Dock: the pill fits your apps (one centred, two close together, three or four across) and disappears when the dock is empty
- Recent apps: shorter cards with more space between them
- RAM boost: a slider in Settings, System (Off, 256 MB to 1 GB)
- Wallpaper & home: the preview shows your real home, your apps, icon shape and style, names and dock
- Uninstall from the icon menu: hold any app on the home or the dock. Android, Linux and system apps (only Phone, Messages, Clock, Settings and Store stay). The app's data goes with it; get it again from the Store
- Store: the Cheip star turns while it loads, searches and installs
- Speaker, wired headphones and microphone still need the audio codec driver: Bluetooth audio works

## 0.5.12 (test build for 0.6.0)
- Recent apps redone: a vertical carousel. Scroll up and down, the cards follow the finger and keep their speed; swipe a card right to close it; the apps above and below stay in view
- Back, Home and Recents vibrate the moment you touch them, not after the animation
- Home: the dock is a frosted pill, a short line marks the apps that are open, at most four rows of apps, more go on the next page
- Widgets: weather, now playing, next event, alarm, latest note, battery, memory and storage. Hold an empty spot (or a widget) to edit the home: add a widget, move widgets like apps, remove them. Tap a widget to open its app
- Opening an app shows the Cheip star turning instead of "Opening"
- Six new wallpapers (Aurora, Ember, Ocean, Moss, Dusk, Midnight, pure black) and six new colours

## 0.5.11 (test build for 0.6.0)
- Bluetooth: find, pair, connect and forget headphones, speakers and cars in Settings, Connected devices. Music, radio, videos and every sound play on them, with their own volume
- Android stays: a new Android switch in the quick settings starts it or suspends it in one tap (suspended, the phone is smooth again)
- Store: search on every tab, Android, Linux and System apps together
- The Cheip OS card in the notifications shows up only when there is an update to install
- Speaker sound, first step: the audio processor starts with the firmware already on the phone (Windows partition). Not audible yet: the codec driver comes next

## 0.5.9
- Android: no longer shut down while it starts (the screen turning off killed it). The screen stays on until the app opens
- Android sleeps instead of shutting down when you leave it: the next app opens in seconds, not minutes
- Smoother with Android: the shell never goes to swap and comes first for the processor, Android runs below it, the browser in the background is closed to make room, unused Android system apps are turned off, Android commands no longer start Java
- Every setting kept after a restart or power off: ring, vibrate or silent, ringtone, volume, brightness, vibration, Do Not Disturb, Bluetooth, mobile data, airplane mode, Detox night clock. Saved to the card at once
- New game: Tower. Drop the blocks as high as you can
- 2048 redone: tiles slide, merge and pop, points float up
- Sudoku and Mines removed
- Linux apps: only light ones made for touch (Tuba, Dialect, Console, Chess, Text Editor)
- Settings, app options and Store without long texts

## 0.5.8
- Store: System apps listed like Android and Linux apps, each with its page, screenshots, version and what's new. Their updates show one by one in Updates and install with Cheip OS. The phones shop is gone
- Every system app has a gear at the top right: its options, version, what's new, Store page and Remove. Also from Settings, Apps
- Hold an icon on the home to uninstall any app: Android, Linux and system apps (Phone, Messages, Clock, Camera, Settings and Store stay). Removed apps come back from the Store with their data
- Calendar redone: reminders 30 minutes, 1 or 2 hours before each event, edit and delete events, what is coming up, swipe between months, Today
- File transfer over the cable: switch it on in Settings, Connected devices, and the computer opens Documents, Downloads, Pictures, Music and Movies. A notification says what to do when you plug into a computer
- Options that work: notifications per app, ring vibration, browser Lite and Clear history, hidden files, Fahrenheit, game levels, Detox night clock
- Camera controls no longer under the status bar

## 0.5.7
- New browser: the bar, the address field with suggestions, the tabs and the menu are native Cheip parts, fluid like the system apps. As many tabs as you want, kept after a restart, only two pages loaded at a time. Lite mode on by default: no ads, no trackers, the light search page
- New apps in the Store (Cheip tab), installed and removed like any app: Music, Radio & Podcasts, Weather, Sudoku, 2048, Mines
- Android: start detected without heavy checks, Android Go memory settings, the shell is never the one killed when memory runs out, Android's own keyboard opens on text fields
- Opening an Android app no longer shows the browser
- No keyboard button over apps: the keyboard opens by itself on a text field
- Keypad during calls
- Power off and restart in a few seconds
- Linux apps: no desktop window buttons, drawn faster; Sudoku and Mines (Linux) no longer offered, the Cheip ones replace them
- Each app frame copied once less: smoother browser, Android and Linux apps
- The phone report (USB) now includes Android and memory details

## 0.5.6
- Android apps open: Android commands that need administrator rights now go through the system helper (before they failed in silence and apps stayed on "Opening")
- While Android starts, the app screen says so, and says if it does not start
- Uninstall works for Android apps, and only says "removed" when the app is gone
- Less lag while Android starts: the readiness check is light now
- Cheip Web without scroll animations

## 0.5.5
- Linux apps in the Store: Amberol, Foliate, Tuba, Dialect, Text Editor, Image Viewer, Weather, Sudoku, Mines. Signed from the system's repositories, progress in the notifications, open and remove like any app
- Firefox is gone: removed from phones that still have it, about 200 MB back. The browser is Cheip Web
- Keypad during calls, for "press 1" menus
- Store has its own bag icon

## 0.5.4
- App updates in the Store: an Updates page, Update all, one at a time, progress in the notifications
- Detox: a quiet phone with one big clock (eight styles), up to three apps, notifications held back, night clock on black that moves against burn-in
- Battery Saver for real: processor at 787 MHz, two cores off, slower graphics. Turns on by itself at the level you choose
- Battery page: time left, time to full, current, health, charge cycles, low battery warning level
- System page: live processor and graphics clocks, cores, memory and swap explained
- Standby: apps close a minute after the screen goes off, except two you choose. Calls and messages always arrive
- Android settings show what is happening: download with progress, starting, running, suspending
- Wallpaper & home: style preview first, then app names and the home widget
- Weather tile removed
- Empty pages never cover the top bar with the keyboard open

## 0.5.3
- Browser opens at once and the keyboard comes up by itself on the address bar
- Android draws without the graphics memory: no more broken icons or frozen screen
- Closing an app from the recent apps really closes it; closing the last Android app stops Android
- Android's own apps no longer fill the home; Android apps open in their window
- Updates install every part even when new components are needed
- New Store: search, a page for every app with screenshots and description, install progress in the notifications, no featured card
- Removing an Android app works: it wakes Android, removes the app and says when it is done
- Clock can no longer be removed

## 0.5.2
- New browser, Cheip Web: light and fast, address bar at the bottom, mobile pages
- Android starts and installs apps (Store and APKs)
- New Store: featured app, categories, Open and Remove, system apps grid, phones
- Clock, Browser and Camera can no longer be removed
- Documents open on a clean white page
- Smoother windows of outside apps

## 0.5.1
- Firefox in its phone layout: page at the right size, toolbar at the bottom, pan with a finger
- Firefox set up for 738 MB of RAM
- Android starts and installs apps
- With little memory left, Firefox in the background is closed instead of slowing the whole phone
- App names switch in Settings > Display & touch
- Boot files checked at every reboot and power off

## 0.5.0
- App names switch now visible in Settings > Display & touch

## 0.4.99
- Android starts and installs apps (it stopped at once)
- With little memory left, Firefox in the background is closed instead of slowing the whole phone

## 0.4.98
- Boot files checked again at every reboot and power off, and at the end of every update even when it fails

## 0.4.97
- Fixes "Install failed" shown after an update that had installed fine

## 0.4.96
- App open and close animations much lighter: no more scaling of the home and its icons on every frame

## 0.4.95
- Firefox opens (it crashed at start)
- Android download resumes after a drop instead of starting over, with progress

## 0.4.94
- Boot files always checked at the end of every update

## 0.4.93
- Settings shows how much of Android has been downloaded

## 0.4.92
- Smoother: the CPU no longer drops to its lowest speed while you use the phone
- System files always updated (an old start script could stay behind)

## 0.4.91
- Cheip boot logo now always set after an update
- Updates download more reliably

## 0.4.90
- Fixes the phone freezing or the update breaking during big installs (a graphics driver crash when memory got full)
- Firefox installs on its own after the update, in the background
- Updates are smaller and safer

## 0.4.89
- Settings open again (0.4.88 closed the shell)
- Updates download everything first and install after: a lost connection changes nothing
- Better battery with the screen off

## 0.4.88
- Home: no search bar, app names under the icons (Settings, Display), the widget stays put while you move icons
- Settings: back always goes back, taps no longer open the wrong entry
- One status bar while apps open and close
- Graphics stay on the fast engine after a restart (0.4.86 could drop to 15 fps)
- Firefox and Android apps shown without copies, the page included
- Show frame rate works (Developer options)

## 0.4.87
- Fixes the phone freezing when connected to a PC
- Updates install everything they need (0.4.86 could stop halfway)
- The keyboard opens by itself in Firefox and Android apps
- Android apps drawn straight by the graphics chip

## 0.4.86
- Smoother graphics: a new drawing engine, about twice as fast
- Cheip OS logo while the phone starts, no more text
- Firefox as the browser, with downloads
- Android apps: set up Android in Settings, then install apps from the Store or an APK from Files
- New Store app: apps, system apps you can remove and put back, our phones
- Copy files between PC and phone over the cable (the phone shows up in File Explorer)
- Wi-Fi: turning it on joins the strongest saved network
- One status bar that stays still while apps open and pages slide
- Keyboard: Select all, Cut, Copy and Paste above the keys
- New contact: country code with a searchable list (+39 by default)
- New message: your contacts appear right away, search by name or number

## 0.4.85
- Faster graphics (now for real: the system core is updated too)
- Update screen: the notes fit, the button always below them

## 0.4.84
- Faster graphics
- The update bar moves while downloading
- Safer updates: the phone always restarts in good shape

## 0.4.82
- Apps open and close more smoothly

## 0.4.81
- The clock stays right after a restart
- Faster start

## 0.4.80
- Wi-Fi no longer freezes the phone
- Battery charges to 100%
- Lighter updates
- New Wi-Fi page
