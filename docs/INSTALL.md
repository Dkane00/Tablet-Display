# Installing on Linux Mint or Ubuntu

The install script has **not been run on a freshly installed system** yet. Tablet Display itself
has only been used on Linux Mint 22 (Cinnamon, X11). Ubuntu and Wayland are untested.

## You need

- Linux Mint 22 or Ubuntu 24.04 or newer, 64-bit Intel or AMD, and your password for `sudo`
- An internet connection
- An Android 8 or newer tablet and a USB cable that carries data

## Steps

1. Copy the whole project folder to the computer.
2. On the tablet, turn on USB debugging: Settings > About > Software information, tap
   **Build number** seven times, then Developer options > **USB debugging**. Plug the tablet in
   and tap **Allow**.
3. In the project folder, run:

   ```bash
   sh setup/install-linux.sh
   ```

4. When Google's Android licences are shown, read them and answer `y`.

The app should then open on the tablet and show your screen. The [user manual](USER_MANUAL.md) explains
how to use it.

## What the script does

- Installs the packages: `adb`, GStreamer, the video driver, the X tools and, if needed, Rust
- Allows the program to create the virtual touch screen and keyboard (a udev rule)
- Builds the PC program, installs it in `~/.local/bin` and starts it with your desktop
- Picks a video encoder that works on your graphics card
- Builds the Android app (the first time this downloads Java and the Android SDK, well over 1 GB)
  and installs it on the tablet

## Options

| Option | What it does |
|---|---|
| `--dry-run` | Shows what would happen and changes nothing |
| `--no-app` | Sets up only the PC program |
| `--app-only` | Only puts the app on the tablet |
| `--apk FILE` | Uses an app file you already built, so no Android tools are needed |
| `--serial S` | Chooses the tablet when several Android devices are plugged in |
| `--yes` | Does not ask before installing packages |

Running the script again is safe: it updates the program and keeps your settings file. Update the
PC program and the app together: the PC turns away an app that is too old.

The [release APK](https://github.com/Dkane00/Tablet-Display/releases/latest) is signed with the project's key,
and an app you build yourself is not. To change from one to the other, uninstall the app first
(this forgets its settings).

## If something goes wrong

- **A package is not found (Ubuntu):** enable the `universe` and `multiverse` repositories.
- **No tablet found:** check that the tablet says USB debugging is allowed, then run with
  `--app-only`.
- **Touch does nothing:** log out and back in once.
- **No picture:** look at `~/.local/state/tablet-display.log`.

## Removing it

```bash
pkill -x tablet-display
rm ~/.local/bin/tablet-display ~/.config/autostart/tablet-display.desktop
sudo rm /etc/udev/rules.d/70-tablet-display-uinput.rules
adb uninstall io.github.dkane00.tabletdisplay
```
