# Tablet Display

Use an Android tablet as a touch screen for a Linux (X11) PC over a USB cable.

- `linux/` — the PC program (Rust). Install with `setup/install.sh`.
- `android/` — the tablet app (Java). Build with `JAVA_HOME=$HOME/tools/jdk17 ./gradlew assembleDebug`.
- `setup/` — install scripts and the example settings file.

## Status (2026-12-09)

- **Mirror mode: works well.** Touch works as a mouse (default) or as a real touch screen.
- **Extend mode: works, but is slow for now.** While the tablet is an extra monitor
  the whole PC feels sluggish (X falls about 200 ms behind on keyboard/mouse input).
  Measured: CPU is not the limit, and evdi's picture copy averages 4.4 ms (longest 23 ms),
  so the cause is still being looked for. Use mirror mode until then.

## Settings

The PC's settings file is `~/.config/tablet-display/config`. The tablet app has its own
Settings screen (press Back, or double tap with three fingers) for mode, which monitor to mirror,
extend size and side, and touch style. Each one can stay on "PC setting".
In mirror mode, swipe left or right with three fingers to show the next monitor; the
tablet remembers it as its "monitor to mirror" choice.
