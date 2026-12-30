-- Engine variables that scripts read or write directly: game.<name>
--
-- name = memory(address, "byte" | "signed byte" | "word")
--
-- Anything else in work RAM can be reached with peek(address), peek16(address),
-- poke(address, value) and poke16(address, value).

game.buttons            = memory(0x01E6, "word") -- held controller buttons
game.player             = memory(0x0CDE, "byte") -- the player's actor
game.elapsed            = memory(0x1D25, "word") -- counts scripted steps in one scene
game.helicopter_turn    = memory(0x1D53, "word")
game.aiming_weapon      = memory(0x1D79, "word")
game.aiming_spell       = memory(0x1D7B, "word")
game.player_hit_ticks   = memory(0x1D81, "word") -- blinking after a hit
game.target             = memory(0x1D83, "byte") -- actor aimed at
game.weapon_pose        = memory(0x1D85, "byte")
game.party_is_away      = memory(0x1D87, "word") -- only the leader counts
game.unknown_1D8B       = memory(0x1D8B, "byte")
game.unknown_1D8C       = memory(0x1D8C, "byte")
game.unknown_1D8D       = memory(0x1D8D, "byte")
game.unknown_1D8E       = memory(0x1D8E, "byte")
game.unknown_1D8E_signed = memory(0x1D8E, "signed byte")
game.matrix_nodes_high  = memory(0x1DAD, "byte") -- result of the last matrix run
game.matrix_nodes       = memory(0x1DAE, "byte")
game.menu_actor         = memory(0x1F78, "byte") -- whose character menu is open
game.menu_member        = memory(0x1F7C, "word") -- the same as a roster index
game.unknown_1FEC       = memory(0x1FEC, "word")
game.last_target        = memory(0x1FEE, "signed byte")
game.music_setting      = memory(0x1FF2, "word")
game.leave_engine       = memory(0x1FF4, "word")
game.screen_effect      = memory(0x1FF8, "word") -- low bits tint, 0x8000 ends it
game.scene              = memory(0x2DE2, "word")
game.party_last         = memory(0x2DE6, "byte") -- 2 * party size - 2

-- Jake's attributes, skills and spells
game.magic              = memory(0x3BFC, "byte")
game.charisma           = memory(0x3BFF, "byte")
game.computer           = memory(0x3C04, "byte")
game.leadership         = memory(0x3C05, "byte")
game.negotiation        = memory(0x3C06, "byte")
game.powerball          = memory(0x3C07, "byte")
game.heal               = memory(0x3C08, "byte")
game.invisibility       = memory(0x3C09, "byte")
game.armor_spell        = memory(0x3C0A, "byte")
game.summon_spirit      = memory(0x3C0B, "byte")
game.freeze             = memory(0x3C0C, "byte")
game.spell_script       = memory(0x3C13, "word")
game.has_sunglasses     = memory(0x3C17, "signed byte") -- changes the portrait
game.has_dermal_armor   = memory(0x3C18, "byte")
game.has_wired_reflexes = memory(0x3C19, "signed byte")
game.weapon             = memory(0x3C31, "word") -- object the player wields
