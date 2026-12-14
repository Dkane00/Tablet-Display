#!/bin/sh
# One-step install of Tablet Display on a fresh Linux Mint or Ubuntu desktop.
# Run it as your own user from the project folder:   sh setup/install-linux.sh
# It asks for your password when it needs to install packages.
# See docs/INSTALL.md.
set -eu

usage() {
    cat <<'USAGE'
usage: sh setup/install-linux.sh [options]
  --dry-run     show what would be done, change nothing
  --yes         do not ask before installing packages
  --no-app      only the PC program, leave the tablet alone
  --app-only    only put the app on the tablet
  --apk FILE    install this ready-built app instead of building one
  --serial S    which adb device is the tablet (if several are plugged in)
USAGE
}

DRY=0 YES= APP=1 PC=1 APK= SERIAL=
while [ $# -gt 0 ]; do
    case $1 in
        --dry-run) DRY=1 ;;
        --yes) YES=-y ;;
        --no-app) APP=0 ;;
        --app-only) PC=0 ;;
        --apk) [ $# -gt 1 ] || { usage; exit 2; }; APK=$2; shift ;;
        --serial) [ $# -gt 1 ] || { usage; exit 2; }; SERIAL=$2; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown option: $1"; usage; exit 2 ;;
    esac
    shift
done

HERE=$(cd "$(dirname "$0")/.." && pwd)
OS_RELEASE=${OS_RELEASE:-/etc/os-release}
SDK=${ANDROID_HOME:-$HOME/Android/Sdk}
CONF=$HOME/.config/tablet-display/config
BUILT=$HERE/android/app/build/outputs/apk/debug/app-debug.apk
PKG=io.github.dkane00.tabletdisplay

say() { printf '\n== %s\n' "$*"; }
die() { echo "error: $*" >&2; exit 1; }
# Runs a command that changes something; with --dry-run only shows it.
run() { if [ $DRY = 1 ]; then echo "would run: $*"; else "$@"; fi; }
available() { apt-cache show "$1" >/dev/null 2>&1; }

[ "$(id -u)" != 0 ] || die "run this as your own user, not with sudo"
[ -r "$OS_RELEASE" ] || die "cannot tell which Linux this is"
ID=$(. "$OS_RELEASE"; echo "${ID:-}")
ID_LIKE=$(. "$OS_RELEASE"; echo "${ID_LIKE:-}")
NAME=$(. "$OS_RELEASE"; echo "${PRETTY_NAME:-$ID}")
case "$ID" in
    linuxmint|ubuntu) ;;
    *) case " $ID_LIKE " in
           *" ubuntu "*) echo "warning: $NAME is based on Ubuntu but has not been tried" ;;
           *) die "this script is for Linux Mint and Ubuntu (this is $NAME)" ;;
       esac ;;
esac
echo "Tablet Display installer for $NAME"
echo "Only tried on Linux Mint 22 (Cinnamon, X11). Ubuntu and Wayland are untested."

# ---------------------------------------------------------------- PC program

# A cargo new enough for the project (1.78): your own, or Ubuntu's newest.
rust_new_enough() {
    v=$(cargo --version 2>/dev/null | sed -n 's/^cargo 1\.\([0-9]*\).*/\1/p')
    [ -n "$v" ] && [ "$v" -ge 78 ]
}

pc_program() {
    say "Installing packages"
    wanted="adb android-sdk-platform-tools-common build-essential
        gstreamer1.0-tools gstreamer1.0-plugins-base gstreamer1.0-plugins-good
        gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly
        x11-xserver-utils xinput libx11-6 libxfixes3 libxcursor1"
    # Video hardware drivers, and what Wayland needs: skipped if not offered.
    optional="gstreamer1.0-vaapi va-driver-all gstreamer1.0-pipewire python3-gi gir1.2-gtk-3.0"
    run sudo apt-get update
    for p in $optional; do
        if available "$p"; then wanted="$wanted $p"; else echo "note: $p is not offered here; skipping"; fi
    done
    rust_dir=
    if ! rust_new_enough; then
        n=$(apt-cache search --names-only '^cargo-1\.[0-9]+$' | sed -n 's/^cargo-1\.\([0-9]*\) .*/\1/p' | sort -n | tail -1)
        [ -n "$n" ] && [ "$n" -ge 78 ] || die "no Rust 1.78 or newer here; install it from https://rustup.rs and run this again"
        wanted="$wanted cargo-1.$n rustc-1.$n"
        rust_dir=/usr/lib/rust-1.$n/bin
    fi
    # shellcheck disable=SC2086  # a list of package names
    run sudo apt-get install $YES $wanted || die "package install failed (on Ubuntu, check that 'universe' is enabled)"

    say "Allowing touch (virtual input devices)"
    run sh "$HERE/setup/install-touch-permission.sh"

    say "Building and starting the PC program"
    new_config=0
    [ -f "$CONF" ] || new_config=1
    if [ -n "$rust_dir" ]; then PATH=$rust_dir:$PATH; export PATH; fi
    run sh "$HERE/setup/install.sh"
    pick_encoder "$new_config"
}

