#!/usr/bin/env bash
# Warpzone fork: cargo for macOS without the SDK (zig links, stub frameworks: scripts/macos-stubs.py).
#   scripts/mac-cargo.sh <aarch64|x86_64> <cargo build args...>
set -euo pipefail
cd "$(dirname "$0")/.."
A=$1; shift
S="$PWD/.state/macos-stubs"
python3 -I scripts/macos-stubs.py "$S"
T="$A-apple-darwin"; TU="${T//-/_}"
export MACOSX_DEPLOYMENT_TARGET=11.0
# aws-lc-sys (rustls, through upstream's ureq since 2026-12) needs the M1's crypto extensions, which
# zig's generic arm64-apple-macosx CPU lacks.
CPU=""; [ "$A" = aarch64 ] && CPU=" -mcpu=apple_m1"
export "CFLAGS_$TU=-I$S/include$CPU" "CXXFLAGS_$TU=-I$S/include$CPU"
export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-F$S/Frameworks -C link-arg=-L$S/lib -C link-arg=-Wl,-undefined,dynamic_lookup"
exec cargo-zigbuild build --target "$T" "$@"
