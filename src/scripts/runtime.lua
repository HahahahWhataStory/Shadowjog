-- Loaded before scripts/api. A script is a coroutine. Whatever it wants from the
-- engine is yielded to src/lua.rs, which resumes it with the answer.
local type, select, error = type, select, error
local suspend = coroutine.yield
local function answer(value, problem)
  if problem then error(problem, 3) end
  return value
end
local function yield(...) return answer(suspend(...)) end
local SERVICE, CHILD, READ8, READ16, WRITE8, WRITE16, FINISH, MUSIC = 1, 2, 3, 4, 5, 6, 7, 8

-- 16-bit arithmetic, as on the original.
function u8(v) return v & 0xFF end
function s8(v) return ((v + 0x80) & 0xFF) - 0x80 end
function u16(v) return v & 0xFFFF end
function s16(v) return ((v + 0x8000) & 0xFFFF) - 0x8000 end
function flag(v) return v and -1 or 0 end

-- Operators of the original interpreter that differ from what they look like.
function below(a, b) return u16(a) <= u16(b - 1) end -- always true when b is 0
function below_signed(a, b) return s16(a) < 0 or below(a, b) end
function at_most_signed(a, b) return s16(a) < 0 or u16(a) <= u16(b) end
function above_signed(a, b) return s16(a) >= 0 and u16(a) > u16(b) end
function negative_or_differs(a, b) return s16(a) < 0 or u16(a) ~= u16(b) end
function positive_and_differs(a, b) return s16(a) >= 0 and u16(a) ~= u16(b) end
function multiply(a, b)
  a, b = u16(a), u16(b)
  return u16((a & 0xFF) * b + (a >> 8) * (b & 0xFF00))
end
function multiply_signed(a, b)
  if s16(a) < 0 then return u16(-multiply(-a, b)) end
  return multiply(a, b)
end

services = {}
function service(id, params, result)
  local _, commas = (params or ""):gsub(",", "")
  local count = (params or "") == "" and 0 or commas + 1
  local kind = (result or ""):gsub("%?", "")
  services[id] = { kind = kind, pure = (result or ""):find("?", 1, true) ~= nil }
  local function check(n)
    if n ~= count then error(("expected %d arguments (%s), got %d"):format(count, params or "", n), 3) end
  end
  if kind == "bool" then
    return function(...)
      check(select("#", ...))
      return yield(SERVICE, id, ...) ~= 0
    end
  elseif kind == "actor" then
    -- Services return a whole word. Byte locals truncate on assignment.
    -- A direct call such as face_actor(self, pick_party_target(self))
    -- must still receive both bytes, including 0xFFFF for nothing.
    return function(...)
      check(select("#", ...))
      return s16(yield(SERVICE, id, ...))
    end
  elseif kind == "object" then
    return function(...)
      check(select("#", ...))
      return s16(yield(SERVICE, id, ...))
    end
  elseif kind == "" then
    return function(...)
      check(select("#", ...))
      yield(SERVICE, id, ...)
    end
  end
  return function(...)
    check(select("#", ...))
    return (yield(SERVICE, id, ...))
  end
end

function script_call(id)
  return function(...) return (yield(CHILD, id, ...)) end
end
function play_music(filename)
  if type(filename) ~= "string" then error("play_music needs a filename", 2) end
  yield(MUSIC, filename)
end
function stop_music()
  yield(MUSIC)
end
function finish(value)
  yield(FINISH, value)
end


-- game.<name> reads and writes the variables declared in variables.lua. Their names
-- are known to src/lua.rs, which finds the values.
local variables = {}
function variable(width) return { width = width } end
game = setmetatable({}, {
  __index = function(_, name)
    local v = variables[name] or error("unknown game variable " .. tostring(name), 2)
    if v.width == "word" then return yield(READ16, v.name) end
    local value = yield(READ8, v.name)
    return v.width == "byte" and value or s8(value)
  end,
  __newindex = function(_, name, value)
    if type(value) == "table" then
      variables[name] = { name = name, width = value.width }
      return
    end
    local v = variables[name] or error("unknown game variable " .. tostring(name), 2)
    yield(v.width == "word" and WRITE16 or WRITE8, v.name, value)
  end,
})

-- A new conversation borrows the portrait and music of an existing one. The
-- script answers every topic. It is called with (actor, topic).
conversation_portraits = {}
function register_conversation(name, portrait, script)
  conversation_portraits[script] = portrait
  CONVERSATION[name] = script
end

SCRIPT = setmetatable({}, { __index = function(_, k) error("unknown script " .. tostring(k), 2) end })

-- Names for texts. The files in scripts/text declare them, TEXT.x = text(id, "...").
-- After that, assigning a string to a name changes the text wherever it appears.
-- Each name stands for its number. The engine reads the strings from "texts".
texts = {}
local NEW = 0x4000 -- first ID of messages the original does not have
local catalogues = {}
local function catalogue(global, kind)
  local ids = {}
  catalogues[global] = ids
  _G[global] = setmetatable({}, {
    __index = function(_, k) return ids[k] or error(("unknown name %s.%s"):format(global, tostring(k)), 2) end,
    __newindex = function(_, k, v)
      if type(v) == "number" then
        ids[k] = v
      elseif type(v) == "table" then
        ids[k] = v.id
        texts[#texts + 1] = v
      elseif type(v) ~= "string" then
        error(("%s.%s needs a text"):format(global, tostring(k)), 2)
      else
        if not ids[k] then
          if global ~= "TEXT" then error(("unknown name %s.%s"):format(global, tostring(k)), 2) end
          ids[k], NEW = NEW, NEW + 1
        end
        texts[#texts + 1] = { kind = kind, id = ids[k], text = v }
      end
    end,
  })
  return function(id, s) return { kind = kind, id = id, text = s } end
end
text = catalogue("TEXT", "text")
keyword = catalogue("KEYWORD", "keyword")
type_name = catalogue("TYPE", "type")
member = catalogue("MEMBER", "member")
speech = catalogue("SPEECH", "speech")
catalogue("CONVERSATION", "conversation")

local function strict(global)
  setmetatable(_G[global], { __index = function(_, k) error(("unknown name %s.%s"):format(global, tostring(k)), 2) end })
end
-- Called when every file has run: plain tables are faster than the above.
function settle()
  for global, ids in pairs(catalogues) do
    rawset(_G, global, ids)
    strict(global)
  end
end

-- Called by the engine once scripts/api and scripts/text have been loaded.
function seal()
  local raw = wait
  -- Ticks are only needed together with TIMEOUT.
  function wait(events, ticks) return raw(events, ticks or 0) end
  function sleep(ticks) raw(TIMEOUT, ticks) end
  for _, global in ipairs { "OBJ", "SCENE", "ACTOR", "STORY", "SOUND" } do strict(global) end
  setmetatable(_G, { __index = function(_, k) error("unknown name " .. tostring(k), 2) end })
end
dofile, loadfile = nil, nil
