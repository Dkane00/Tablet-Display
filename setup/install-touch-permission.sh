#!/bin/sh
# One-time setup (needs sudo): lets the person sitting at this PC create the
# virtual touch screen that Tablet Display uses for tablet touches.
#
# It adds a udev rule giving the logged-in desktop user access to /dev/uinput
# (the same "uaccess" way your sound card and webcam are shared with you).
# Undo:  sudo rm /etc/udev/rules.d/70-tablet-display-uinput.rules  and reboot.
set -e
RULE=/etc/udev/rules.d/70-tablet-display-uinput.rules
echo "Installing $RULE (asks for your password)"
echo 'KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"' | sudo tee "$RULE" >/dev/null
sudo modprobe uinput
sudo udevadm control --reload-rules
sudo udevadm trigger --name-match=uinput
sleep 1
if [ -w /dev/uinput ]; then
    echo "Done: you can now use touch on the tablet."
else
    echo "Rule installed, but /dev/uinput is not writable yet — log out and back in (or reboot)."
fi
