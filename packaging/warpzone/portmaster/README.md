# Horizon for PortMaster (aarch64)

Minecraft: Java Edition 26.3 rewritten in Rust (Warpzone build). Not an official Minecraft
product; nothing of Minecraft is included.

1. Copy `Horizon.sh` and the `horizon/` folder into your `ports/` folder.
2. On your PC (Linux or Windows build of Horizon, after it prepared its files once) run
   `horizon-client --export-android`. It writes `Downloads/Horizon-26.3-android.zip`.
3. Copy that zip into `ports/horizon/`. The first start unpacks it (it is deleted after).

The game runs in a window of the device's desktop (Wayland/X11) or, on KMS-only systems,
inside PortMaster's Weston runtime. It needs a GPU with Vulkan or OpenGL ES 3. Saves, options
and Warpzone accounts stay in `ports/horizon/home` and `ports/horizon/warpzone`; `log.txt`
has the last run's log.
