#!/usr/bin/env bash
# Warpzone fork: builds one platform's release archive into dist/ (the release workflow,
# .github/workflows/warpzone-release.yml, runs it once per platform; it works locally too).
#   packaging/warpzone/ci/build.sh <linux|windows|macos|portmaster|android> <version>
#   packaging/warpzone/ci/build.sh macos-arch <aarch64|x86_64>   # one Mac architecture's programs
# (the workflow builds the two Mac architectures in jobs of their own; `macos` then takes their
# programs from target/<arch>-apple-darwin/release when MACOS_PREBUILT=1)
# Needs ext/warpzone (warpzone-core at packaging/warpzone/warpzone-version) and the exporter
# bundle in exporters/ (packaging/warpzone/ci/fetch-inputs.sh fetches both). The game reaches
# WARPZONE_DEFAULT_SERVER (https://warpzone.gg when unset).
set -euo pipefail
cd "$(dirname "$0")/../../.."
PLATFORM=${1:?platform}; VERSION=${2:?version}
export HORIZON_WARPZONE_VERSION="${HORIZON_WARPZONE_VERSION:-$VERSION}"
export WARPZONE_DEFAULT_SERVER="${WARPZONE_DEFAULT_SERVER:-https://warpzone.gg}"
[ -f exporters/manifest.json ] || { echo "exporters/ missing: packaging/warpzone/ci/fetch-inputs.sh"; exit 1; }
[ -d ext/warpzone/crates/core ] || { echo "ext/warpzone missing: packaging/warpzone/ci/fetch-inputs.sh"; exit 1; }
# Since upstream's 2026-12 layout the `horizon-client` program is horizon-game's.
BINS=(-p horizon-game -p horizon-client-lib --bins -p horizon-prepare -p horizon-server)
PROGRAMS=(horizon-client horizon-ctl horizon-prepare horizon-server)
mkdir -p dist
# The wasm mods' standard library member, beside every game program (xtask package checks it).
WASM_STD=dist/horizon-wasm-std.wasm
wasm_std() { [ -f "$WASM_STD" ] || cargo run --locked -q -p cargo-horizon-mod -- wasm-std "$WASM_STD"; }
# package <folder with the programs> <exe suffix> <output folder>
package() {
  cp "$WASM_STD" "$1/"
  cargo run --locked -q -p xtask -- package "$1/horizon-client$2" "$3"
  cp packaging/warpzone/README-player.txt "$3/README-Warpzone.txt"
}

case "$PLATFORM" in
linux)
  wasm_std
  cargo build --release --locked "${BINS[@]}"
  D="horizon-$VERSION-linux-x86_64"
  package target/release "" "dist/$D"
  tar czf "dist/$D.tar.gz" -C dist "$D"
  ;;
windows)
  wasm_std
  cargo build --release --locked --target x86_64-pc-windows-gnu "${BINS[@]}"
  W="horizon-$VERSION-windows-x86_64"
  package target/x86_64-pc-windows-gnu/release .exe "dist/$W"
  for exe in "dist/$W"/*.exe; do
    # MinGW's runtime DLLs are not on players' machines: everything must link statically.
    if x86_64-w64-mingw32-objdump -p "$exe" | grep -iE "DLL Name: (libwinpthread|libgcc|libstdc)"; then
      echo "MinGW runtime DLL needed by $exe"; exit 1
    fi
  done
  ( cd dist && rm -f "$W.zip" && python3 -I -c 'import shutil,sys; shutil.make_archive(sys.argv[1], "zip", ".", sys.argv[1])' "$W" )
  ;;
macos-arch)
  MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release --locked --target "$VERSION-apple-darwin" "${BINS[@]}"
  exit 0
  ;;
macos)
  # Universal (Apple Silicon + Intel), built on a Mac, signed ad hoc (no notarization).
  wasm_std
  export MACOSX_DEPLOYMENT_TARGET=11.0
  if [ "${MACOS_PREBUILT:-}" != 1 ]; then
    for a in aarch64 x86_64; do cargo build --release --locked --target "$a-apple-darwin" "${BINS[@]}"; done
  fi
  U=target/universal-apple-darwin/release; mkdir -p "$U"
  for b in "${PROGRAMS[@]}"; do
    lipo -create -output "$U/$b" "target/aarch64-apple-darwin/release/$b" "target/x86_64-apple-darwin/release/$b"
    codesign --force --sign - --identifier "gg.warpzone.horizon.${b#horizon-}" "$U/$b"
  done
  M="horizon-$VERSION-macos-universal"
  package "$U" "" "dist/$M"
  for b in "${PROGRAMS[@]}"; do codesign --verify --strict "dist/$M/$b"; done
  COPYFILE_DISABLE=1 tar czf "dist/$M.tar.gz" -C dist "$M"
  ;;
portmaster)
  # aarch64 Linux handhelds: glibc 2.27, linked by zig (scripts/arm-cargo.sh).
  wasm_std
  scripts/arm-cargo.sh --release --locked "${BINS[@]}"
  P="horizon-$VERSION-portmaster"
  rm -rf "dist/$P" && mkdir -p "dist/$P"
  package target/aarch64-unknown-linux-gnu/release "" "dist/$P/horizon"
  cp packaging/warpzone/portmaster/Horizon.sh "dist/$P/"
  cp packaging/warpzone/portmaster/port.json packaging/warpzone/portmaster/README.md "dist/$P/horizon/"
  ( cd "dist/$P" && rm -f "../$P.zip" && python3 -I -m zipfile -c "../$P.zip" Horizon.sh horizon )
  ;;
android)
  IFS=. read -r MA MI PA <<<"${VERSION%%-*}"
  CODE=$((MA * 1000000 + MI * 1000 + PA))     # grows with every version
  packaging/warpzone/android/build.sh "$VERSION" "$CODE" release
  ;;
*) echo "unknown platform $PLATFORM"; exit 1 ;;
esac
ls -la dist/horizon-"$VERSION"-*
