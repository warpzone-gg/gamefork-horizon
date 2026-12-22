Horizon for Warpzone
====================

Minecraft: Java Edition 26.3, rewritten in Rust (https://github.com/horizon-rust/horizon, LGPL-3.0-or-later),
with Warpzone accounts, splitscreen and online play through Warpzone rooms.

You need your own Minecraft: Java Edition 26.3: play it once in the official launcher. On the
first start Horizon prepares its files from that copy (a minute or two). If your Minecraft is
somewhere else, choose its folder for Horizon in the Warpzone launcher, or start the game with
HORIZON_MINECRAFT_DIR=<folder>.

Splitscreen: in a world, press a button on another controller, then A to join as your own
Warpzone account. Online: Game Menu > Play with Friends > Start Sharing gives a 6-letter code;
friends type it in Multiplayer > Direct Connection, or join from the Warpzone launcher.

Android (phone or tablet): the app cannot prepare the files itself. On this PC run
  horizon-client --export-android
(Windows: horizon-client.exe --export-android). It writes Horizon-26.3-android.zip into your
Downloads folder. Bring it to the phone (Warpzone launcher: Send to my other devices, a USB
cable or a cloud folder), tap it in the Files app and open it with "Minecraft", or share it to
the app. It is imported once (about 700 MB).

Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.
