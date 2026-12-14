# Tablet Display

Use an Android tablet as a touch screen for a Linux (X11) PC over a USB cable.

- `linux/` — the PC program (Rust). Install with `setup/install.sh`.
- `android/` — the tablet app (Java). Build with `JAVA_HOME=$HOME/tools/jdk17 ./gradlew assembleDebug`.
- `setup/` — install scripts and the example settings file.

## Status (2026-12-14)

- **Mirror mode: works well.** Touch works as a mouse (default) or as a real touch screen.
- **Extend mode: splits an output** (`extend_method = split`). One output is set to twice its
  width and the tablet mirrors the new half. This needs an output that accepts the bigger
  picture, such as an HDMI dummy plug on a headless PC. The desktop (and remote desktop tools)
  see one wide monitor, so maximize covers both halves and Super+Left/Right fills one. The
  split is undone when the tablet disconnects, or on the next start if the program was killed.
- `extend_method = evdi` is the older virtual monitor. It made the whole PC lag badly here.

## Settings

The PC's settings file is `~/.config/tablet-display/config`. The tablet app has its own
Settings screen (press Back, or double tap with three fingers) for mode, which monitor to mirror,
extend size and side, and touch style. Each one can stay on "PC setting".
In mirror mode, swipe left or right with three fingers to show the next monitor; the
tablet remembers it as its "monitor to mirror" choice.
