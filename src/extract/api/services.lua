-- The engine's services: everything a script can ask the game to do.
--
-- name = service(id, "arguments", "result")
--
-- Both the game and its extractor read this file. Arguments are 16-bit words.
-- "name:kind" tells the lifter how to print a constant. Results of kind
--   actor, object are -1 (NONE) when there is none,
--   bool          are true or false,
--   byte          are 0..255 and everything else 0..65535. "owner" is an object
--                 number too, with 0xFFFF for nobody.
-- A "?" after the result marks a service that only reads state.
--
-- Actors are handles (even numbers) of things in the current scene. Objects
-- (OBJ.*) are permanent records, whether or not they are in the scene.
-- Positions are in pixels unless noted. Facing runs clockwise from 0 to 7.

---------------------------------------------------------------- time and events
-- Suspend until one of the events (see api/constants.lua) happens and return
-- those that did. Ticks only matter together with TIMEOUT. Listening for a verb
-- such as EXAMINE is also what offers it in the player's action menu.
wait = service(0x9E, "events:events, ticks", "events")
wait_for_button = service(0xA2)
random = service(0x63, "", "word")
random_below = service(0x3E, "limit", "word")          -- 0 .. limit-1
arithmetic_half = service(0xB3, "value", "word?")      -- signed value / 2

------------------------------------------------------------------ scene and story
go_to_scene = service(0x56, "scene:scene")
travel_to_scene = service(0x54, "film, option, scene:scene") -- play a short film first
enter_matrix = service(0x7D, "option, scene:scene, x, y, decker:object")
scene_entrance = service(0x7E, "", "word?")            -- layout offset of this scene
scene_layout = service(0x17, "scene:scene", "word?")
get_story = service(0x57, "variable:story", "word?")     -- story variables are saved
set_story = service(0x12, "variable:story, value")
set_story_bits = service(0x9A, "variable:story, bits:hex")
keep_story_bits = service(0x03, "variable:story, mask:mask")
story_phase = service(0xD4, "", "byte?")               -- selects which objects appear
advance_story_phase = service(0xDA, "phase")
start_countdown = service(0xC8)                        -- shown on screen, blocks saving
stop_countdown = service(0x2A)
countdown_unexpired = service(0xC3, "", "bool?")
return_to_title = service(0xD9)
finish_ending = service(0x11)                          -- to the title screen

------------------------------------------------------------------ actors: lifetime
spawn = service(0xA8, "type:type, x, y, z, script:script", "actor")
remove = service(0xB8, "actor:actor")
hide = service(0xAE, "actor:actor")                    -- releases its sprites
claim_task = service(0x76, "actor:actor")              -- this script now runs the actor
detach_task = service(0x5B, "actor:actor")             -- the actor no longer gets events
pause_actor = service(0x64, "actor:actor")
resume_actor = service(0x9D, "actor:actor")

------------------------------------------------------------------ actors: looks
set_pose = service(0xD1, "actor:actor, animation, facing")
set_animation = service(0xD0, "actor:actor, animation")
animation_done = service(0x6E, "actor:actor", "word?")
set_facing = service(0x6A, "actor:actor, facing")
get_facing = service(0x5D, "actor:actor", "byte?")
face_actor = service(0x1B, "actor:actor, target:actor")
face_player = service(0x6C, "actor:actor")
direction_to_player = service(0x29, "actor:actor", "byte?")
set_layer = service(0xB2, "actor:actor, layer:hex")
get_layer = service(0xA3, "actor:actor", "word?")
reset_layer = service(0x49, "actor:actor")

------------------------------------------------------------------ actors: position
actor_x = service(0x4F, "actor:actor", "coord?")
actor_y = service(0x50, "actor:actor", "coord?")
actor_z = service(0x51, "actor:actor", "coord?")
set_position = service(0x82, "actor:actor, x4, y4, z4") -- in quarter pixels
raise = service(0x9B, "actor:actor, height:signed")
place_at_mark = service(0xB5, "actor:actor, mark")     -- marks are points in the scene
place_on_trail = service(0x0B, "actor:actor")          -- party member behind the leader
place_in_party = service(0x1A, "actor:actor")
velocity_x = service(0x44, "actor:actor", "word?")
velocity_y = service(0x46, "actor:actor", "word?")
velocity_z = service(0x47, "actor:actor", "word?")
set_velocity = service(0x79, "actor:actor, dx:signed, dy:signed, dz:signed")
halt = service(0x4D, "actor:actor")
distance = service(0x91, "actor:actor, target:actor", "word?")
distance_to_player = service(0x0A, "actor:actor", "word?")
hits_wall = service(0xB1, "actor:actor, animation", "bool")

