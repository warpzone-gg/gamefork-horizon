#!/usr/bin/env bash
# Warpzone fork: the arm64 ALSA and libudev that scripts/arm-cargo.sh links against (Debian 11).
set -euo pipefail
cd "$(dirname "$0")/.."
D=.toolchain/dl/arm64 S=.toolchain/sysroot-aarch64
mkdir -p "$D" "$S"
for f in a/alsa-lib/libasound2_1.2.4-1.1_arm64.deb a/alsa-lib/libasound2-dev_1.2.4-1.1_arm64.deb \
         s/systemd/libudev1_247.3-7+deb11u5_arm64.deb s/systemd/libudev-dev_247.3-7+deb11u5_arm64.deb; do
  [ -f "$D/${f##*/}" ] || curl -sSfL -o "$D/${f##*/}" "https://deb.debian.org/debian/pool/main/$f"
  x=$(mktemp -d); (cd "$x" && ar x "$OLDPWD/$D/${f##*/}" && tar xf data.tar.* -C "$OLDPWD/$S"); rm -rf "$x"
done
