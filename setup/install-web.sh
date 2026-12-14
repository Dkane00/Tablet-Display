#!/bin/sh
# Puts Tablet Display in web page mode on another machine (made for a Raspberry
# Pi), so a tablet on its USB port shows a web page from it. No desktop, video
# or touch drivers are needed there. Run this on your PC:
#
#   setup/install-web.sh user@host [web address]      (address: http://localhost/)
# To log in with a particular SSH key: SSH_KEY=~/.ssh/name setup/install-web.sh ...
# If the tablet won't connect to that machine over USB, WIFI=yes also installs
# "avahi-utils" and uses wireless debugging. Pair once, on that machine:
#   adb pair ADDRESS:PORT      (from the tablet's "Pair device with pairing code")
#
# On that machine it needs SSH and sudo, and it only adds:
#   the "adb" package, /opt/tablet-display and tablet-display.service
# Undo, on that machine:
#   sudo systemctl disable --now tablet-display
#   sudo rm -r /opt/tablet-display /etc/systemd/system/tablet-display.service
#   sudo apt-get autoremove --purge adb avahi-utils   (if nothing else uses them)
# The tablet must have the app already (adb install android/app/.../app-debug.apk).
set -e
HOST=${1:?usage: install-web.sh user@host [web address]}
URL=${2:-http://localhost/}
HERE=$(cd "$(dirname "$0")/.." && pwd)
case ${WIFI:-no} in yes|no) ;; *) echo "WIFI is yes or no"; exit 1 ;; esac
case $HOST in ?*@?*) ;; *) echo "Give the machine as user@host"; exit 1 ;; esac
ssh() { command ssh ${SSH_KEY:+-i "$SSH_KEY"} "$@"; }
scp() { command scp ${SSH_KEY:+-i "$SSH_KEY"} "$@"; }
case $URL in *[!A-Za-z0-9:/._?=%~+-]*) echo "That address has characters this script does not handle"; exit 1 ;; esac

case $(ssh "$HOST" dpkg --print-architecture) in
    armhf) TARGET=armv7-unknown-linux-musleabihf ;;
    arm64) TARGET=aarch64-unknown-linux-musl ;;
    amd64) TARGET=x86_64-unknown-linux-musl ;;
    *) echo "Don't know how to build for that machine"; exit 1 ;;
esac
if ! rustup target list --installed | grep -qx "$TARGET"; then
    echo "First add the Rust target (a download from rust-lang.org):  rustup target add $TARGET"
    exit 1
fi
# A static program, linked by the linker that comes with Rust: no cross compiler.
VAR=CARGO_TARGET_$(echo "$TARGET" | tr 'a-z-' 'A-Z_')_LINKER
cd "$HERE/linux"
env "$VAR=rust-lld" cargo build --release --target "$TARGET"

DIR=$(ssh "$HOST" mktemp -d)
scp "target/$TARGET/release/tablet-display" "$HOST:$DIR/"
ssh "$HOST" "cat > $DIR/config" <<CONF
# Tablet Display on this machine. After a change:
#   sudo systemctl restart tablet-display
mode = web
web_url = $URL
# More ports of this machine that the page links to, such as a web terminal:
# web_ports = 2222
# wifi = yes also uses a tablet paired over wireless debugging.
wifi = ${WIFI:-no}
CONF
ssh "$HOST" "cat > $DIR/service" <<UNIT
[Unit]
Description=Tablet Display (web page on a USB tablet)
After=network.target

[Service]
User=${HOST%@*}
SupplementaryGroups=plugdev
Environment=XDG_CONFIG_HOME=/opt/tablet-display/etc
ExecStart=/opt/tablet-display/tablet-display
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
UNIT
# -t: sudo may ask for a password.
ssh -t "$HOST" "set -e
command -v adb >/dev/null || { sudo apt-get update && sudo apt-get install -y adb; }
[ '${WIFI:-no}' != yes ] || command -v avahi-browse >/dev/null || sudo apt-get install -y avahi-utils
sudo install -D -m 755 $DIR/tablet-display /opt/tablet-display/tablet-display
[ -f /opt/tablet-display/etc/tablet-display/config ] || sudo install -D -m 644 $DIR/config /opt/tablet-display/etc/tablet-display/config
sudo install -m 644 $DIR/service /etc/systemd/system/tablet-display.service
rm -r $DIR
sudo systemctl daemon-reload
sudo systemctl enable tablet-display
sudo systemctl restart tablet-display"
echo "Installed. Plug the tablet into that machine and tap 'Allow' for USB debugging."
echo "Log, on that machine:  journalctl -u tablet-display"
