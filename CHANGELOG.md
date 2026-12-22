# Horizon on Warpzone: what's new

## 0.2.28

- Android: the app is now called Horizon on the home screen and in its own texts (it was labelled "Minecraft"). Open the game-files zip with "Horizon" from now on.
- The friend list shows friends playing this game as "Horizon".

## 0.2.27

- Horizon for Warpzone is now public: its source code and every release are on GitHub at https://github.com/warpzone-gg/gamefork-horizon, built for Linux, Windows, macOS, Android and PortMaster handhelds.
- Online play goes through Warpzone 0.3.80.

## 0.2.26

- Brought up to date with Horizon's own development of the last four weeks: many hundreds of fixes to make the game behave exactly like Minecraft 26.3, and faster chunk loading and rendering.
- New graphics options from Horizon: a Ray Tracing setting (Auto, On, Off), an FOV Effects slider, an HDR Color Boost slider for wide-gamut displays, and resource packs with OptiFine's Better Grass.
- Controllers: a DualShock 4 rumbles and lights up, an Xbox pad's impulse triggers work, and rumble strength has sliders.
- Android: this update needs new game files once. Start Horizon on your PC, run "horizon-client --export-android" and open the new zip on the phone or tablet again; the app says so when its files are too old. On the PC the game prepares its new files by itself.
- Everything Warpzone keeps working as before: your Warpzone account and worlds, warp mode, splitscreen, playing in friends' rooms, watching, mods from the Warpzone archive, and Android.

## 0.2.25

- Android: the touch controls work again. Dragging a finger over the world turns the view, and holding a finger still on a block breaks it (both were lost in November, when the game started to count only a window that could grab the mouse as holding it; a phone never can).
- Android: the "Loading..." screen no longer stays up over the running game. On some devices the game could not put a picture on the screen while that overlay covered it, and the overlay waited for exactly that picture; it now goes away after a short moment either way.

## 0.2.24

- Mods: Horizon content mods (new blocks, items, recipes, textures; no code) come from the Warpzone mod archive now. Add them on the game's Mods page in the Warpzone launcher; the game loads them at its next start.
- A shared world runs with the host's mods, and everyone who joins gets exactly the same ones: a friend with other mods (or none) installs the world's mods when joining and the game starts again straight into the world.

## 0.2.23

- Watch a friend's world: in the Warpzone launcher's room list choose Watch, or pick "Watch a Warpzone World" under Multiplayer. You fly through the world in spectator mode, change nothing in it, don't take a player's place, and nothing of yours is saved there.
- Online: when your connection to a friend's world drops, the game joins the room again by itself (a few seconds later) and you continue with everything you had; the players at your screen in splitscreen come back with you, each on their own controller. A world that was closed is not retried.
- Splitscreen: nobody waits for anybody. A player whose controller went away waits in the world while the others play on; that controller back, or another one pressing A, takes the seat again (B lets the player leave).
- Android: the game has sound now. It goes quiet while the app is in the background.
- macOS: a DualSense connected by USB rumbles (it already did on Windows and Linux).

## 0.2.22

- Android: a start that could not draw yet no longer uncovers a black screen; the loading screen stays until the game is really on screen. If the graphics driver gives up during loading, the game now closes with a report instead of staying black for good, and a window that comes back from the background without a picture tries again until it has one.
- Android: when the game shows nothing for a minute while it is in front, or the previous run ended abnormally (crash, hang, killed for memory), it reports that by itself so it can be fixed.

## 0.2.21

- Warp and the launcher's party: the launcher's main player (the one at the top of the Warpzone launcher) is always player 1, and the game continues that player's world: the world this group last played with that main player, else the main player's own last world. The same players with the same main player always get the same world; switch the main player in the launcher and the game follows. Horizon no longer guesses a world from the other players' saves.

## 0.2.20

- Android: fixed a crash right after the loading screen on some devices (the graphics driver ran out of room while preparing the shaders).
- Splitscreen: player 1's view is labelled with their name (e.g. their Warpzone account) instead of "P1", like everyone else's.
- Fixed: warp with the players in another order (someone else as player 1) started a new "Warp World" for them and lost the group's world. Warp now finds the group's world in any seated player's saves and plays it from there, and a new world never replaces the group's world in someone else's saves.

