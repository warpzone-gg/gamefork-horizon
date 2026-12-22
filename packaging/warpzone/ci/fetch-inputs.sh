#!/usr/bin/env bash
# Warpzone fork: fetches what a release build needs beside the checkout:
#  - warpzone-core into ext/warpzone, at the version in packaging/warpzone/warpzone-version
#    (github.com/warpzone-gg/warpzone);
#  - Horizon's exporter classes into exporters/: compiling them needs Minecraft's jars, which
#    never come near CI, so the bundle for this checkout's key (exporters_key.py) is a file of
#    this repository's `build-inputs` release. Only Horizon's own classes are in it.
set -euo pipefail
cd "$(dirname "$0")/../../.."
REPO=${GITHUB_REPOSITORY:-warpzone-gg/gamefork-horizon}
WZ=$(cat packaging/warpzone/warpzone-version)
if [ ! -d ext/warpzone/crates/core ]; then
  git clone -q --depth 1 -b "v$WZ" https://github.com/warpzone-gg/warpzone.git ext/warpzone
fi
KEY=$(python3 -I packaging/warpzone/ci/exporters_key.py .)
if ! grep -q "\"key\": \"$KEY\"" exporters/manifest.json 2>/dev/null; then
  rm -rf exporters && mkdir -p exporters
  curl -fsSL --retry 3 -o exporters.tar.gz \
    "https://github.com/$REPO/releases/download/build-inputs/exporters-$KEY.tar.gz" || {
    echo "no exporter bundle for key $KEY in the build-inputs release: compile it with"
    echo "horizon-prepare compile-exporters from your own Minecraft files and upload it there"
    exit 1
  }
  tar xzf exporters.tar.gz -C exporters && rm exporters.tar.gz
  grep -q "\"key\": \"$KEY\"" exporters/manifest.json
  # Only Horizon's classes and the manifest.
  stray=$(find exporters ! -type d ! -path exporters/manifest.json \
    ! \( -type f -name '*.class' \( -path 'exporters/server/dev/horizonlab/parity/*' -o -path 'exporters/client/dev/horizonlab/parity/*' \) \))
  [ -z "$stray" ] || { echo "not one of Horizon's classes: $stray"; exit 1; }
fi
echo "warpzone-core $WZ, exporters $KEY"
