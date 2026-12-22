#!/usr/bin/env bash
# Warpzone fork: cargo for aarch64 Linux (PortMaster handhelds), linked by zig against glibc 2.27,
# with ALSA and libudev from Debian 11's arm64 packages in .toolchain/sysroot-aarch64
# (scripts/fetch-arm-sysroot.sh).
#   scripts/arm-cargo.sh <cargo build args...>
set -euo pipefail
cd "$(dirname "$0")/.."
S="$PWD/.toolchain/sysroot-aarch64"
[ -f "$S/usr/lib/aarch64-linux-gnu/libasound.so.2" ] || bash scripts/fetch-arm-sysroot.sh
export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_SYSROOT_DIR="$S" PKG_CONFIG_LIBDIR="$S/usr/lib/aarch64-linux-gnu/pkgconfig"
export CFLAGS_aarch64_unknown_linux_gnu="-I$S/usr/include"
export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-L$S/usr/lib/aarch64-linux-gnu"
exec cargo-zigbuild build --target aarch64-unknown-linux-gnu.2.27 "$@"