# Can this GStreamer chain encode a test picture?
encodes() {
    # shellcheck disable=SC2086
    timeout 20 gst-launch-1.0 -q videotestsrc num-buffers=5 ! video/x-raw,width=640,height=480 ! $1 ! fakesink >/dev/null 2>&1
}

pick_encoder() {
    say "Checking the video encoder"
    if [ $DRY = 1 ]; then echo "would try vaapi, then va, then x264 (software)"; return; fi
    if encodes "vaapipostproc ! vaapih264enc"; then enc=vaapi
    elif encodes "vapostproc ! vah264lpenc"; then enc=va
    elif encodes "videoconvert ! x264enc"; then enc=x264
    else echo "warning: no H.264 encoder works; the tablet will get no picture"; return; fi
    echo "working encoder: $enc"
    if [ "$1" = 1 ] && [ "$enc" != vaapi ]; then
        sed -i "s/^#* *encoder *=.*/encoder = $enc/" "$CONF"
        grep -q "^encoder = $enc" "$CONF" || echo "encoder = $enc" >> "$CONF"
        echo "set encoder = $enc in $CONF"
        pkill -x tablet-display 2>/dev/null || true
        sleep 0.5
        nohup sh -c 'exec "$HOME/.local/bin/tablet-display" >> "$HOME/.local/state/tablet-display.log" 2>&1' >/dev/null 2>&1 &
    elif [ "$1" = 0 ]; then
        echo "you already have $CONF; it was left as it is"
    fi
}

# ---------------------------------------------------------------- tablet app

build_app() {
    say "Building the Android app (a large download the first time)"
    [ "$(uname -m)" = x86_64 ] || die "the app can only be built on a 64-bit Intel/AMD PC; copy an APK over and use --apk"
    tools=$(apt-cache search --names-only '^google-android-cmdline-tools-[0-9.]+-installer$' | cut -d' ' -f1 | sort -V | tail -1)
    [ -n "$tools" ] || die "Android command-line tools are not offered here (on Ubuntu, enable 'multiverse'), or use --apk"
    run sudo apt-get install $YES --no-install-recommends openjdk-17-jdk-headless "$tools"
    JAVA_HOME=/usr/lib/jvm/java-17-openjdk-$(dpkg --print-architecture)
    export JAVA_HOME
    if [ $DRY = 1 ]; then
        echo "would accept Android's licences (you are asked), fetch the SDK into $SDK and build the app"
        return
    fi
    sdkmanager=$(dpkg -L "$tools" | grep -m1 '/bin/sdkmanager$') || die "sdkmanager not found in $tools"
    mkdir -p "$SDK"
    echo "Google's Android SDK licences follow. Read them and answer y to go on."
    "$sdkmanager" --sdk_root="$SDK" --licenses
    "$sdkmanager" --sdk_root="$SDK" "platforms;android-35" "build-tools;34.0.0" "platform-tools"
    # A local.properties copied from another computer points somewhere else.
    props=$HERE/android/local.properties
    dir=$(sed -n 's/^sdk\.dir=//p' "$props" 2>/dev/null || true)
    if [ -z "$dir" ] || [ ! -d "$dir" ]; then echo "sdk.dir=$SDK" > "$props"; fi
    (cd "$HERE/android" && ./gradlew assembleDebug -q)
}

tablet_app() {
    if [ -z "$APK" ]; then
        if [ -f "$BUILT" ] && [ -z "$(find "$HERE/android/app/src" "$HERE/android/app/build.gradle" -newer "$BUILT")" ]; then
            echo; echo "using the app already built: $BUILT"
        else
            build_app
        fi
        APK=$BUILT
    fi
    say "Putting the app on the tablet"
    echo "On the tablet: Settings > About > Software information, tap 'Build number' seven times,"
    echo "then Developer options > USB debugging. Plug it in and tap 'Allow' on the tablet."
    if [ $DRY = 1 ]; then echo "would run: adb install -r $APK"; return; fi
    [ -f "$APK" ] || die "no app file at $APK"
    if [ -z "$SERIAL" ]; then
        SERIAL=$(adb devices | awk '$2 == "device" {print $1}')
        case $SERIAL in
            "") echo "No tablet found. When it is ready, run:  sh setup/install-linux.sh --app-only"; return ;;
            *"
"*) die "more than one adb device; choose with --serial (see: adb devices)" ;;
        esac
    fi
    if out=$(adb -s "$SERIAL" install -r "$APK" 2>&1); then
        echo "app installed"
    else
        case $out in
            *INSTALL_FAILED_UPDATE_INCOMPATIBLE*|*INSTALL_FAILED_VERSION_DOWNGRADE*)
                echo "The tablet already has a copy of the app from another computer or a newer version."
                echo "It can stay. To replace it, first run:  adb -s $SERIAL uninstall $PKG"
                echo "(that forgets the app's settings), then this script with --app-only." ;;
            *) echo "$out"; die "could not install the app" ;;
        esac
    fi
}

[ $PC = 0 ] || pc_program
[ $APP = 0 ] || tablet_app

say "Done"
echo "Log: ~/.local/state/tablet-display.log    Settings: $CONF"
if [ "${XDG_SESSION_TYPE:-}" = wayland ]; then
    echo "This desktop is Wayland, which is untested. See 'Wayland' in README.md."
fi
