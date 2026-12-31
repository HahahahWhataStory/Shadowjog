# Behavior scripts and texts

Everything people, doors, computers and spells do in the game is in these Lua files, and so is every line they say. The game writes this folder when it extracts your ROM and overwrites it each time, so put your changes in a `mods` folder where you start the game, or name another one with `--mods=DIR`.

| Folder | Contents |
|---|---|
| `objects` | People, enemies, items, doors, machines |
| `conversations` | What happens on a topic of conversation, such as hiring or paying |
| `triggers` | Scripts that run on walking into an area |
| `spells`, `effects` | Spells, projectiles, bodies, dropped nuyen |
| `shared` | Routines called by other scripts |
| `unused` | Scripts that nothing in the original seems to run |
| `text` | Messages, speech, keywords and names |
| `api` | Everything a script can call or name, with explanations |

## Changing texts

Put any `.lua` file in `mods`, for example `mods/texts.lua`:

```lua
TEXT.not_enough_money = "You are broke, chummer."
KEYWORD.shadowland = "Shadowland BBS"
TYPE.a_waitress = "Barkeep"
SPEECH.happy_customer_greeting = "Evening, |Hiring some muscle?"

TEXT.my_own_message = "This line is new."
```

A changed text changes wherever it appears. The names are in `text`. Texts can have up to 255 plain ASCII characters and wrap by themselves, but a longer one may not fit its window. In speech, `|` marks a keyword. You can add messages and conversations. Use existing keywords and actor types.

## Scene effects

Use a plain Lua file to select a WGSL shader per scene. A shader can draw custom graphics, tint the map, light moving actors and animate weather. The GPU runs it once per native pixel before the F3 shader. Software rendering skips the visual pass. Use `register_map_effect(map, options)` to cover all entrances to a map. Find the hexadecimal map number in `assets/levels/scenes.csv`. For example, `register_map_effect(0x08, {shader = "rain.wgsl"})` covers the entrances that use map 08. A scene registration takes precedence over a map registration. For repeated registrations of the same kind and ID, the last one wins.

For a pool of light that follows the player, put this in `mods/lighting.lua` and the shader below in `mods/lamp.wgsl`.

```lua
register_scene_effect(SCENE.morgue_003, {
    shader = "lamp.wgsl",
    update = function(view)
        local hour = (18 + view.seconds / 60) % 24
        local sun = math.max(0, math.cos((hour - 12) * math.pi / 12))
        local actor = view.player
        if not actor then return {{0, 0, 0, sun}} end
        return {{actor.x, actor.y, 1, sun}}
    end
})
```

```wgsl
fn shade(p: vec2i, world: vec2f, color: vec3f) -> vec3f {
    let light = game.params[0];
    let d = length((world - light.xy) * vec2f(1.0, 1.8));
    let pool = light.z * (1.0 - smoothstep(5.0, 40.0, d));
    let ambient = mix(vec3f(0.35, 0.43, 0.70), vec3f(1.0), light.w);
    return color * (ambient + vec3f(0.9, 0.65, 0.4) * pool);
}
```

### Lua inputs

The optional `update(view)` runs during game frame updates, including in software mode. Return a dense list of up to 64 rows of four finite numbers each. Row 1 becomes `game.params[0]`. Unused rows are zero. Keep the callback short and use the snapshot below. Yielding, calling a waiting behavior, exceeding 200,000 Lua instructions or returning invalid values disables that registration until reload.

| Lua field | Meaning |
|---|---|
| `view.frame`, `view.seconds` | Frames and seconds since console start, including the title. Continues across scenes, freezes when emulation stops and resets on console restart. The clock is independent of save slots. |
| `view.scene`, `view.map` | Scene ID and shared map ID |
| `view.camera_x`, `view.camera_y` | Scroll of the central 256-pixel view in map pixels |
| `view.actors` | Array of active actors with a sprite frame and no hidden flag, including offscreen actors |
| `view.player` | Player entry if present, otherwise `nil` |

