-- Names for flags, story variables and sounds, worked out from how the engine
-- and the scripts use them. The extractor prints these names. Numbers without a
-- name here still work: get_story(0x40), play_sound(self, 0x62, 255, 3).

-- Bits of get_actor_flags(), set_actor_flags(), add_actor_flags() and
-- keep_actor_flags(). object_flags() returns the ones an actor starts with.
ACTOR = {
  FIGHTING     = 0x0004, -- in the list of enemies, see begin_combat()
  BUMPED       = 0x0008, -- the last step was stopped by a wall
  SHOT_AT      = 0x0010, -- the player has fired at it
  FALLS        = 0x0020, -- gravity applies
  COLLIDES     = 0x0040, -- walls stop it
  HIDDEN       = 0x0080, -- not drawn
  SOLID        = 0x0100, -- blocks other actors
  PAUSED       = 0x0400,
  INVISIBLE    = 0x1000, -- enemies do not pick it as a target
  VULNERABLE   = 0x2000, -- shots do damage
  FEMALE       = 0x4000, -- "her" instead of "him"
  TARGETABLE   = 0x8000, -- a person or creature: can be aimed at
}

-- Variables of get_story() and friends. They are part of a saved game.
STORY = {
  phone_numbers        = 0x00, -- how many Jake has read
  calls_made           = 0x02, -- bit 0: Sassie has answered
  arena_wins           = 0x04,
  bed_scene            = 0x06, -- where Jake wakes up
  naga                 = 0x08, -- object number of the last one met
  invincible           = 0x0A, -- the dog food cheat
  decker               = 0x0C, -- object number of whoever holds the cyberdeck
  hacked_doors         = 0x0E, -- one bit for each sub-level door program
  jester_events        = 0x10, -- what the Jester Spirit is waiting for
  jester_aims          = 0x12, -- its bolts follow the party
  drake_fight          = 0x14, -- bits shared by Drake and the captured spirit
  cortex_bomb_removed  = 0x16,
  matchbox_step        = 0x18, -- progress of the matchbox secret
  matchbox_scene       = 0x1A, -- where it leads back to
  offered_object       = 0x1C, -- shown to a shopkeeper for sale
  offer_conversation   = 0x1E,
  elevator_1_floor     = 0x20,
  elevator_2_floor     = 0x22,
  elevator_1_up        = 0x24,
  elevator_2_up        = 0x26,
  bosses_beaten        = 0x28, -- gang leader, rat shaman
  enemies_here         = 0x2A, -- how many have appeared in this scene
  ending_step          = 0x2C, -- 0 in play, 1 to 13 while the ending runs. 12 is the credits
  rail_destination     = 0x2E, -- scene at the end of a mono rail ride
  rail_message         = 0x30, -- shown on the way, 0xFFFF for none
  dog_spirit_line      = 0x32,
}

-- Sounds, named after the places that play them.
SOUND = {
  punch          = 0x02,
  blade          = 0x06,
  armor_spell    = 0x08,
  explosion      = 0x0A,
  pistol         = 0x0C,
  hitman_shot    = 0x0E,
  body_falls     = 0x14,
  ghoul          = 0x16,
  fireball       = 0x1E,
  door_blocked   = 0x20,
  door_opens     = 0x2C,
  door_closes    = 0x2E,
  gate           = 0x30,
  dog_spirit     = 0x32,
  spell          = 0x36,
  pickup_jingle  = 0x38,
  dog            = 0x3A,
  auto_door_2    = 0x3C,
  auto_door      = 0x3E,
  heavy_gun      = 0x40,
  automatic_gun  = 0x42,
  mono_rail      = 0x46,
  dial_1         = 0x48,
  dial_2         = 0x4E,
  dial_3         = 0x50,
  dial_4         = 0x52,
}