-- Walking raises ARRIVED. The plain forms move along one axis at a time, the
-- "direct" forms in eight directions.
walk_to = service(0x2F, "actor:actor, x, y")
walk_direct_to = service(0xB9, "actor:actor, x, y")
walk_to_mark = service(0x80, "actor:actor, mark")
walk_direct_to_mark = service(0x1D, "actor:actor, mark")
walk_to_actor = service(0x25, "actor:actor, target:actor")
walk_direct_to_actor = service(0xB0, "actor:actor, target:actor")
walk_to_player = service(0x21, "actor:actor")
walk_direct_to_player = service(0xAD, "actor:actor")
walk_to_chosen_point = service(0xA7, "actor:actor")    -- the player picks it
stop_walking = service(0x3B, "actor:actor")

-- Projectiles: set the velocity towards a target and return the flight time.
aim_at = service(0x73, "actor:actor, target:actor", "word")
lob_at = service(0x62, "actor:actor, target:actor", "word")
lob_at_mark = service(0xD8, "actor:actor, mark", "word")

------------------------------------------------------------------ actors: state
get_actor_flags = service(0x92, "actor:actor", "flags?")
set_actor_flags = service(0x3F, "actor:actor, flags:flags")
add_actor_flags = service(0xCE, "actor:actor, flags:flags")
keep_actor_flags = service(0x2C, "actor:actor, mask:flagmask")
get_armor = service(0x22, "actor:actor", "word?")
set_armor = service(0x24, "actor:actor, armor")
raise_armor = service(0x14, "actor:actor, amount:signed")
lower_armor = service(0x30, "actor:actor, amount:signed")
set_conversation = service(0xB4, "actor:actor, conversation:conversation")
actor_object = service(0xCB, "actor:actor", "object?")

-- The saved record behind an actor: flags, a count (health or quantity), owner.
get_state = service(0x02, "actor:actor", "byte?")
set_state = service(0x95, "actor:actor, value:hex")
add_state = service(0x33, "actor:actor, bits:hex")
keep_state = service(0x7A, "actor:actor, mask:mask")
get_health = service(0x08, "actor:actor", "byte?")
set_health = service(0x9F, "actor:actor, value")
heal = service(0x27, "actor:actor, amount:signed")
restore_magic = service(0xCA, "actor:actor, amount:signed")
give_to_player = service(0x6F, "actor:actor")
discard = service(0xC4, "actor:actor")
is_owned = service(0xC5, "actor:actor", "bool?")
give_to = service(0x75, "actor:actor, owner:object")

------------------------------------------------------------------ objects
get_object_state = service(0xBA, "object:object", "byte?")
set_object_state = service(0x60, "object:object, value:hex")
add_object_state = service(0x0D, "object:object, bits:hex")
keep_object_state = service(0x4B, "object:object, mask:mask")
object_count = service(0xC6, "object:object", "byte?")
add_object_count = service(0x26, "object:object, amount")
use_up = service(0x2B, "actor:actor", "bool")          -- true when none is left
object_owner = service(0xCC, "object:object", "owner?")
set_object_owner = service(0x74, "object:object, owner:object")
give_object_to = service(0xBB, "object:object, owner:object")
is_owner = service(0x42, "owner:object, object:object", "bool?")
object_flags = service(0x5C, "object:object", "flags?")
object_type = service(0x1F, "object:object", "type?")

------------------------------------------------------------------ combat
begin_combat = service(0xAB, "actor:actor")            -- join the list of enemies
end_combat = service(0xBF, "actor:actor")              -- leave it. The last one ends the fight
next_enemy = service(0x48, "after:actor", "actor?")    -- start with NONE
is_enemy = service(0x5F, "actor:actor", "bool?")
enemies_in_sight = service(0x59, "", "bool?")
can_shoot_enemy = service(0x69, "actor:actor, target:actor", "bool")
pick_party_target = service(0x07, "actor:actor", "actor")
pick_enemy_target = service(0x4E, "actor:actor", "actor")
nearest_party_target = service(0x85, "actor:actor", "actor")
shoot = service(0x10, "actor:actor, target:actor, damage, skill, power, accuracy:signed", "word")
player_shoot = service(0x58, "", "word")
member_shoot = service(0x5A, "actor:actor, target:actor", "word")
explode = service(0x7C, "actor:actor, damage", "word")

------------------------------------------------------------------ player and party
player_actor = service(0x28, "", "actor?")
leader_actor = service(0x84, "", "actor?")
debug_break = service(0x00, "value")
reset_player_controls = service(0x87)
player_controls = service(0xCF, "", "word")            -- one tick of player input
aim_weapon = service(0xB7, "", "word")
aim_spell = service(0x6B, "", "word")
cast_player_spell = service(0x93)
choose_and_cast = service(0x01, "actor:actor", "word")
join_party = service(0x78, "type:type, x, y, z, facing, object:object, fights")
leave_party = service(0x83, "actor:actor")
fights_left = service(0xD5, "actor:actor", "word?")
wear_armor = service(0x34, "actor:actor, armor")
wield_weapon = service(0x23, "actor:actor, kind, skill, accuracy:signed")
spend_magic = service(0xAA, "points", "bool")
add_magic = service(0x8B, "points:signed")
pay = service(0xBE, "nuyen", "bool")                   -- false if too poor
earn = service(0x98, "nuyen")
restore_party = service(0x20)                          -- full health and magic for everyone
get_strength = service(0x0F, "actor:actor", "byte?")
add_karma = service(0x7B, "eighths")

