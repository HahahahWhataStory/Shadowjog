-- Shared names for numbers. The extractor prints these where it recognizes one.

NONE = -1 -- no actor, no choice, no script

-- Events for wait(). Combine with "|". Those marked * are verbs the player can
-- choose from the action menu while the script is waiting for them.
TIMEOUT       = 0x0001 -- the ticks ran out
TALK          = 0x0002 -- *
ARRIVED       = 0x0004 -- a walk has finished
ANIMATION_END = 0x0008
PICKUP        = 0x0010 -- *
BUY           = 0x0020 -- *
GIVE          = 0x0040 -- *
EXAMINE       = 0x0080 -- *
USE           = 0x0100 -- *
OPEN          = 0x0200 -- *
CLOSE         = 0x0400 -- *
CAST_SPELL    = 0x0600 -- * the game shows OPEN and CLOSE together as "Cast spell"
KILLED        = 0x0800 -- health reached zero
TARGET        = 0x2000 -- *
MOVE_TO       = 0x4000 -- *

-- Controller buttons in game.buttons
BUTTON_B, BUTTON_Y, BUTTON_SELECT, BUTTON_START = 0x8000, 0x4000, 0x2000, 0x1000
BUTTON_UP, BUTTON_DOWN, BUTTON_LEFT, BUTTON_RIGHT = 0x0800, 0x0400, 0x0200, 0x0100
BUTTON_A, BUTTON_X, BUTTON_L, BUTTON_R = 0x0080, 0x0040, 0x0020, 0x0010
