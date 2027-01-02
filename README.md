# Shadowjog

<a href="https://recomplauncher.com"><picture><source media="(prefers-color-scheme: dark)" srcset="https://recomplauncher.com/assets/press/launcher/badge-light.svg"><img alt="Get it on RecompLauncher" src="https://recomplauncher.com/assets/press/launcher/badge-dark.svg" height="48"></picture></a>

*Shadowrun* for the Super Nintendo, reimplemented in Rust.  This repository doesn't contain any assets from the game. You supply a valid US ROM, and the engine extracts assets from it.

## Run it

For a release build, extract the archive for your system. On macOS, the universal ZIP supports Apple Silicon and Intel Macs. Open `Play.command` in the extracted folder to keep assets, settings and saves together. On Windows, open `shadowjog.exe`. The first launch asks for your headerless US Shadowrun ROM.

The ROM can be a headerless `.sfc` or `.smc` file, or a ZIP containing one such file.

### RecompLauncher

In Easy Setup, select your US Shadowrun ROM. Setup extracts the assets and keeps a private copy of the ROM in `recompdata/assets` for future updates. Play starts the game directly. Use **Open Mods Folder** to add mods.

Under RecompLauncher, Shadowjog uses `RECOMPLAUNCHER_DATA` as its working folder. Saves (`shadowjog.srm`) and settings (`shadowjog.cfg`) live there, separate from standalone play.

### Linux

Extract the Linux x86-64 tarball into a writable folder and run `./play.sh`. The launcher keeps assets, mods, settings and saves beside the executable. Paths passed to it are relative to that folder. Run `./shadowjog` directly to use your current working directory instead.

On Ubuntu 24.04, install the runtime libraries with `sudo apt install libsdl2-2.0-0 libasound2t64 libwayland-client0 libwayland-cursor0 libxkbcommon0 libx11-6 libxcursor1 libvulkan1`. Use a Vulkan driver for your GPU to enable widescreen and shaders. If graphics initialization fails, the game falls back to software. Use `./play.sh --software` to force it or `./play.sh --mute` for silent play.

The terminal reports the game window backend. Use `SDL_VIDEODRIVER=wayland ./play.sh` or `SDL_VIDEODRIVER=x11 ./play.sh` to select one explicitly. The editors use separate minifb windows. If the ROM picker does not appear, check your desktop portal or install Zenity. You can also run `./play.sh --extract="/absolute/path/to/Shadowrun.sfc"` and then `./play.sh`.

### Build from source

Install Rust through rustup. The project selects its Rust version automatically. On macOS, install the Xcode Command Line Tools with `xcode-select --install` if needed. On Windows, use the MSVC toolchain. First launch needs your US Shadowrun ROM without a copier header.

```sh
cargo run --release
```

On Linux, install the development packages before building. For Ubuntu 24.04 use `sudo apt install build-essential pkg-config libasound2-dev libsdl2-dev libwayland-dev libxkbcommon-dev`. For Arch-based systems use `sudo pacman -S --needed base-devel alsa-lib sdl2-compat wayland libxkbcommon libx11 libxcursor`. Renderer tests require a Vulkan adapter. See [Linux compatibility](docs/linux-compatibility.md) for the test matrix.

On macOS, run this command from the project folder in Terminal. The game uses Metal by default.

On Windows you can also double-click `target/release/shadowjog.exe`. The release build opens without a console. Select your ROM when prompted. The game extracts it into `assets` in the working folder (or `--assets=DIR`) and reuses those files on later launches. Cancelling exits setup. Keep the extracted assets private.

Headless runs and tests skip the picker. To prepare their assets manually, run `cargo run --release -- --extract=C:\path\to\shadowrun.sfc` from this folder. It extracts the ROM and exits.

Saves go to `shadowjog.srm` and settings to `shadowjog.cfg`, both in the current folder.

| Option | Effect |
|---|---|
| `--assets=DIR`, `--mods=DIR`, `--patches=DIR` | Use other folders than `assets`, `mods` and `patches` |
| `--extract=ROM` | Extract this ROM again and stop |
| `--prepare` with optional `--game=ROM` | Run windowless launcher setup using the supplied or retained ROM and stop |
| `--save=FILE` | Use another save file |
| `--wide`, `--instant-text`, `--shader=NAME` | Start with widescreen, instant text or a shader |
| `--new-topics`, `--quick-items` | Start with hints for new topics or quick item actions |
| `--bug-fixes` | Start with every bug fix on |
| `--software` | Draw without a graphics card |
| `--mute` | No sound |
| `--headless --frames=N` | Play N frames without a window and stop |
| `--input=700:Start,900:Down` | Press buttons on these frames, each for one frame |
| `--capture=50,100` | Save these frames in `target/frames` |