------------------------------------------------------------------ choosing with the cursor
choose_verb = service(0x13, "verbs:events", "events")
pick_target = service(0xBC, "", "actor")
pick_target_any = service(0xA5, "unused", "actor")
pick_nearby = service(0x8E, "", "actor")
pick_nearby_quietly = service(0xC0, "", "actor")
pick_nearby_object = service(0xD7, "", "object")

------------------------------------------------------------------ windows and talk
message = service(0xC7, "x, y, width, height, style:hex, text:message, ticks")
close_messages = service(0xA6)
confirm = service(0x72, "x, y", "bool")
say = service(0x99, "text:message")                    -- replace the conversation text
say_more = service(0xD6, "text:message")
converse = service(0x94, "actor:actor, conversation:conversation")
close_menus = service(0x7F)
redraw_screen = service(0x45)
scene_arrival = service(0xC1, "", "word")               -- nonzero until redraw_screen
character_menu = service(0xAF, "actor:actor")
save_menu = service(0x3C)
learn_keyword = service(0x71, "keyword:keyword")
forget_keyword = service(0x8F, "keyword:keyword", "bool")
knows_keyword = service(0x97, "keyword:keyword", "bool?")
add_phone_number = service(0x6D, "number:message")
choose_phone_number = service(0x89, "", "word")

------------------------------------------------------------------ sound and screen
-- Sound seems to come from the actor, or from everywhere with NONE.
play_sound = service(0x4C, "source:actor, sound:sound, volume, priority")
set_sound_level = service(0x52, "source:actor, volume")
fade_screen = service(0x55, "steps")

------------------------------------------------------------------ set pieces
-- Groups of spirits, serpents and helicopter parts moved together.
helicopter_start = service(0xAC, "actor:actor")
helicopter_reset = service(0x18)
helicopter_move = service(0x8C, "actor:actor")
helicopter_sway = service(0x5E, "actor:actor")
helicopter_sway_opposite = service(0x65, "actor:actor")
serpent_start = service(0x77, "actor:actor")
serpent_move = service(0x1E, "unused")
serpent_aim_turn = service(0xA1, "angle:hex")
serpent_aim_pitch = service(0xBD, "angle:hex")
serpent_aim_speed = service(0x05, "angle:hex")
serpent_aim_climb = service(0x16, "angle:hex")
swarm_start = service(0x09, "actor:actor")
swarm_move = service(0xA9, "retarget, mark, unused, unused2")
orbit_1 = service(0x31, "actor:actor")
orbit_2 = service(0x32, "actor:actor")
orbit_3 = service(0x35, "actor:actor")
orbit_4 = service(0x36, "actor:actor")
orbit_5 = service(0x37, "actor:actor")
orbit_6 = service(0x38, "actor:actor")
orbit_7 = service(0x39, "actor:actor")
orbit_8 = service(0x3A, "actor:actor")

------------------------------------------------------------------ never used by the original scripts
own_character_menu = service(0x1C)
get_record_byte = service(0x06, "actor:actor", "byte?")
set_record_byte = service(0x9C, "actor:actor, value:hex")
get_object_record_byte = service(0xC2, "object:object", "byte?")
set_object_record_byte = service(0x66, "object:object, value:hex")
set_object_count = service(0x68, "object:object, count")
get_owner = service(0x0C, "actor:actor", "word?")
clear_owner = service(0x70, "actor:actor")
type_property = service(0x40, "actor:actor", "word?")
object_type_property = service(0x19, "object:object", "word?")
get_body = service(0x41, "actor:actor", "byte?")
get_magic = service(0x90, "actor:actor", "byte?")
get_charisma = service(0xD3, "actor:actor", "byte?")
is_armed = service(0xCD, "", "bool?")
lose_money = service(0xB6, "nuyen")
lose_karma = service(0xA0, "eighths")
walk_direct_to_chosen_point = service(0x43, "actor:actor")
show_cursor = service(0x4A, "", "word")
show_weapon_cursor = service(0x67, "", "word")
show_spell_cursor = service(0x2E, "", "word")
hide_cursor = service(0xA4, "", "word")
pick_nearby_actor = service(0xC9, "", "actor")
cursor_x = service(0x88, "", "word?")
cursor_y = service(0x8A, "", "word?")
buttons_pressed = service(0x61, "", "word?")
buttons_held = service(0xD2, "", "word?")
open_window = service(0x3D, "x, y, width, height, style:hex", "word")
close_window = service(0x96, "window")
clear_window = service(0x86, "window, unused")
set_window_margins = service(0x0E, "window, left, right")
set_window_style = service(0x53, "window, style:hex")
print_number = service(0x15, "window, number")
print_long_number = service(0x04, "window, low, high")
enable_layers = service(0x2D, "layers:hex")
pulse_backdrop = service(0x81)
close_inventory = service(0x8D)
