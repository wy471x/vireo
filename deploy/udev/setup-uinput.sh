#!/usr/bin/env bash
set -euo pipefail
sudo cp "$(dirname "$0")/99-vireo-uinput.rules" /etc/udev/rules.d/99-vireo-uinput.rules
echo uinput | sudo tee /etc/modules-load.d/vireo-uinput.conf >/dev/null
sudo usermod -aG input "$USER"
sudo udevadm control --reload-rules
sudo udevadm trigger
echo "Done. Log out and back in for input group membership to take effect."
