#!/bin/sh
# One-time setup for EXTEND mode (needs sudo).
#
# Installs evdi, DisplayLink's open-source "virtual monitor" kernel module,
# from its official source (github.com/DisplayLink/evdi, tag v1.14.15) using
# DKMS, so it is rebuilt by itself whenever Mint installs a new kernel.
# The kernel itself is not changed.
#
#   - /usr/src/evdi-1.14.15            module source, registered with DKMS
#   - /etc/modules-load.d/tablet-display-evdi.conf   load evdi at boot
#   - /etc/modprobe.d/tablet-display-evdi.conf       with 1 virtual monitor
# (Tablet Display talks to the module directly; evdi's libevdi is not needed.)
#
# Undo everything:
#   sudo dkms remove evdi/1.14.15 --all
#   sudo rm -r /usr/src/evdi-1.14.15
#   sudo rm /etc/modules-load.d/tablet-display-evdi.conf /etc/modprobe.d/tablet-display-evdi.conf
#   then reboot
set -e
VER=1.14.15
HERE=$(cd "$(dirname "$0")/.." && pwd)
SRC="$HERE/third_party/evdi-$VER"

if [ ! -d "$SRC" ]; then
    echo "Downloading evdi $VER source from github.com/DisplayLink/evdi"
    mkdir -p "$HERE/third_party"
    git clone -q --depth 1 --branch "v$VER" https://github.com/DisplayLink/evdi.git "$SRC"
fi

echo "Installing the evdi kernel module with DKMS (asks for your password)"
make -s -C "$SRC/module" clean >/dev/null 2>&1 || true
if ! sudo dkms status "evdi/$VER" | grep -q evdi; then
    sudo rm -rf "/usr/src/evdi-$VER"
    sudo cp -r "$SRC/module" "/usr/src/evdi-$VER"
    sudo dkms add "evdi/$VER"
fi
sudo dkms build "evdi/$VER"
sudo dkms install "evdi/$VER" --force

echo evdi | sudo tee /etc/modules-load.d/tablet-display-evdi.conf >/dev/null
echo "options evdi initial_device_count=1" | sudo tee /etc/modprobe.d/tablet-display-evdi.conf >/dev/null

if lsmod | grep -q '^evdi'; then
    echo "evdi was already loaded; reboot to pick up the new settings."
else
    sudo modprobe evdi
fi
echo
dkms status evdi
echo "Done. evdi is installed and loads at every boot."
