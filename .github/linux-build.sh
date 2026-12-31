#!/usr/bin/env bash
# Shared by the Ubuntu CI and release jobs. All tests here run without game assets.
set -euo pipefail
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libasound2-dev libsdl2-dev \
    libwayland-dev libxkbcommon-dev libvulkan1 mesa-vulkan-drivers xvfb xauth openbox

drivers=(/usr/share/vulkan/icd.d/lvp_icd*.json)
test -f "${drivers[0]}"
export VK_DRIVER_FILES="${drivers[0]}"
cargo test --release --locked
SDL_VIDEODRIVER=x11 xvfb-run -a sh -ec '
    openbox --sm-disable &
    sleep 1
    cargo test --release --locked --bin shadowjog linux_software_fallback -- --ignored
'
cargo build --release --locked
