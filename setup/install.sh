#!/bin/sh
# Installs Tablet Display for this user (no sudo needed):
#   - builds the PC program and copies it to ~/.local/bin/tablet-display
#   - makes it start with your desktop (~/.config/autostart)
#   - writes a starter config if you don't have one
# Run setup/install-touch-permission.sh once as well, for touch.
set -e
HERE=$(cd "$(dirname "$0")/.." && pwd)
cd "$HERE/linux"
cargo build --release
mkdir -p "$HOME/.local/bin" "$HOME/.config/autostart" "$HOME/.config/tablet-display" "$HOME/.local/state"
install -m 755 target/release/tablet-display "$HOME/.local/bin/tablet-display"

CONF="$HOME/.config/tablet-display/config"
if [ ! -f "$CONF" ]; then
    cp "$HERE/setup/config.example" "$CONF"
    echo "Wrote $CONF"
fi

cat > "$HOME/.config/autostart/tablet-display.desktop" <<DESK
[Desktop Entry]
Type=Application
Name=Tablet Display
Comment=Use the Android tablet on USB as a touch screen
Exec=sh -c 'exec "\$HOME/.local/bin/tablet-display" >> "\$HOME/.local/state/tablet-display.log" 2>&1'
X-GNOME-Autostart-enabled=true
NoDisplay=false
DESK

# Restart it now so the new version is running.
pkill -x tablet-display 2>/dev/null || true
sleep 0.5
nohup sh -c 'exec "$HOME/.local/bin/tablet-display" >> "$HOME/.local/state/tablet-display.log" 2>&1' >/dev/null 2>&1 &
echo "Installed and started. Log: ~/.local/state/tablet-display.log"