Each actor has `id` (slot), `object`, `kind`, `facing`, projected map coordinates `x` and `y`, and its position `world_x`, `world_y` and `world_z` in the space of the [meshes](#light-and-shadow-from-meshes). For headlights, select the car by object or kind, pass its position and direction in a row, and use the distance along and across that direction to shape a cone. Lua can also animate fixed stage lights with `math.sin(view.seconds)`.

### Shader inputs

Define `shade` as above. The engine supplies the fragment entry point, protects layer 3 windows and text, skips fully covered maps and limits output to the display brightness. Return RGB in screen space.

| WGSL name | Meaning |
|---|---|
| `p`, `world` | Native screen pixel and projected map pixel. The engine subtracts the widescreen margin and accounts for the first visible scanline. |
| `game.camera`, `game.margin`, `game.scene_id` | Scroll, side width and scene number as floats |
| `frame.time`, `frame.number`, `SIZE` | Game seconds, frame number and native image size |
| `info_at(p)` | Layer, depth, palette index and brightness. Check `.x == SPRITE` to skip reflections on actors. |
| `scene_at(p)`, `textureLoad(background, p, 0).rgb` | Original color with and without sprites |
| `map_tile(world, layer)` | Top source tile ID of the 8×8 cell in map layer 1 or 2, ignoring flips and palette. Returns zero for other layers and out-of-bounds cells. |
| `map_pixel_tile(world, layer)` | Source tile ID of the graphic that drew this pixel, after all flips. Returns zero where the layer is transparent. |
| `map_pixel_source(world, layer)` | The same ID with its orientation on screen: bit 14 is set if mirrored horizontally, bit 15 if vertically |
| `world_layer(p)` | Map layer, `SPRITE` or `BACKDROP` at integer screen coordinates in a separate image of the map and actors |
| `world_color(vec2f(p))` | Bilinear RGB sample of that image before display lighting. Integer positions are pixel centers. |
| `art` | Optional PNG texture or pictures of an actor, or a transparent pixel by default |

For reflections, sample `world_color` and `world_layer` with screen coordinates. Both include 112 extra rows above the screen, down to `p.y == -112`. The renderer draws map cells and actor parts into this image without the health bar, pointer, windows or menus. Apply the desired lighting in your shader. The horizontal range matches the current screen width.

For surface effects, use `map_pixel_tile(world, info_at(p).x)` to identify the graphic at a pixel. For instance, source tile `0x171fu` is asphalt. A cell can combine several graphics, and ground shows through the transparent parts of a wall or kerb. `map_tile` describes the whole cell by its top graphic instead. The editor displays combined tile numbers, which can differ between maps.

### Light and shadow from meshes

Set `meshes = true` in the options to read the surface meshes of the map. The world editor shows and edits them on layer 7. World `x` goes to the upper left of the screen, `y` to the upper right and `z` up. The viewer looks along `(1, 1, -1)`, so the nearer of two points on a pixel has the smaller `x + y`.

| WGSL name | Meaning |
|---|---|
| `map_surface(world)` | `Surface` with `face`, `normal` and `position` of a map pixel. Faces are 0 empty, 1 no mesh, 2 top, 3 wall toward smaller `x`, 4 wall toward smaller `y`, 5 card, fence or plant and 6 sloping stair rail. |
| `mesh_blocks(origin, to)` | Whether scenery blocks a light ray between two points. Wire partitions, railings and plants use the visible pixels of their artwork. |
| `actor_blocks(origin, to, stands, mask)` | Whether the drawn pixels of an actor are between two points. `stands` is its world position and `mask` its number from Lua. |
| `actor_mask(mask, offset)` | Whether an actor is drawn at a pixel offset, an integer vector, from where it stands |
| `actor_lowest(mask)` | The lowest row in which it is drawn, from where it stands, for mirroring it on the ground |
| `world_point(world, z)`, `world_pixel(point)` | The point at a height that a map pixel shows, and the map pixel of a point |

`map_surface` describes the map, also behind actors. Pass their positions from Lua to light or shade them.

Every actor in `view.actors` also has a `mask`, the number of its outline in the current frame, and `lowest`, the signed pixel offset of its last drawn row from its anchor (the same as `actor_lowest(mask)`). Pass `{actor.world_x, actor.world_y, actor.world_z, actor.mask}` in a row and give it to `actor_blocks`, which treats the picture as an upright stencil turned to the light. Find the actor that a pixel belongs to with `actor_mask(mask, vec2i(floor(world) - floor(world_pixel(stands))))`, and leave that one out when it is lit, so it does not shade itself.

Without the option every face is 0 and nothing blocks. Call `mesh_blocks` only for pixels within reach of a light, as it goes through all meshes.

Add `texture = "lights.png"` beside `shader` for an RGBA atlas, noise tile or map mask up to 2048 × 2048. For example, sample a map overlay with `let decal = textureLoad(art, vec2i(world), 0);` and blend with `mix(color, decal.rgb, decal.a)`. Both filenames must refer to regular files beside the Lua script. Press F5 during play to reload and restart the scene. Shader compilation errors appear in the console and leave the underlying picture visible. For a headless GPU capture, pass `--shader=sharp`.

To draw one of the game's own actors, set `sprites` to its kind in place of `texture`. The number is the `kind` of an actor in `view.actors`. Kinds 121, 126, 129 and 130 are the same car in different paint. `art` then has eight cells of 128 × 128 pixels in a row, one for each `facing`, with the first frame of the actor's first pose. The actor stands at (64, 96) in its cell. For example, `textureLoad(art, vec2i(world - foot) + vec2i(64 + 128 * facing, 96), 0)` draws it at the map pixel `foot`. Skip pixels outside the cell.

## Music

Place a music file beside the Lua file that uses it. Pass just the filename, without folders. Supported formats are SPC v0.30, PCM WAV, MP3, Ogg Vorbis and FLAC. Use mono or stereo recordings. Recordings repeat until replaced or stopped. SPC playback follows the program inside the file, including its loop points.

Call `register_scene_music(scene, filename)` at the top level of a plain Lua file such as `mods/music.lua`. Use `register_map_effect(map, options)` to cover all entrances to a map. Find the hexadecimal map number in `assets/levels/scenes.csv`. For example, `register_map_effect(0x08, {shader = "rain.wgsl"})` covers the entrances that use map 08. A scene registration takes precedence over a map registration. For repeated registrations of the same kind and ID, the last one wins. The track starts on entry and ends when leaving that scene. Press F5 during play to reload registrations and restart the scene.

```lua
register_scene_music(SCENE.morgue_003, "jazz.spc")
register_scene_music(SCENE.morgue_012, "jazz.spc")
```

Inside a running behavior, `play_music(filename)` replaces the current music immediately. `stop_music()` silences the music and leaves sound effects alone. For example, an area trigger can run this behavior with `warning.wav` and `quiet.flac` next to it.

```lua
return function()
  play_music("warning.wav")
  sleep(180)
  play_music("quiet.flac")
  sleep(600)
  stop_music()
end
```

The music setting, stereo setting and character menu volume apply to file playback. A conversation or fight with its own music temporarily pauses the file and resumes it when the game restores the previous track.

## Adding a portrait conversation

In a mod file such as `contact_5000.lua`, register a name, an existing conversation for its portrait and music, and the new reply script. The reply runs once for the greeting, then once for each Talk or Ask about selection. Use `say` for the text and `learn_keyword` to add topics. Finish each reply before returning control to the menu.

```lua
register_conversation("contact", CONVERSATION.shady_character_48, SCRIPT.contact_5000)
return function(self, topic)
  if topic == 0xFF then
    say("Back again?")
  elseif topic == 0xFE then
    learn_keyword(KEYWORD.datajack)
    say("How is your |datajack?")
  elseif topic == KEYWORD.datajack then
    say("Find a street doc.")
  else
    say("Ask someone else.")
  end
end
```

In the actor script, call `converse(self, CONVERSATION.contact)` after `wait(TALK)`. Read saved flags inside the reply to change the conversation as the game progresses.

## Changing scripts

Copy a script to `mods`, in any subfolder, and edit the copy. The hexadecimal number that ends the file name decides which script it replaces. The rest of the name is yours. This makes the matchbox talk (`mods/matchbox_126.lua`):

```lua
return function(self)
  if choose_verb(EXAMINE | USE) == USE then
    message(2, 20, 25, 4, 0x0800, "It is damp. No fire today.", 240)
  else
    message(2, 20, 25, 4, 0x0800, TEXT.my_own_message, 240)
  end
  remove(self)
end
```

A new script needs an unused number from `3a8` to `7fff`, such as `mods/firework_1000.lua`. Call it as `firework_1000(...)`, or start it on its own with `spawn(TYPE.nuyen, x, y, z, SCRIPT.firework_1000)`. A file whose name does not end in `_` and three or four hexadecimal digits runs once at startup (so avoid names like `texts_add.lua`). Use it for texts and for functions shared by your scripts.

If a script fails, the game stops and prints the file and line.

## Writing scripts

- **A script is a coroutine.** It keeps running until it calls `wait`, `sleep`, another script or something that asks the player. Loops need one of these. 60 ticks are one second.
- **Actors and objects.** An actor is something in the current scene. An object (`OBJ.…`) is its permanent record, whether or not it is in the scene. `actor_object(self)` leads from one to the other.
- **Waiting is offering.** `wait(EXAMINE | PICKUP)` lets the player choose these actions and returns the one chosen.
- **State.** Use `get_state` and `add_state` for the eight bits saved with each object, and `STORY.…` with `get_story` for the variables of the plot. Local variables are lost on leaving the scene.
- **Names.** `TEXT`, `KEYWORD`, `SPEECH`, `CONVERSATION`, `TYPE`, `MEMBER`, `OBJ`, `SCENE`, `SCRIPT`, `ACTOR`, `STORY` and `SOUND` hold numbers. You can always write the number instead. A misspelled name is an error.
- **Numbers.** The original calculates with 16 bits. `u8`, `s8`, `u16` and `s16` in the original scripts keep results the same as there. You seldom need them in new ones.
- **Packed parameters.** Some fighters take two bytes in one number. `marks = 0x0203` means marks 2 and 3, which are points of the scene.
- **Limits.** A script takes up to eight parameters. The game runs up to 48 scripts at once. `io` and `os` are not available.

The names of scenes, story variables, flags and sounds are educated guesses. The originals were lost when the game was compiled.
