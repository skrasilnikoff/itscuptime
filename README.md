<img src="docs/icon.png" width="128" alt="It's Cup Time icon">

# It's Cup Time

**A break timer for macOS, Windows and Linux that follows the clock, not a stopwatch.**

Your break starts at the same minute of every hour and ends exactly on the hour. There is nothing to start, reset or keep track of.

<img src="docs/screenshots.png" width="722" alt="The menu with the timer modes, work hours, lunch and other settings; the break panel with a countdown and a 5 more minutes button; the panel shown when a break is over">

## How it works

Many break timers count down from the moment you press Start. Pause one, restart it or close the lid, and every later break moves.

It's Cup Time ties breaks to the time of day instead. Pick a mode, and the schedule is the same every hour:

| Mode | Work | Break |
| --- | --- | --- |
| 50/10 | 10:00–10:50 | 10:50–11:00 |
| 45/15 | 10:00–10:45 | 10:45–11:00 |
| 40/20 | 10:00–10:40 | 10:40–11:00 |

- **You always know when the next break is.** In 50/10 mode it's at :50, whatever happened before.
- **Work starts on the hour**, so you're back in time for a meeting at 11:00.
- **Nothing shifts the rhythm.** Open the app at 10:17, restart it or wake your computer from sleep: the next break is still at 10:50.
- **An extra break doesn't move the regular ones.** "Show break now" gives you one right away, and the schedule stays as it was.
- **People with the same mode rest together**, with no syncing or accounts.

## Features

- Three modes: 50/10, 45/15 and 40/20 (minutes of work / break)
- A small panel in the corner that doesn't steal focus, with a "5 more minutes" button
- On Windows, over a full-screen game or video the panel has no buttons, lets the mouse through and hides after 15 seconds until you leave it
- Work hours, weekends off by default, and no break in the last work hour
- Optional lunch: a countdown to it and then to its end, a panel when it starts and ends, and no breaks right before it or during it
- Pause for today, sound on/off, launch at login
- 11 languages, switchable from the menu: English, Russian, Ukrainian, Spanish, French, German, Swedish, Danish, Norwegian, Finnish, Japanese
- No network access, no analytics: "check for updates" in the menu only opens the releases page in your browser

Each version uses the interface of its system:

| | Countdown | Break panel |
| --- | --- | --- |
| macOS | Text in the menu bar | A panel in the top right corner |
| Windows | Minutes on the tray icon, exact time in its tooltip | A panel in the bottom right corner |
| Linux | Minutes on the tray icon | A desktop notification with buttons |

## Install

Download the file for your system from [Releases](https://github.com/skrasilnikoff/itscuptime/releases/latest).

The Linux version has not been tested on a real desktop yet, and the macOS version has not been tested on an Intel Mac. If something looks wrong, please [open an issue](https://github.com/skrasilnikoff/itscuptime/issues).

### macOS

macOS 13 or later, Apple Silicon or Intel.

1. Unzip `itscuptime-macos.zip`, move `itscuptime.app` to Applications and open it.
2. The app is not notarized by Apple, so macOS blocks the first launch. Go to **System Settings → Privacy & Security** and click **Open Anyway**.

The app has no Dock icon: look for the cup in the menu bar.

### Windows

Windows 10 or 11, 64-bit.

1. Unzip `itscuptime-windows.zip`, put `itscuptime.exe` in a folder where it can stay and open it. There is no installer.
2. The app is not signed, so SmartScreen may warn you. Click **More info → Run anyway**.

Look for the icon next to the clock; Windows 11 may hide it behind the **^** arrow. Click it to open the menu.

### Linux

x86-64 with glibc 2.31 or later (Ubuntu 20.04, Debian 11 and newer), X11 or Wayland.

```sh
tar xf itscuptime-linux.tar.gz
./itscuptime/itscuptime
```

The desktop must support StatusNotifierItem tray icons. KDE Plasma does; GNOME needs the [AppIndicator extension](https://extensions.gnome.org/extension/615/appindicator-support/).

## Build from source

```sh
git clone https://github.com/skrasilnikoff/itscuptime.git
cd itscuptime
```

**macOS** needs the Xcode Command Line Tools (`xcode-select --install`). `./build.sh` builds the app and installs it to `~/Applications`, replacing the previous copy. Apps you build yourself open without the warning.

**Windows and Linux** share a Rust app in `rust/`, built with `cargo build --release`. On a Mac, `rust/cross.sh` builds both; the setup is described in the script.

`./release.sh` builds and packs all three on a Mac.

Command-line options of the macOS app, `itscuptime.app/Contents/MacOS/itscuptime`:

- `--selftest` checks the schedule logic (for the Rust app: `cargo test`)
- `--demo` shows a 20-second break
- `--login on|off` turns launch at login on or off

## Uninstall

Turn off **Launch at login** in the menu, quit the app and delete it. To remove the settings too:

- macOS: `defaults delete io.github.skrasilnikoff.itscuptime`
- Windows: delete the folder `%APPDATA%\itscuptime`
- Linux: delete the folder `~/.config/itscuptime`

## License

[MIT](LICENSE)
