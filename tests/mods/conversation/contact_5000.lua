-- Tests a conversation that a mod adds. The Matchbox (matchbox_126.lua) starts it.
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
