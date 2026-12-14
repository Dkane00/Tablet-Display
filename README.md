# Tablet Display

Use an Android tablet as a touch screen for a Linux (X11) PC over a USB cable.

- `linux/` — the PC program (Rust). Install with `setup/install.sh`.
- `android/` — the tablet app (Java). Build with `JAVA_HOME=$HOME/tools/jdk17 ./gradlew assembleDebug`.
- `setup/` — install scripts and the example settings file.

## Install

On Linux Mint or Ubuntu: `sh setup/install-linux.sh`. To use the signed app from the
[latest release](https://github.com/Dkane00/Tablet-Display/releases/latest) instead of building it, add
`--apk tablet-display-1.0.0.apk`. See [docs/INSTALL.md](docs/INSTALL.md). How to use it: [docs/USER_MANUAL.md](docs/USER_MANUAL.md).

## Status (2026-12-14)

- **Mirror mode: works well.** Touch works as a mouse (default) or as a real touch screen.
- **Keyboard**: tapping a text field opens the tablet's on-screen keyboard and types into the PC
  (`keyboard = manual` to turn the automatic part off). Three fingers swiped up or down opens or
  closes it by hand. A field is recognised by the pointer turning into an I-beam. Typing assumes a
  US layout; accented letters and emoji are left out.
- **Extend mode** (`extend_method = split`): the tablet gets a real output, no virtual monitor.
  - If an output has something plugged in (monitor or dummy plug) but is switched off, it is
    switched on for the tablet. A port with nothing plugged in is not used.
  - Otherwise the highest numbered output is set to twice its width and the tablet shows the new
    half. This needs an output that accepts the bigger picture, such as an HDMI dummy plug. The
    desktop (and remote desktop tools) see one wide monitor, so maximize covers both halves and
    Super+Left/Right fills one.
  - Either way it is undone when the tablet disconnects, or on the next start if the program
    was killed.
- `extend_method = evdi` is the older virtual monitor. It made the whole PC lag badly here.

## Who can connect

The PC program only accepts a connection that carries a secret key. It makes a new key each time a
tablet is set up and hands it to the app over `adb`, so other apps on the tablet cannot see your
screen or type on your PC. The PC program and the app must be updated together.

This does not protect against anyone who can use `adb` itself, which includes other accounts on
the same PC. In web page mode, the web server ports carried over the cable can be reached by other
apps on the tablet, so give a page that matters its own password.

## Wayland (untested)

Written without a Wayland system to try it on, so expect problems. It should work on desktops with
a screen-sharing portal (GNOME, KDE, and wlroots ones with `xdg-desktop-portal-wlr`).

- Needs `python3-gi`, `gir1.2-gtk-3.0` and GStreamer's PipeWire plugin (`gstreamer1.0-pipewire`),
  besides the usual packages.
- The desktop asks on the PC's screen which screen to share, usually only the first time. To be
  asked again, delete `~/.local/state/tablet-display-*.portal-token-*`. If you cancel the
  question, press Save in the tablet's Settings to be asked again.
- Mirror mode shares the screen you pick. Extend mode asks the desktop for a virtual screen
  (GNOME and KDE may offer one); otherwise it mirrors.
- Touch works as a mouse only, and the tablet's keyboard opens with the three-finger swipe up,
  not by itself. Swiping between monitors does nothing.

## Web page mode

For a machine with no desktop, such as a Raspberry Pi running a dashboard. The tablet shows a
web page full screen, over the USB cable, with its own touch and keyboard. Nothing is captured
from a screen. Install from your PC with `setup/install-web.sh user@host`.

Only a machine whose own config says `mode = web` does this; a desktop PC shows nothing new.
The address can be changed on the tablet (tap it in the bar at the top). `localhost` and that
machine's name go over USB; other addresses use the tablet's own network.

If the tablet won't connect over USB (a Raspberry Pi 4 and a Tab S6 Lite don't), install with
`WIFI=yes` and pair once with `adb pair` on that machine. Both must be on the same network.

## Settings

The PC's settings file is `~/.config/tablet-display/config`. The tablet app has its own
Settings screen (press Back, or double tap with three fingers) for mode, which monitor to mirror,
extend size and side, and touch style. Each one can stay on "PC setting".
In mirror mode, swipe left or right with three fingers to show the next monitor; the
tablet remembers it as its "monitor to mirror" choice.

## License

Copyright (C) 2026 David

Tablet Display is free software under the GNU General Public License, version 3. It comes with no
warranty. See [LICENSE](LICENSE).
