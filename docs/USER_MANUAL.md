# Tablet Display user manual

Tablet Display turns an Android tablet into a touch screen for a Linux PC over a USB cable. The
tablet can show a copy of one of the PC's monitors (**mirror**), or be an extra monitor
(**extend**). It can also show a web page from a machine that has no desktop (**web page mode**).

It has two parts:

- the **Linux program**, which runs on the PC and has no window of its own
- the **Android app**, which shows the picture and sends your touches back

## What it was tested on

> **Tablet Display has been tested only on Linux Mint 22.2 with Cinnamon on X11, the author's own
> system.** Ubuntu and other distributions or desktops have not been tested. **Wayland support has
> not been tested at all.** See [Wayland](#wayland-untested).

The tablet used for testing is a Samsung Galaxy Tab S6 Lite. The app needs Android 8 or newer.

## Contents

1. [Installing](#installing)
2. [Getting started](#getting-started)
3. [Touch, keyboard and gestures](#touch-keyboard-and-gestures)
4. [The app's Settings screen](#the-apps-settings-screen)
5. [Mirror mode](#mirror-mode)
6. [Extend mode](#extend-mode)
7. [Web page mode](#web-page-mode)
8. [The PC settings file](#the-pc-settings-file)
9. [Wayland (untested)](#wayland-untested)
10. [Troubleshooting](#troubleshooting)

## Installing

Follow [INSTALL.md](INSTALL.md). It installs the Linux program and puts the app on the tablet.

## Getting started

1. Log in to the PC's desktop. The Linux program starts with it.
2. Plug the tablet into the PC with a USB cable that carries data.
3. The first time, tap **Allow** on the tablet's USB debugging question. Tick "Always allow from
   this computer" so you are not asked again.
4. The app opens by itself and shows the PC's screen.

Unplug the cable when you are done. In extend mode the extra monitor goes away by itself.

While there is no picture, the app shows "Waiting for the PC" and a **Settings** button. Leaving
the app stops the picture, and opening it again brings it back.

### Starting and stopping the Linux program

It starts by itself when you log in. To stop it:

```bash
pkill -x tablet-display
```

To start it again without logging out, run this in a terminal on the desktop:

```bash
nohup ~/.local/bin/tablet-display >> ~/.local/state/tablet-display.log 2>&1 &
```

Its messages are in `~/.local/state/tablet-display.log`.

## Touch, keyboard and gestures

### Mouse style (the default)

Your finger works the PC's mouse pointer, so this works in every program.

| On the tablet | On the PC |
|---|---|
| Tap | Left click |
| Touch and drag | Drag (windows, sliders, selecting text) |
| Hold still for about half a second | Right click |
| Drag with two fingers | Scroll (the page follows your fingers) |

### Touch style

The tablet is a real multi-touch screen, for programs made for touch. Some programs behave
differently: for example, Chrome and Electron title bars cannot be dragged this way.

### Keyboard

- Tap a place where you can type, and the tablet's on-screen keyboard opens. It closes again when
  you tap somewhere else. The program recognises a text field by the mouse pointer turning into an
  I-beam, so a few programs may not trigger it.
- To open or close it by hand, swipe up or down with three fingers.
- If the keyboard would cover the spot you tapped, the picture moves up.
- Typing assumes a **US keyboard layout** on the PC. Characters that are not on a US keyboard,
  such as accented letters and emoji, are left out.

### Three-finger gestures

| Gesture | What it does |
|---|---|
| Double tap | Opens the app's Settings screen |
| Swipe left or right | Shows the next monitor (mirror mode only) |
| Swipe up | Opens the keyboard |
| Swipe down | Closes the keyboard |

The tablet's **Back** button or gesture also opens Settings. In web page mode, Back goes to the
previous page first.

## The app's Settings screen

Open it with **Back**, with a three-finger double tap, or with the Settings button on the waiting
screen.

Every choice starts as **PC setting**, which means "use what the PC's settings file says". The
value in brackets is what the PC is set to. A choice you make here takes priority over the file
and is remembered on the tablet.

- **Save** applies your choices. The app reconnects, which takes a moment.
- **Cancel** closes the screen without changes.
- **Close app** quits the app.

The line under the title ("Now: ...") shows what the tablet is showing at the moment. Tap the
**Mirror mode** or **Extend mode** heading to open or close that section.

![The Settings screen with the Mirror mode section open](images/settings-mirror.png)

![The Settings screen with both sections open](images/settings-extend.png)

### Mode

![The Mode menu](images/menu-mode.png)

Choose between [mirror](#mirror-mode) and [extend](#extend-mode).

### Touch style

![The Touch style menu](images/menu-touch.png)

See [Mouse style](#mouse-style-the-default) and [Touch style](#touch-style).

### Keyboard

![The Keyboard menu](images/menu-keyboard.png)

**Automatic** opens the keyboard when you tap a text field. **Manual** opens it only with the
three-finger swipe up.

### Monitor to mirror

![The Monitor to mirror menu](images/menu-monitor.png)

The list shows the monitors the PC had at the last connection. Yours will have its own names.

### Size of the extra monitor

![The Size of the extra monitor menu](images/menu-size.png)

This only changes anything with the older virtual monitor method (`extend_method = evdi`) and on
Wayland. With the default method, the size comes from the monitor output that is used.

### Where the extra monitor goes

![The Where the extra monitor goes menu](images/menu-side.png)

Which side of your other monitors the tablet's screen sits on. Match it to where the tablet is on
your desk, so the mouse moves across in the natural direction.

## Mirror mode

The tablet shows a copy of one monitor, scaled to fit, and touching it works on that monitor.

To change monitors, swipe left or right with three fingers, or use **Monitor to mirror** in
Settings. The tablet remembers the last one you picked. If that monitor is not there any more, the
main monitor is shown.

## Extend mode

The tablet becomes an extra monitor. The default method (`extend_method = split`) uses one of the
PC's own video outputs:

- If an output has a monitor or an HDMI dummy plug connected but is switched off, it is switched
  on and shown on the tablet.
- Otherwise the highest numbered output in use is made twice as wide, and the tablet shows the new
  half. This needs an output that accepts the bigger picture, such as an HDMI dummy plug. An
  ordinary monitor usually does not. The desktop then sees one wide monitor: maximizing a window
  covers both halves, and Super+Left or Super+Right fills one.

A video port with nothing plugged in cannot be used. Your screen setup is put back when the tablet
disconnects, or the next time the program starts if it was stopped suddenly.

If extend mode cannot start, the tablet shows a mirror instead and says why.

There is an older virtual monitor method (`extend_method = evdi`, set up with
`setup/install-evdi.sh`). It made the whole test PC lag badly, so use it only if you have to.

## Web page mode

For a machine with no desktop, such as a Raspberry Pi running a dashboard. The tablet shows a web
page full screen and uses its own touch and keyboard. Nothing is captured from a screen.

### Setting it up

The other machine needs SSH and `sudo`. Put the app on the tablet first, then run this on your PC
from the project folder:

```bash
sh setup/install-web.sh user@host
```

Add a web address at the end to show something other than `http://localhost/`. Building for
another kind of processor needs one extra Rust target; the script tells you the command if it is
missing. The comments at the top of the script explain how to remove it again.

Then plug the tablet into that machine and tap **Allow**.

### Using it

A thin bar at the top has back, reload, the address and Settings. Pinch to zoom. With three
fingers, double tap opens Settings, swipe right goes back and swipe left goes forward. If the page
asks for a user name and password, the app shows a sign-in box.

In this mode the Settings screen looks different:

![The Settings screen in web page mode](images/settings-web.png)

- **Web address:** leave it empty to use the machine's own setting. `localhost` means the machine
  the tablet is plugged into, and travels over the USB cable. Other addresses use the tablet's own
  network.
- **Show the address bar:** turn it off to give the page the whole screen.

A page with an untrusted `https` certificate is not opened. Use `http://` for it.

### Over Wi-Fi

If the tablet will not connect over USB (seen with a Raspberry Pi 4 and the Tab S6 Lite), use
wireless debugging instead. Both must be on the same network.

1. Install with `WIFI=yes sh setup/install-web.sh user@host`.
2. On the tablet, open Developer options > **Wireless debugging** > **Pair device with pairing
   code**.
3. On the machine, run `adb pair ADDRESS:PORT` with the address shown, and type the code.

Unplug the tablet from any computer. Wireless debugging must stay on.

## The PC settings file

`~/.config/tablet-display/config` holds one `name = value` per line. Restart the program after
changing it. The tablet's own choices take priority over it.

| Name | Values | Meaning |
|---|---|---|
| `mode` | `mirror`, `extend`, `web` | What the tablet shows. `web` can only be set here |
| `output` | `primary` or a name such as `HDMI-1` | Monitor to mirror (`xrandr` lists the names) |
| `fps` | 5 to 60 (30) | Higher is smoother but more work for the PC |
| `bitrate_kbps` | 500 to 50000 (8000) | Picture quality |
| `encoder` | `vaapi`, `va`, `x264` | How video is encoded. `x264` works without a supported graphics chip but uses more processor |
| `show_pointer` | `true`, `false` | Draw the mouse pointer |
| `serial` | blank or a tablet's serial number | Use only that tablet (`adb devices` lists them) |
| `touch_input` | `mouse`, `touch` | Touch style |
| `keyboard` | `auto`, `manual` | Whether the keyboard opens by itself |
| `extend_method` | `split`, `evdi` | How the extra monitor is made |
| `extend_side` | `right`, `left`, `above`, `below` | Where the extra monitor goes |
| `extend_beside` | `auto` or a monitor name | Which monitor it sits beside (and which one is split) |
| `extend_size` | `auto`, `native`, or like `1280x768` | Virtual monitor size (`evdi` and Wayland only) |
| `web_url` | a web address | Web page mode: the page to show |
| `web_ports` | like `2222, 8080` | Web page mode: other ports the page links to |
| `wifi` | `yes`, `no` | Also use a tablet paired over wireless debugging |

## Wayland (untested)

Wayland support was written without a Wayland system to try it on, so expect problems.

- It needs `python3-gi`, `gir1.2-gtk-3.0` and `gstreamer1.0-pipewire` in addition to the usual
  packages.
- The desktop asks on the PC which screen to share, usually only the first time. To be asked
  again, delete `~/.local/state/tablet-display-*.portal-token-*`. If you cancel the question,
  press **Save** in the tablet's Settings to be asked again.
- Touch works as a mouse only, the keyboard opens only with the three-finger swipe up, and
  swiping between monitors does nothing.
- Extend mode works only if the desktop offers a virtual screen; otherwise it mirrors.

## Troubleshooting

| Problem | What to try |
|---|---|
| The app stays on "Waiting for the PC" | Check that the Linux program is running (`pgrep -x tablet-display`). Unplug the cable and plug it in again |
| The app stays on "Waiting for the PC" after an update, and the log says "connection turned away" | The app is older than the PC program. Put the new app on the tablet: `sh setup/install-linux.sh --app-only` |
| Nothing happens when you plug in | Check that USB debugging is on and allowed: `adb devices` should list the tablet as `device`. Try another cable |
| Picture but no touch | Run `sh setup/install-touch-permission.sh` once, then log out and in |
| The keyboard does not open by itself | Swipe up with three fingers. Check that Keyboard is not set to Manual |
| Extend mode shows a mirror | Read the message on the tablet and the log. You likely need a spare output or a dummy plug |
| The screen stayed wide after extend mode | Start the Linux program again; it puts the screen back |
| Choppy picture or a busy PC | Lower `fps` or `bitrate_kbps` |
| Web page mode shows nothing | On that machine, run `journalctl -u tablet-display` |
