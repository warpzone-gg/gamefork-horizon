#!/usr/bin/env bash
# Warpzone fork: builds the Android APK (arm64-v8a).
#
#   packaging/warpzone/android/build.sh <versionName> <versionCode> [profile]
#
# Output: dist/horizon-<versionName>-android.apk. Signed with the keystore in
# $ANDROID_KEYSTORE (password in $ANDROID_KEYSTORE_PASS_FILE), by default .state/android-release.jks,
# made once when missing (never lose it: updates need the same key).
# Needs ANDROID_HOME (build-tools 35, platform 35) and ANDROID_NDK_HOME (r27).
# The APK carries none of Minecraft's files.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
VERSION="${1:?versionName}"; CODE="${2:?versionCode}"; PROFILE="${3:-fast}"
# shellcheck source=/dev/null
[ -f "$ROOT/env.sh" ] && source "$ROOT/env.sh"
# shellcheck source=/dev/null
source "$HERE/env.sh"
export HORIZON_WARPZONE_VERSION="$VERSION"
BT="$ANDROID_HOME/build-tools/35.0.0"
JAR="$ANDROID_HOME/platforms/android-35/android.jar"
OUT="$ROOT/scratch/android-apk"
rm -rf "$OUT"; mkdir -p "$OUT/classes" "$OUT/res" "$OUT/lib/arm64-v8a" "$ROOT/dist"

echo "=== native library ($PROFILE)"
# Rust's own Android target keeps every `thread_local!` in a pthread key of its own; bionic has 128
# for the whole process (the GPU driver's and ART's among them), and the game outgrew them with the
# 2026-12 upstream merge (262 thread_local! blocks: an abort in LazyKey::lazy_init, a driver crash).
# This target is Rust's aarch64-linux-android with `has-thread-local` on: thread-locals become
# emulated TLS (`__emutls`, one key for all of them). std is built for it (-Zbuild-std, rust-src).
SPEC="$HERE/target-spec/aarch64-linux-android.json"
TD="${CARGO_TARGET_DIR:-$ROOT/target}"
# Emulated TLS's `__emutls_get_address` is compiler-rt's, which Rust's own builtins leave out.
BUILTINS="$(ls "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/linux-x86_64/lib/clang/*/lib/linux/libclang_rt.builtins-aarch64-android.a | head -1)"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=$BUILTINS"
( cd "$ROOT" && RUSTC_BOOTSTRAP=1 cargo build -Zjson-target-spec -Zbuild-std=std,panic_unwind -j "${JOBS:-10}" --target "$SPEC" --profile "$PROFILE" -p horizon-android )
"$NDK_STRIP" --strip-unneeded -o "$OUT/lib/arm64-v8a/libhorizon_android.so" \
  "$TD/aarch64-linux-android/$PROFILE/libhorizon_android.so"

echo "=== activity"
javac -nowarn --release 11 -cp "$JAR" -d "$OUT/classes" $(find "$HERE/java" -name '*.java') 2>&1 | grep -v "^warning\|^1 warning" || true
"$BT/d8" --min-api 26 --lib "$JAR" --output "$OUT" $(find "$OUT/classes" -name '*.class')

echo "=== resources"
"$BT/aapt2" compile --dir "$HERE/res" -o "$OUT/res.zip"
"$BT/aapt2" link -o "$OUT/unaligned.apk" -I "$JAR" --manifest "$HERE/AndroidManifest.xml" \
  --min-sdk-version 26 --target-sdk-version 35 --version-code "$CODE" --version-name "$VERSION" \
  "$OUT/res.zip"
python3 - "$OUT" <<'PY'
import sys, zipfile, os
out = sys.argv[1]
with zipfile.ZipFile(f"{out}/unaligned.apk", "a") as z:
    z.write(f"{out}/classes.dex", "classes.dex", compress_type=zipfile.ZIP_DEFLATED)
    # Compressed (extractNativeLibs=true): a 58 MB library packs to about a third.
    z.write(f"{out}/lib/arm64-v8a/libhorizon_android.so", "lib/arm64-v8a/libhorizon_android.so",
            compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
PY
"$BT/zipalign" -P 16 -f 4 "$OUT/unaligned.apk" "$OUT/aligned.apk"

KS="${ANDROID_KEYSTORE:-$ROOT/.state/android-release.jks}"
KP="${ANDROID_KEYSTORE_PASS_FILE:-$ROOT/.state/android-release.pass}"
if [ ! -f "$KS" ]; then
  echo "=== new signing key in $KS (keep it)"
  mkdir -p "$(dirname "$KS")" "$(dirname "$KP")"
  head -c 24 /dev/urandom | base64 | tr -d '/+=' > "$KP"
  chmod 600 "$KP"
  keytool -genkeypair -keystore "$KS" -storepass "$(cat "$KP")" \
    -alias horizon -keyalg RSA -keysize 3072 -validity 20000 -dname "CN=Horizon Warpzone" >/dev/null 2>&1
fi
APK="$ROOT/dist/horizon-$VERSION-android.apk"
"$BT/apksigner" sign --ks "$KS" --ks-pass "file:$KP" --out "$APK" "$OUT/aligned.apk"
"$BT/apksigner" verify "$APK"
rm -rf "$OUT"
echo "APK: $APK ($(du -h "$APK" | cut -f1)), versionCode $CODE"
