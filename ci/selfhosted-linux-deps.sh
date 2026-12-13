#!/usr/bin/env bash
# Installs what the Linux jobs need on the self-hosted Linux agent, only when it
# is missing: build tools, macroquad's X11/GL/ALSA headers, MinGW (Windows
# cross-compilation), zip/unzip.
set -euo pipefail

need=()
command -v cc >/dev/null || need+=(build-essential)
command -v pkg-config >/dev/null || need+=(pkg-config)
command -v x86_64-w64-mingw32-gcc >/dev/null || need+=(mingw-w64)
command -v zip >/dev/null || need+=(zip)
command -v unzip >/dev/null || need+=(unzip)
command -v curl >/dev/null || need+=(curl)
for pkg in libx11-dev libxi-dev libgl1-mesa-dev libasound2-dev; do
  dpkg -s "$pkg" >/dev/null 2>&1 || need+=("$pkg")
done

if [ ${#need[@]} -eq 0 ]; then
  echo "All Linux dependencies are present."
  exit 0
fi

echo "Installing: ${need[*]}"
if [ "$(id -u)" -eq 0 ]; then
  SUDO=""
elif sudo -n true 2>/dev/null; then
  SUDO="sudo -n"
else
  echo "::error::Missing packages on the Linux agent: ${need[*]}. Install them once with: sudo apt-get install -y ${need[*]}"
  exit 1
fi
export DEBIAN_FRONTEND=noninteractive
$SUDO apt-get update -q
$SUDO apt-get install -y -q "${need[@]}"
