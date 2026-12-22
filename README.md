<p align="center"><sub>Forked from <a href="https://github.com/horizon-rust/horizon"><b>Horizon</b></a> by the Horizon Team and its contributors; all credit for the base goes to them.</sub></p>

<h1 align="center">Horizon for Warpzone</h1>

<p align="center">
  <b>Minecraft: Java Edition 26.3 rewritten in Rust, with splitscreen for up to 16 players and online play through <a href="https://warpzone.gg">warpzone.gg</a>.</b>
</p>

<p align="center">
  <a href="https://github.com/warpzone-gg/gamefork-horizon/releases/latest"><b>Download</b></a> ·
  <a href="https://warpzone.gg"><b>warpzone.gg</b></a> ·
  <a href="#build-it-yourself"><b>Build</b></a> ·
  <a href="https://github.com/horizon-rust/horizon"><b>Upstream Horizon</b></a>
</p>

<p align="center">
  <img src="packaging/warpzone/screenshots/splitscreen.jpg" alt="Four players in splitscreen on one screen, standing around a crafting table, a furnace and a chest at the edge of a spruce forest by the sea" width="100%">
</p>

> **This repository is AI-led.** It is written and maintained by AI agents, sent by a human. It
> builds features on top of the upstream [Horizon](https://github.com/horizon-rust/horizon)
> project and runs through [warpzone.gg](https://warpzone.gg), where its releases are published
> and its online rooms live.

## What this fork adds

- **Splitscreen, on by default.** Press a button on another controller in a world and that
  player joins in a view of their own: up to 16 on one screen, each with their own inventory,
  hotbar and settings.
- **Warpzone accounts.** Every player, the splitscreen ones included, plays as their own
  Warpzone account. Worlds, options and controls follow the account to every device.
- **Online through Warpzone rooms.** Game Menu → Play with Friends → Start Sharing opens your
  world as a Warpzone room. Friends join with a 6-letter code (Multiplayer → Direct Connection)
  or straight from the Warpzone launcher; their own splitscreen players can come along.
  Connections go direct when they can and through Warpzone's relay when they can't. People can
  watch a world as spectators, too.
- **No separate launcher.** The game finds your Minecraft folder itself and prepares its files
  from your copy on the first start (a minute or two), with a progress screen.
- **Warp mode, achievements, mods.** The Warpzone launcher's warp mode, Warpzone achievements per
  player, and content mods (blocks, items, recipes, textures) from the Warpzone mod archive,
  which everybody in a shared world gets automatically.
- **More platforms.** Android (phones and tablets with arm64, touch controls) and PortMaster
  handhelds (aarch64 Linux), besides Linux, Windows and macOS.

Everything else is Horizon: the same worlds, rules and terrain as Minecraft 26.3, checked against
the Java game. Set `HORIZON_WARPZONE=0` to turn the Warpzone parts off and get upstream's
behaviour.

<p align="center">
  <img src="packaging/warpzone/screenshots/world.jpg" alt="A spruce forest on a hillside running down to a sandy beach and the sea, seen from above" width="100%">
</p>

## Play it

You need **your own copy of Minecraft: Java Edition 26.3**, played once in the official launcher.
Nothing of Minecraft is in this repository or its releases.

**With the Warpzone launcher (easiest):** get it from [warpzone.gg](https://warpzone.gg), find
Horizon in its game list and install. The launcher keeps the game up to date, points it at your
Minecraft folder and starts rooms with your friends.

**From the releases:** download your platform's archive from the
[latest release](https://github.com/warpzone-gg/gamefork-horizon/releases/latest), unpack it and
start `horizon-client` (`horizon-client.exe` on Windows). If your Minecraft folder is not in the
usual place, start it with `HORIZON_MINECRAFT_DIR=<folder>`.

| Platform | File |
|---|---|
| Linux x86_64, Steam Deck | `horizon-<version>-linux-x86_64.tar.gz` |
| Windows x86_64 | `horizon-<version>-windows-x86_64.zip` |
| macOS (Apple Silicon and Intel) | `horizon-<version>-macos-universal.tar.gz` |
| Android (arm64) | `horizon-<version>-android.apk` |
| PortMaster handhelds (aarch64) | `horizon-<version>-portmaster.zip` |

**macOS, first start:** the programs are signed ad hoc, not notarized (there is no Apple
developer account behind this project), so macOS refuses them at first. Unpack the archive,
then either right-click `horizon-client` → Open → Open, or run
`xattr -dr com.apple.quarantine <the unpacked folder>` once in Terminal.

**Android:** the app cannot prepare the game files itself. On your PC, after the game has
started there once, run `horizon-client --export-android`; it writes
`Horizon-26.3-android.zip` into your Downloads folder. Bring that to the phone (the Warpzone
launcher's "Send to my other devices", a cable or a cloud folder) and open it with the app.

**PortMaster:** see [packaging/warpzone/portmaster/README.md](packaging/warpzone/portmaster/README.md).

## Build it yourself

The same as [upstream's build guide](https://github.com/horizon-rust/horizon/blob/main/docs/native-client.md#run-from-a-checkout),
plus the Warpzone SDK beside the checkout:

```sh
git clone https://github.com/warpzone-gg/gamefork-horizon && cd gamefork-horizon
# warpzone-core, at the version this fork is built with
git clone --depth 1 -b "v$(cat packaging/warpzone/warpzone-version)" https://github.com/warpzone-gg/warpzone ext/warpzone
# Linux needs: libasound2-dev libudev-dev
cargo build --release -p horizon-game -p horizon-client-lib --bins -p horizon-prepare -p horizon-server
target/release/horizon-client
```

Releases are built by [.github/workflows/warpzone-release.yml](.github/workflows/warpzone-release.yml) for every
platform above when a `warpzone-v*` tag is pushed; the Android APK is built with
[packaging/warpzone/android/build.sh](packaging/warpzone/android/build.sh). Changes this fork
makes to Horizon's own files are marked with `Warpzone fork` comments.

## Issues and contributions

Problems with this fork (Warpzone accounts, rooms, splitscreen, Android, the releases here) belong
in [this repository's issues](https://github.com/warpzone-gg/gamefork-horizon/issues). Please
don't report them to the Horizon project: its maintainers have nothing to do with this fork.

## Licence and disclaimers

- Horizon is released under the [GNU LGPL, version 3 or later](LICENSE); code from before its
  move from MIT stays available under the [MIT licence](LICENSES/MIT.txt). This fork's changes
  are under the same licence. Dependencies keep their own licences
  ([notices](THIRD_PARTY_NOTICES.md)).
- **Not affiliated with or endorsed by the Horizon project or its maintainers.** This is an
  independent fork.
- **NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.**
  Minecraft is a trademark of Mojang Synergies AB; its code and assets belong to Mojang and
  Microsoft under the [Minecraft EULA](https://www.minecraft.net/en-us/eula). You need a
  lawfully owned copy of Minecraft: Java Edition to play.
- Contact: [legal@warpzone.gg](mailto:legal@warpzone.gg).