## Keyboard and mouse

Change the keys under **F1 → Keyboard bindings**. On the **Preset** row at the top, Left and Right switch between the two layouts below.

| Action | Arrow keys (default) | WASD |
|---|---|---|
| Move | Arrows | W, A, S, D |
| B: interact, confirm | Z | E |
| A: weapon | X | Q |
| X: spell | S | R |
| Y: shortcut | A | Space |
| Start: character | Enter | Enter |
| Select: party, go back | Shift | Shift |
| L, R | Q, W | Z, X |

## Optional help

On Linux, macOS and Windows, press **Alt+Enter** (**Option+Return** on Mac keyboards) or use **F1 → Display** to toggle fullscreen. Open **F1 → Enhancements** for these options. All are off by default.

- **[Nightfall](#mod-showcase)** adds a day and night cycle, rain, reflections and lighting on supported maps. Requires GPU rendering.
- **Instant text** shows text immediately.
- **New topics are bold**: under **Ask about**, a topic is bold while the person has a reply of their own to it that you have not heard. What you have heard is kept in each saved game, in a part of the slot that the original does not use. Topics are not marked in conversations that a mod adds.
- **Quick item actions**: the menu of a person or thing also lists what you carry that works on it, such as **Give Iced Tea**. Items that would only get you a refusal are left out, and so are weapons, armor, grenades and healing, which work on many targets. Use those from the inventory.

To find out what works, the game runs the item's script without its effects each time you open such a menu. This includes scripts from mods.

## Bug fixes

**F1 → Bug fixes** corrects mistakes of the original. Each has its own switch, and all are off by default.

- **Bulletproof Vest in stock**: the Dark Blade sells the Bulletproof Vest. In the US version it is always out of stock. If you are in the shop when you change this option, leave and come back.
- **Firearms caps at 9**: Firearms can only be raised to 9 instead of 16. From 9 on, every gun always hits.
- **Pushkin softlock fix**: Jake learns the **Head Computer** keyword when Drake dies. Without it, he cannot get any further with Professor Pushkin.
- **Shadowrunner stat fix**: whoever loses the weapon in hand goes back to their default weapon with its proper type, power and accuracy.

## Controllers

On Linux, the game uses SDL2 controller mappings and Xbox button names. Connect up to four pads over USB or Bluetooth. Rumble depends on device and driver support. If a pad is missing, check that your user can access the device and that SDL recognizes its mapping.

On macOS, connect your controller over Bluetooth or USB. The game reads controllers that macOS exposes through the Game Controller extended gamepad profile. The bindings use Xbox button names. Menu and Options map to Start and Back. Rumble requires controller haptics support.

On Windows, the game reads Xbox (XInput) pads, the DualSense and DualSense Edge, the 2026 Steam Controller, and other pads through DirectInput.

Press **F1** to find **Gamepad**, **Rumble**, **Right stick cursor** and **Gamepad bindings** together. Use **Gamepad** to turn controller input on or off and **Gamepad bindings** to change the buttons.

DirectInput does not tell what a button is called, so on other pads the names may not match. Bind them by pressing them. The first twelve buttons, the D-pad and the left stick work. Wheels, pedals and flight controls are ignored.

## Make a mod or edit a map

Start with [a Lua script](#lua-scripting), [paint tiles with F8](#tile-editor), or [build a room with F4](#world-editor). The [trigger walkthrough](#run-a-script-when-jake-enters-an-area) connects a Lua script to a spot on the map.

Run these commands in PowerShell from the folder containing this README and `Cargo.toml`, after the first launch. The examples use a separate save, mod folder and patch folder so you can experiment without changing your usual game.

```powershell
New-Item -ItemType Directory -Force workshop/mods, workshop/patches
cargo run --release -- --mods=workshop/mods --patches=workshop/patches --save=workshop/test.srm
```

On Linux, create the folders with `mkdir -p workshop/mods workshop/patches` and use the same Cargo command.

Use the second command again after changing a Lua file. Run without the three options to return to your usual game. Keep the workshop files together if you save in a custom room.

## Lua scripting

### Change what the Matchbox does

Create `workshop/mods/matchbox_126.lua` with this content. The suffix `_126` selects the Matchbox behavior. The game loads your version in place of `assets/scripts/objects/matchbox_126.lua`.

```lua
return function(self)
  local action = choose_verb(EXAMINE | USE)
  if action == EXAMINE then
    message(2, 20, 25, 4, 0x0800, "One dry match left.", 240)
  elseif action == USE then
    message(2, 20, 25, 4, 0x0800, "The match snaps.", 240)
  end
  remove(self)
end
```

Restart with the workshop options. Start a new game, wait until Jake can move in the morgue, then press **Start → Items → Matchbox**. Choose **Examine** or **Use** to see the corresponding message. The default keys are Enter for Start, Z to confirm and Shift to go back. This example replaces a story item’s normal behavior, so keep it in the workshop.

### Choose the right file

The game scans the selected mod folder and its subfolders at startup. The default folder is `mods`. Extraction rewrites `assets/scripts`, so copy any script you want to change into your mod folder first.

| File in your mod folder | What it does |
|---|---|
| `texts.lua` | Runs once at startup. For example, put `TEXT.not_enough_money = "Short on cash."` here. |
| `matchbox_126.lua` | Replaces an existing script by hexadecimal ID. Keep the original function parameters. |
| `reward_1000.lua` | Adds a script. Choose an unused ID from `3A8` through `7FFF`. Call it with `reward_1000()` or refer to its ID as `SCRIPT.reward_1000`. |

A trailing underscore followed by three or four hexadecimal digits makes a file a behavior script. It must return a function. Even `texts_add.lua` matches that rule because `add` is hexadecimal. Give each behavior a unique ID within your mod.

Use `assets/scripts/text/` to look up message, speech and keyword names. The files in `assets/scripts/api/` list callable services, arguments, flags, objects and scenes. For instance, `message` takes the window’s X, Y, width, height, style, text and duration in ticks. Use printable ASCII for in-game text, up to 255 characters. A small window may fit less.

Each running script is a coroutine. Use `wait(EXAMINE | TALK)` to offer actions, or `sleep(60)` to pause for about a second. Give loops a way to yield. In an actor script, `self` identifies the actor in the current scene. Use `actor_object(self)` to find its persistent object record. Store lasting changes in object flags or story state.

For a portrait conversation, see [the registration and reply script](tests/mods/conversation/contact_5000.lua) and [the Matchbox that calls it](tests/mods/conversation/matchbox_126.lua). Try them with `--mods=tests/mods/conversation` in place of the workshop mod option. The reply receives `self` and a topic. Topic `0xFF` is the greeting, `0xFE` is Talk, and Ask about passes a keyword ID. See [the scripting reference](src/extract/api/README.md) for more examples.

### Mod Showcase

![Jake stands under a flickering streetlight as a car passes in the rain, its headlights reflected on the wet road. Nightfall in widescreen with the CRT shader.](docs/nightfall.gif)

[Nightfall](examples/nightfall/nightfall.lua) ships as editable Lua and WGSL files in `examples/nightfall` beside the executable. Switch it on or off under **F1 → Enhancements → Nightfall** and close the menu to see the change without restarting the scene. The game remembers your choice. You can also set it in RecompLauncher.

To reload edits, return to play with Nightfall off, then enable it again. Keep a backup of edits because updates can replace these files. Installed scene and map effects take priority over Nightfall, including a separate copy in your mods folder.

Nightfall uses a 96-second day and a separate 41-second storm cycle. Ground darkens and collects reflections over nine seconds, then dries for 16 seconds after the rain stops. Individual impacts create expanding rings in a procedural normal map. The shader uses those normals to bend soft reflections of scenery, actors and streetlights. It is tested up to The Cage.

Lights use the [surface meshes](#surface-meshes) of their map: they light the ground and the walls that face them, and posts and benches cast shadows. People and the car do too, in the shape of their sprites. On the street outside the morgue, one of the game's own cars circles the square with the fountain, and its headlights work the same way.

[Scene effects](src/extract/api/README.md#scene-effects) combine Lua, a [WGSL shader](examples/nightfall/street.wgsl). They require GPU rendering and work with the F3 display shaders and widescreen.

The mod showcase is inspired by footage from [Shadowrun: After Dark](https://www.reddit.com/r/Shadowrun/comments/1yxu9or/shadow_run_after_dark_update/)

### Play custom music

Put a plain Lua file and its music in the same folder. This example replaces the music in both playable morgue scenes.

```lua
register_scene_music(SCENE.morgue_003, "jazz.spc")
register_scene_music(SCENE.morgue_012, "jazz.spc")
```

A running behavior can also call `play_music("alarm.ogg")` and `stop_music()`. Use a filename next to the behavior script. Recordings loop automatically. SPC files follow their own programs. See the [music API](src/extract/api/README.md#music) for supported formats and an example. For a sample track, copy [Night Transfer](tests/fixtures/jazz.spc) beside your Lua file. Run `python3 tests/fixtures/jazz.py` to rebuild this test fixture from its original score and synthesized instruments.

## Tile editor

Press **F8** while Jake can move. To copy a floor pattern, press **3**, right-drag a rectangle over the source, then left-click to stamp it. Press **Ctrl+S** and **F8** to see the result in play. Tile edits change the picture. Use the world editor to change where Jake can walk.

| Control | Action |
|---|---|
| 1 / 2 / 3, Tab | Edit the front layer, back layer or both. Tab isolates the active layer. |
| Right-drag, Alt + right-click | Sample a rectangle, then toggle individual source cells. Gaps leave the destination untouched. |
| Left-click or drag, WASD + Space | Paint with the mouse, or move the keyboard cursor with WASD and stamp with Space. |
| T | Open the tileset. Click a tile or use the arrows and Enter. |
| H / V, [ / ], P | Flip the brush horizontally or vertically, cycle its palette, or toggle priority. |
| Delete, R | Select the eraser, or restore the cell under the cursor to its base tile. |
| Arrows, wheel, Home, G | Pan, zoom, fit the map, toggle the grid. |
| Ctrl+Z / Ctrl+Y | Undo or redo a tile edit. |
| Ctrl+S, Esc or F8 | Save the patch, then return. At the unsaved-changes prompt, Enter saves and exits, Esc or C continues editing, and D discards. |

## World editor

Save any tile edits, then press **F4** in the tile editor. The gold cross marks the starting position. A **map** can have several **entrances**. Tile changes in `.patch` files apply to the map. A `.room` file stores objects, collision, triggers, exits and dialogue for one entrance. Both go in the selected patch folder.

| Control | Action |
|---|---|
| B, Left / Right, click | Browse pages of maps and open a thumbnail. Page Up / Page Down on the map cycles its entrances. |
| N / C, T | Create a blank map or clone the current one. IDs start at hex `200`. Save with Ctrl+S before pressing T to paint it. |
| 1 through 7, Tab | Choose Collision, Objects, Triggers, Exits, Dialogue, Shot cover or [Meshes](#surface-meshes). Tab isolates a layer. |
| Right-drag | Draw a box between opposite ground corners. On Objects, place a copy of the selection. |
| Left-click or drag, Shift + click | Select or move an entry, or move the starting position. Left / Right cycles entries. |
| Up / Down, Enter, Shift+Enter | Choose a field, replace its value or edit the existing value. Enter accepts and Esc cancels. |
| P | Search a supported field by name or ID. Choose a result with the arrows and Enter. |
| Delete, Ctrl+Z, Ctrl+R | Delete the selection, undo, or revert to the last saved room. |
| Ctrl+S, F5 | Save the room, then enter it with your current party. Playtesting affects the active game. |
| Esc, Shift+Esc | Back out. From the map, Shift+Esc discards unsaved room changes and leaves. |

Enter object, script and scene IDs in hexadecimal without a `0x` prefix. Coordinates, node numbers and costs are decimal. Copies of the same object share its persistent record.

### Run a script when Jake enters an area

1. Save this as `workshop/mods/reward_1000.lua` and restart with the workshop options.

   ```lua
   return function()
     earn(7)
     message(2, 20, 25, 4, 0x0800, "Found 7 nuyen.", 120)
   end
   ```

2. During play, press **F8**, then **F4**. Press **C** to clone the room and **Ctrl+S** to save the new entrance.
3. Press **3** for Triggers. Right-drag a small box on walkable ground away from the starting point.
4. Select **Script ID**, press **P**, search for `reward_1000` and press **Enter**. Set **Entry only** to `1`. Trigger and reply scripts must take zero arguments. If the script is missing, check its filename, parameters and the folder passed to `--mods`.
5. Press **Ctrl+S**, then **F5**. Walk into the box. Jake should receive 7 nuyen and a message. Leaving and returning pays again. Setting **Entry only** to `0` runs the script every tick inside the box and can exhaust the available tasks.

### Connect rooms and write dialogue

**Exits.** Save the destination first. On the source map, press **4**, right-drag across the doorway, press **L** and click the destination map. Pick an entrance if prompted. Save and repeat in reverse for a two-way route. For a clickable door, select an interactive object on layer **2** and press **L**. A Door ID overrides the nearby hand action, including scripted locks. Enter `-` to clear it.

**Dialogue.** Press **G**, then **N** to add a node. Enter a line and up to two replies. Use up to 100 printable ASCII characters for the line and 20 per reply. Blank replies stay hidden. Right-click a reply card to link it to a node, or set **Next node** to `0` to end. A positive **Nuyen cost** charges the player on selection. **Run script** can start a zero-argument script such as `1000`. Use `0` for no script.

Press **G** to return to the map. Draw a zone on layer **5** and set **Node** to the starting node, or select an object on layer **2** and set **Talk node**. An object can have a door link or a talk node. Assigning one replaces the other. Save and press **F5** to test both replies.

### Surface meshes

Meshes describe the floors and walls behind a map's picture, which [mods can use for light and shadow](src/extract/api/README.md#light-and-shadow-from-meshes). Press **7** in the world editor to see them over the map, and **M** to compare with the plain picture. For the same overlay in play, turn on **F2 → Cheats → Show surface meshes**. It takes the place of a mod's scene effect and needs GPU rendering.

| Color | Surface |
|---|---|
| Green | Floors, roofs and other tops |
| Blue / orange | Walls that face the lower right / lower left |
| Yellow | Upright cards that face the viewer |
| Turquoise | Sloping stair rails |
| Cyan, only in play | The card of a character or object, with a line where it stands |
| Pink checkers | A picture without a mesh |

Lines are 32 units apart on the ground and 16 upward. Maps start with meshes derived from the original scenery. These cover practically every picture on all 165 maps. Walls go on into the margins, and art outside a shape's boxes gets a mesh of its own, with cards for treetops and columns. Ten maps that needed corrections have a `.mesh` file in `patches`. Saving writes all of them to a `.mesh` file in the patch folder, which then replaces the derived ones on every entrance of that map.

Right-drag to add a box on the main floor, click a surface to select its mesh, and set the bounds in the panel. Bounds may be negative in the margins of the map. **Kind** is `0` for a box, `1` for a floor at **Max Z**, `2` for a card, `3` for a stair rail, `4` for a wire partition or railing, `5` for a potted plant, `6` for one solid part of a bench or `7` for a raised sidewalk. A partition follows its longer side, standing at **Min X** or **Min Y**, and plants face the viewer. These three kinds receive light only on the visible pixels of their own artwork. Wire, bars and leaves cast pixel-shaped shadows. Bench pieces cast solid shadows. Sidewalks take only pavement artwork, so that rounded corners stay as drawn. What stands on one is moved onto it for light and shadow, while its bounds stay at the height of the road. A rail rises along its longer horizontal axis toward the larger coordinate, with a short flat landing at **Max Z**. Boxes, rails and cards take upright art and floors take flat art, so pavement stays visible through a fence. Set **All art** to `1` if a mesh should take both.

## Where things are

| Folder in `src` | Contents |
|---|---|
| `extract` | Taking the assets out of the ROM, and turning its scripts into Lua |
| `assets` | Reading the extracted files, text, maps, tile patches, surface meshes and edited rooms |
| `state` | Everything the game remembers: actors, tasks, windows, party, story, objects, saved games |
| `scripts` | The Lua behavior scripts, the scheduler they run on and the services they call |
| `scene` | A place and the actors in it: loading, map, movement, collision, sight, animation, sprites |
| `play` | A tick of the game: input, camera, combat, pointer, effects, music |
| `interface` | Windows, text, menus, conversations, portraits |
| `story` | What surrounds the scenes: logos, title, travel films, the Matrix, the ending |
| `devices` | The game clock, display settings, row effects and the sound chip |
| `render` | Drawing a finished picture, on the graphics card or without it |
| `host` | The window, keys, mouse, controllers, sound output and debug menu |
| `editor` | The tile and world editors |

To follow the game from the start, read `Game::power_on` in `src/main.rs`, then `Game::engine` and `Game::tick` in `src/play/engine.rs`.

## How it works

**Scripts.** People, doors, items and spells are Lua coroutines in `assets/scripts`. A script calls a service, for example `message(...)`. The coroutine stops, `src/scripts/dispatch.rs` finds the Rust code, and the script goes on when the answer is there.

**Sound.** Music and effects are programs and samples for the original sound chip. The `super-sabicom` crate emulates that chip. The game sends it commands in `src/play/sound.rs`. Lua music uses a separate SPC or a streaming Symphonia decoder and mixes with game effects in `src/devices/music.rs`.