## 0.2.19

- Big worlds go to the cloud now: a world is uploaded as many small pieces (one per region of the map), and after a session only the parts that changed are sent again. Warpzone takes savegames of up to 1 GB per account.
- Warp downloads the world you played last when another device has a newer copy (or this one has none) before it starts, so you continue where you left off on the other device.
- Fixed: after starting straight into a world (warp, or a world chosen in the launcher), "Upload your world?" never came and the world was not uploaded.

## 0.2.18

- Splitscreen straight from the launcher: everyone picked in "Who plays?" is in the world at once, each as their own Warpzone account and at the controller they picked there, without pressing join or choosing a profile. A seat whose controller isn't found presses A on any free one.
- Worlds brought over from another launcher (offline accounts): whoever opens the world plays their own character with their own statistics and advancements, even when the world was last saved by someone else. Statistics and advancements now move along with a character to its Warpzone account.
- Warp: a group of players that never warped together continues player 1's world (preferably one where everyone already has a character) instead of starting a new "Warp World".
- Test runs that stop at their time limit no longer file crash reports.

## 0.2.17

- Every Warpzone player keeps their own character in a shared world: inventory, position and progress belong to the account, not to the name or the controller. Whoever is player 1 next time, whichever seat or controller someone picks, and after a rename, each account picks up exactly where it left off. Friends who join over a Warpzone room get their own character the same way. Characters saved by earlier versions move over by themselves on the first join.
- Android: fixed a crash ("no offscreen target") when the app went to the background and came back.
- Up to date with Horizon of 14 November 2026 (about 7,800 changes since 0.2.16): many Minecraft-parity fixes for mobs, blocks, commands and multiplayer, rendering and performance work, and better controller support. Game files are prepared once more on the first start.

## 0.2.16

- Warp menu: every button shows its key (or controller button while you play with one), a hint bar at the bottom lists them, and holding Q or B to quit fills a ring. One tile per seat, including free seats a controller can join. Esc (or B) from Change Mode or Players goes back to the warp menu.

## 0.2.15

- Android: the profile switcher now really lists the Warpzone launcher's players (all of them, with their names, the launcher's current player first), as the launcher 0.3.26 hands them over. After switching players in the launcher, the new one keeps their name instead of showing as "Player".

## 0.2.14

- Android: without the game files, Horizon again shows how to get them instead of loading for ever.
- Android: the profile switcher lists all of the Warpzone launcher's players, not only the current one (needs the launcher update that hands them over). An extra made-up "Player12345" profile from before the launcher's player arrived goes away unless it has worlds.

## 0.2.13

- Up to date with Horizon of 7 November 2026 (about 1,150 merged changes since 0.2.12): a PvP & HUD widget editor (move, resize and reset HUD widgets), chunk pregeneration for your own worlds (Extras, then /pregen), many shader-pack fixes, faster culling, and lots of Minecraft-parity fixes for mobs, blocks, commands and multiplayer.

## 0.2.12

- Warp mode: started from the Warpzone launcher's Warp (or with "start games in warp" on), Horizon goes straight into your last world, or a new one. ESC or START opens the warp menu: resume, change mode, switch to another game, players, or quit.
- The launcher's common settings apply: display mode, VSync, volumes and language.
- Warpzone achievements, earned by each player on their own account, also in splitscreen: 19 from Minecraft's advancements, plus couch co-op, joining a friend's room and sharing your world.
- Your Warpzone friends: Play with Friends and the warp menu show who is online and what they play.
- Warpzone's texts in French, Spanish, Chinese and Russian too (besides English and German), and the "Preparing Minecraft's files" screen in your language.

## 0.2.11

- macOS: Horizon now runs on Macs (Apple Silicon and Intel, macOS 11 or newer), installed and updated by the Warpzone launcher. A DualSense works as a controller there, but without rumble and adaptive triggers.
- Handhelds: a PortMaster build for ARM Linux handhelds. Copy it into ports/, then copy the game files your PC makes with `horizon-client --export-android` into ports/horizon/. Lighter graphics settings on the first start.
- A mistyped command-line option is no longer sent in as a crash report.

## 0.2.10

