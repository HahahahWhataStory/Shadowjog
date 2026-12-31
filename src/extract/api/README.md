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

## Music

Place a music file beside the Lua file that uses it. Pass just the filename, without folders. Supported formats are SPC v0.30, PCM WAV, MP3, Ogg Vorbis and FLAC. Use mono or stereo recordings. Recordings repeat until replaced or stopped. SPC playback follows the program inside the file, including its loop points.

Call `register_scene_music(scene, filename)` at the top level of a plain Lua file such as `mods/morgue/music.lua`. The last registration for a scene wins. The track starts on entry and ends when leaving that scene. Press F5 during play to reload registrations and restart the scene.

```lua
register_scene_music(SCENE.morgue_003, "cold_storage.spc")
register_scene_music(SCENE.morgue_012, "cold_storage.spc")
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
