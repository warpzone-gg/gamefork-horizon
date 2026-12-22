#!/bin/bash
# Warpzone fork: PortMaster launch script for Horizon (aarch64 Linux handhelds).
# PortMaster's usual preamble: find its control folder, the controls and the CFW's quirks.
XDG_DATA_HOME=${XDG_DATA_HOME:-$HOME/.local/share}
if [ -d "/opt/system/Tools/PortMaster/" ]; then
  controlfolder="/opt/system/Tools/PortMaster"
elif [ -d "/opt/tools/PortMaster/" ]; then
  controlfolder="/opt/tools/PortMaster"
elif [ -d "$XDG_DATA_HOME/PortMaster/" ]; then
  controlfolder="$XDG_DATA_HOME/PortMaster"
else
  controlfolder="/roms/ports/PortMaster"
fi
source "$controlfolder/control.txt"
[ -f "${controlfolder}/mod_${CFW_NAME}.txt" ] && source "${controlfolder}/mod_${CFW_NAME}.txt"
get_controls

GAMEDIR="/$directory/ports/horizon"
cd "$GAMEDIR" || exit 1
> "$GAMEDIR/log.txt" && exec > >(tee "$GAMEDIR/log.txt") 2>&1
$ESUDO chmod +x "$GAMEDIR/horizon-client" "$GAMEDIR/horizon-ctl" "$GAMEDIR/horizon-prepare" "$GAMEDIR/horizon-server" 2>/dev/null

# The game files: made on the PC from the player's own Minecraft 26.3 (horizon-client
# --export-android writes Downloads/Horizon-26.3-android.zip); copied into this folder, they
# are unpacked once into prepared/ (by the game itself: not every handheld has unzip).
for z in "$GAMEDIR"/Horizon-*-android.zip; do
  [ -f "$z" ] || continue
  pm_message "Unpacking the game files..." 2>/dev/null
  rm -rf "$GAMEDIR/prepared.new" && mkdir -p "$GAMEDIR/prepared.new"
  if "$GAMEDIR/horizon-client" --import-files "$z" "$GAMEDIR/prepared.new"; then
    rm -rf "$GAMEDIR/prepared" && mv "$GAMEDIR/prepared.new" "$GAMEDIR/prepared" && rm -f "$z"
  else
    echo "Horizon: could not unpack $z"
  fi
done
RES=""
for d in "$GAMEDIR/prepared/26.3" "$GAMEDIR/prepared"; do
  [ -f "$d/horizon-resources.json" ] && RES="$d" && break
done
if [ -z "$RES" ]; then
  echo "Horizon: no game files. On your PC run: horizon-client --export-android"
  echo "and copy Horizon-26.3-android.zip into $GAMEDIR"
  pm_message "No game files: on your PC run horizon-client --export-android and copy Horizon-26.3-android.zip into ports/horizon" 2>/dev/null
  sleep 8
  pm_finish
  exit 1
fi

# Everything the game writes stays in this folder; the lighter handheld settings come once.
mkdir -p "$GAMEDIR/home" "$GAMEDIR/warpzone"
ENVS=(HORIZON_HOME="$GAMEDIR/home" WARPZONE_HOME="$GAMEDIR/warpzone" HORIZON_HANDHELD=1
      HORIZON_LAUNCHER_NO_SELF_UPDATE=1 XDG_DATA_HOME="$GAMEDIR/home/xdg")
ARGS=(--resources "$RES" "$@")
pm_platform_helper "$GAMEDIR/horizon-client" 2>/dev/null

if [ -n "$WAYLAND_DISPLAY" ] || [ -n "$DISPLAY" ]; then
  # A desktop on the device (ROCKNIX's sway, an X server): a window of its own.
  env "${ENVS[@]}" ./horizon-client "${ARGS[@]}"
else
  # KMS/DRM only (ArkOS, muOS, Knulli...): inside PortMaster's Weston runtime.
  weston_runtime="weston_pkg_0.2"
  weston_dir=/tmp/weston
  if [ ! -f "$controlfolder/libs/${weston_runtime}.squashfs" ]; then
    if [ ! -f "$controlfolder/harbourmaster" ]; then
      pm_message "This port needs the latest PortMaster for its Weston runtime." 2>/dev/null
      sleep 5
      exit 1
    fi
    $ESUDO "$controlfolder/harbourmaster" --quiet --no-check runtime_check "${weston_runtime}.squashfs"
  fi
  $ESUDO mkdir -p "${weston_dir}"
  $ESUDO umount "${weston_dir}" 2>/dev/null
  $ESUDO mount "$controlfolder/libs/${weston_runtime}.squashfs" "${weston_dir}"
  $ESUDO env "${ENVS[@]}" "$weston_dir/westonwrap.sh" drm gl kiosk system \
    ./horizon-client "${ARGS[@]}"
  $ESUDO "$weston_dir/westonwrap.sh" cleanup
  $ESUDO umount "${weston_dir}"
fi
pm_finish