- Warpzone accounts follow you to every device: your controls, key bindings, chat and accessibility options and your language come along with your Warpzone account.
- Your worlds too: when you leave a world the game asks "Upload your world?" (Upload, Not Now, Always), and on your other device the title screen offers "Download the newer world?". A world changed on both devices asks which one to keep; a replaced world is kept in backups.
- Splitscreen profiles: Enter Link Code adds a Warpzone account from another device; the chain button beside a Warpzone account shows its link code.
- A Warpzone name someone else already has: the profile page asks for another one, and for the first player the title screen offers another name.

## 0.2.9

- A shared world now takes 16 players instead of 8: Play with Friends (Warpzone room) and Open to LAN let up to 16 people play in your world.

## 0.2.8

- Warpzone room browser: Multiplayer lists the open Warpzone worlds you may join ("Warpzone World", with the world, its host and the player count), beside LAN worlds; select one and Join Server.
- Room visibility: on Play with Friends choose who sees your world before you start sharing: Unlisted (code or invite link only, as before), Friends (listed for your Warpzone friends) or Public (listed for everyone).
- Invite links: Play with Friends has Copy Invite Link; a link pasted into Direct Connection or Join a Friend joins the room without its code.
- Warpzone texts no longer show as raw keys while joining a room; German translations for them.

## 0.2.7

- Android: you play as the player picked in the Warpzone launcher, also when the game is still running in the background: starting it from the launcher with another player (or to join a room) saves your world and starts the game again as that player.
- Android: the on-screen keyboard only opens when you tap a text field, no longer by itself over Select World's list.

## 0.2.6

- Android: a loading screen right away instead of seconds of black while the game starts.
- Android: new touch controls, like the official touch editions, and several fingers work at once: move with the stick (it appears where your thumb lands; push it past the ring to sprint) while you look around, jump and break. Tap a block to place or use, tap a mob to hit it, hold your finger on a block to break it (or hold to eat, draw a bow, raise a shield). Jump and sneak buttons on the right (sneak toggles; while flying they fly up and down), the inventory button beside the hotbar, hold a hotbar slot to drop its item, pause and chat at the top left.

## 0.2.5

- Android runs smoother: phones and tablets start with lighter settings (6 chunks render distance, the world drawn at half resolution with sharp menus, fast leaves, no clouds, fewer particles, 60 FPS cap, three chunk workers). They are applied once, also to an existing install; everything stays adjustable in Video Settings.
- Android: the launcher's account name is used at once, the tutorial names the touch controls, and no tooltip stays behind after a tap.
- Android: a new app icon, the block in white with fine lines on Minecraft green.
- Android: no more "app isn't responding" when the screen locks while the game loads, and no crash ("Permission denied") when a game-files folder on the phone cannot be read: the app shows how to get the files instead.

## 0.2.0

- Horizon on Android (preview, phones and tablets with arm64): the app is called "Minecraft". Your phone gets the game files from your PC: run `horizon-client --export-android` there (it saves Horizon-26.3-android.zip in Downloads), bring the zip to the phone (Warpzone launcher: Send to my other devices, a USB cable or a cloud folder) and open it with the app once.
- Touch controls on Android: a stick on the left, drag anywhere else to look, tap to hit; buttons for jump, sneak, use, inventory, chat and the menu; tap a hotbar slot to pick it. In menus your finger is the pointer; tap beside an inventory to close it, Back closes screens. Bluetooth controllers and keyboards work too.
- Not on Android yet: sound, typing with the on-screen keyboard (chat and names need a hardware keyboard), joining a room from the launcher while the app is already open.

## 0.1.0

- First Warpzone release of Horizon: Minecraft: Java Edition 26.3 rebuilt on a new engine in Rust.
- No extra launcher: on the first start the game prepares its files from your own Minecraft 26.3 (a minute or two), then opens the title screen.
- Every player plays as their own Warpzone account. Splitscreen is on: press a button on another controller in a world to join, up to 16 players on one screen.
- Online with friends: Game Menu, Play with Friends, Start Sharing opens your world as a Warpzone room. Friends type the 6-letter code in Multiplayer, Direct Connection, or join from the Warpzone launcher. Your splitscreen players can come along.
