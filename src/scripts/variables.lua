-- Variables of the engine that scripts read and write directly as game.<name>.
-- A new one also needs a line in Variable::named (lua.rs).
--
-- game.name = variable("byte" | "signed byte" | "word")

game.buttons            = variable("word") -- held controller buttons
game.player             = variable("byte") -- the player's actor
game.elapsed            = variable("word") -- counts scripted steps in one scene
game.helicopter_turn    = variable("word")
game.aiming_weapon      = variable("word")
game.aiming_spell       = variable("word")
game.player_hit_ticks   = variable("word") -- blinking after a hit
game.target             = variable("byte") -- actor aimed at
game.weapon_pose        = variable("byte")
game.party_is_away      = variable("word") -- only the leader counts
game.unknown_1D8B       = variable("byte")
game.unknown_1D8C       = variable("byte")
game.unknown_1D8D       = variable("byte")
game.unknown_1D8E       = variable("byte")
game.unknown_1D8E_signed = variable("signed byte")
game.matrix_nodes_high  = variable("byte") -- result of the last matrix run
game.matrix_nodes       = variable("byte")
game.menu_actor         = variable("byte") -- whose character menu is open
game.menu_member        = variable("word") -- the same as a roster index
game.unknown_1FEC       = variable("word")
game.last_target        = variable("signed byte")
game.music_setting      = variable("word")
game.leave_engine       = variable("word")
game.screen_effect      = variable("word") -- low bits tint, 0x8000 ends it
game.scene              = variable("word")
game.party_last         = variable("byte") -- 2 * party size - 2

-- Jake's attributes, skills and spells
game.magic              = variable("byte")
game.charisma           = variable("byte")
game.computer           = variable("byte")
game.leadership         = variable("byte")
game.negotiation        = variable("byte")
game.powerball          = variable("byte")
game.heal               = variable("byte")
game.invisibility       = variable("byte")
game.armor_spell        = variable("byte")
game.summon_spirit      = variable("byte")
game.freeze             = variable("byte")
game.spell_script       = variable("word")
game.has_sunglasses     = variable("signed byte") -- changes the portrait
game.has_dermal_armor   = variable("byte")
game.has_wired_reflexes = variable("signed byte")
game.weapon             = variable("word") -- object the player wields
