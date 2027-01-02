-- All entrances share one clock. Change to 1440 for a 24-minute day.
local day_seconds = 96
-- Scale mirrored scenery, actors and streetlight streaks. Zero leaves just wet ground.
local reflection_multiplier = 0.5
local outdoor = {
    -- Streets, plazas, parks, yards and cemeteries
    0x08, 0x09, 0x0A, 0x0C, 0x14, 0x1A, 0x1C, 0x1D, 0x1E, 0x21, 0x22,
    0x23, 0x24, 0x27, 0x2D, 0x30, 0x31, 0x35, 0x39, 0x40, 0x5D, 0x63,
    0x65, 0x66, 0x67,
    -- Open arena and scrapyards
    0x0B, 0x28, 0x29, 0x2A,
    -- Docks, ship decks, rooftop and landing pad
    0x37, 0x38, 0x41, 0x46, 0x47, 0x3A, 0x52,
}

-- Bulb and pavement positions in map pixels, shared by all entrances.
-- They become points in the world below, to light the meshes of the map.
local lamps = {
    [0x08] = {{216, 236, 208, 292}, {344, 300, 336, 356}, {472, 364, 464, 420}, {680, 373, 696, 428}},
    [0x09] = {{124, 172, 112, 228}, {176, 252, 192, 308}, {252, 108, 240, 164}, {484, 220, 472, 276}, {568, 140, 584, 196}, {576, 316, 592, 372}},
    [0x0A] = {{216, 357, 232, 412}, {424, 253, 440, 308}},
    [0x1A] = {{96, 156, 88, 212}, {192, 300, 184, 356}, {480, 133, 496, 188}},
    [0x1D] = {{120, 348, 112, 404}},
    [0x1E] = {{476, 108, 464, 164}, {488, 357, 504, 412}, {632, 285, 648, 340}},
    [0x22] = {{432, 405, 448, 460}, {624, 309, 640, 364}},
    [0x23] = {{64, 356, 56, 412}, {272, 309, 288, 364}, {296, 92, 312, 148}, {456, 268, 448, 324}, {488, 108, 480, 164}, {600, 340, 592, 396}},
    [0x24] = {{192, 228, 184, 284}, {192, 133, 208, 188}, {336, 300, 328, 356}, {336, 205, 352, 260}, {560, 317, 576, 372}},
    [0x27] = {{248, 268, 240, 324}, {384, 213, 400, 268}, {448, 364, 440, 420}},
    [0x2D] = {{64, 364, 56, 420}, {256, 341, 272, 396}, {432, 253, 448, 308}, {576, 181, 592, 236}},
    [0x31] = {{136, 148, 128, 204}, {264, 212, 256, 268}, {424, 292, 416, 348}, {552, 356, 544, 412}, {712, 436, 704, 492}},
    [0x35] = {{389, 228, 376, 284}, {424, 292, 416, 348}, {462, 216, 472, 276}, {536, 348, 528, 404}, {648, 404, 640, 460}},
    [0x39] = {{32, 196, 24, 252}, {160, 260, 152, 316}, {304, 332, 296, 388}, {480, 389, 496, 444}, {696, 285, 712, 340}},
    [0x5D] = {{272, 309, 288, 364}, {296, 92, 312, 148}, {456, 268, 448, 324}, {488, 108, 480, 164}},
    [0x63] = {{60, 236, 48, 292}, {152, 236, 168, 292}, {248, 284, 264, 340}, {412, 284, 400, 340}, {524, 228, 512, 284}, {636, 172, 624, 228}},
    [0x65] = {{184, 309, 200, 364}, {440, 308, 432, 364}, {632, 373, 648, 428}},
}

-- All these streets are at the same height, and the lamps stand on sidewalks.
-- The pavement of the alley is level with its road.
local ground = 64
for map, lights in pairs(lamps) do
    local sidewalk = map == 0x63 and ground or ground + 5
    for i, p in ipairs(lights) do
        local bulb_x, bulb_y, foot_x, foot_y = table.unpack(p)
        -- The arm of a lamp runs across the screen, so the bulb is as far
        -- from the viewer as the foot.
        local across, sum = bulb_x - 384, 2 * (768 - foot_y - sidewalk)
        lights[i] = {
            x = bulb_x, y = bulb_y,
            point = {(sum - across) / 2, (sum + across) / 2, sidewalk + foot_y - bulb_y, sidewalk},
        }
    end
end

-- Map pixels at the light, height above the local floor, type, optional
-- floor elevation. A ceiling light is invisible. A sconce has a visible bulb.
local warm, cool, desk, neon, ice = 1, 2, 3, 4, 5
local blue, pink, violet, amber, stage, spark = 6, 7, 8, 9, 10, 11
local rooms = {
    -- Morgue, reception and the passage out to the square
    [0x64] = {{393, 221, 49, cool}, {465, 257, 49, cool}, {509, 225, 34, cool},
              {318, 193, 21, desk}, {243, 154, 45, warm}},
    [0x57] = {{204, 124, 44, warm}, {305, 174, 44, warm}, {405, 224, 44, warm}},
    -- Tenth Street corridors and offices
    [0x58] = {{396, 158, 44, warm}, {506, 103, 44, warm}, {450, 183, 42, cool}},
    [0x59] = {{235, 206, 42, warm}, {338, 155, 42, warm}, {424, 112, 42, warm}},
    [0x5A] = {{170, 91, 44, warm}, {274, 143, 44, warm}, {375, 194, 44, warm}, {459, 236, 44, warm}},
    [0x5B] = {{177, 142, 38, cool}, {282, 164, 43, warm}, {398, 222, 43, warm}},
    [0x68] = {{159, 259, 43, cool}, {219, 298, 45, cool}, {339, 294, 43, warm}},
    [0x69] = {{84, 139, 23, desk}, {155, 116, 23, desk}, {227, 181, 44, cool}, {310, 147, 44, cool}},
    [0x6A] = {{84, 134, 25, desk}, {202, 105, 47, warm}, {246, 181, 43, cool}},
    [0x6B] = {{274, 326, 23, desk}, {332, 252, 24, desk}, {357, 298, 24, desk}, {235, 343, 44, cool}},
    [0x6C] = {{122, 299, 45, warm}, {213, 305, 46, cool}, {281, 324, 44, warm}},
    [0x6D] = {{314, 295, 44, warm}, {260, 335, 36, cool}},
    [0x6E] = {{239, 333, 40, warm}},
    [0x71] = {{273, 317, 40, cool}},
    -- Crypt entrances and Tenth Street station, including the raised platform
    [0x5E] = {{320, 89, 37, cool}}, [0x5F] = {{349, 111, 39, cool}},
    [0x60] = {{284, 102, 39, cool}}, [0x61] = {{256, 113, 44, cool}, {337, 133, 40, warm}},
    [0x2B] = {{281, 307, 52, cool}, {368, 309, 50, cool}, {413, 248, 53, cool,88},
              {500, 160, 50, warm,112}, {551, 184, 48, warm,112}},
    -- Grim Reaper Club
    [0x62] = {{252, 214, 44, warm}, {333, 249, 44, warm}, {439, 201, 44, warm},
              {341, 186, 35, neon}, {289, 158, 40, amber}},
    -- The Cage. The six hanging fixtures pivot above the dance floor.
    [0x56] = {{103, 332, 56, amber}, {167, 300, 56, violet}, {183, 149, 58, amber},
              {279, 101, 58, violet}, {602, 162, 43, amber}, {431, 65, 56, ice},
              {388, 59, 68, stage}, {471, 59, 68, stage}, {431, 94, 58, stage},
              {239, 212, 56, blue}, {343, 172, 56, pink}, {479, 165, 56, blue},
              {575, 236, 56, violet}, {455, 252, 56, pink}, {383, 284, 56, blue}},
}

-- Additional light from signs, entrances, platform sconces and ship windows.
local fixtures = {
    [0x08] = {{198, 116, 40, neon}, {417, 235, 46, amber}, {592, 314, 48, ice}},
    [0x0A] = {{263, 209, 46, amber}, {412, 151, 37, amber}, {460, 175, 37, amber},
              {508, 199, 37, amber}, {556, 223, 37, amber}, {485, 174, 48, cool}},
    [0x1D] = {{377, 295, 16, amber}, {433, 343, 16, amber}},
    [0x2D] = {{461, 112, 46, cool}, {483, 134, 40, ice}},
    [0x35] = {{325, 195, 46, neon}, {388, 164, 46, neon}, {485, 180, 48, neon}},
    [0x39] = {{471, 218, 49, ice}},
    [0x40] = {{406, 117, 43, ice}},
    [0x46] = {{424, 225, 20, amber,112}, {536, 201, 20, amber,112}, {328, 305, 20, amber,112}},
    [0x47] = {{488, 113, 20, amber,112}, {472, 153, 20, amber,112}, {312, 201, 20, amber,112},
              {264, 241, 20, amber,112}, {168, 273, 20, amber,112}},
    [0x67] = {{168, 361, 36, amber}},
}

-- Street lamps carry the floor elevation in w. Other fixtures use a
-- negative type so each still occupies just one row alongside actor masks.
local function prepare(groups)
    for _, lights in pairs(groups) do
        for i, p in ipairs(lights) do
            local x, y, height, style, floor = table.unpack(p)
            floor = floor or ground
            local depth = 768 - y - height - floor
            local across = (x - 384) / 2
            lights[i] = {depth - across, depth + across, floor + height, -style}
        end
    end
end
prepare(rooms)
prepare(fixtures)

-- A car drives around these squares. Its lights follow the meshes of the map:
-- walls catch them, and posts, benches and people cast shadows.
-- The loop is in world units, along the middle of the road.
local car_speed = 70
-- The game's own car, as a kind of actor. 126 is silver, 121 pink, 129 green
-- and 130 orange.
local car_kind = 126
local squares = {
    [0x09] = {x = {308, 563}, y = {222, 548}, corner = 30},
}

-- Position and direction after some distance on a rectangle with round corners.
local function drive(loop, distance)
    local r = loop.corner
    local sides = {loop.x[2] - loop.x[1] - 2 * r, loop.y[2] - loop.y[1] - 2 * r}
    local turn = r * math.pi / 2
    local s = distance % (2 * (sides[1] + sides[2]) + 4 * turn)
    -- Start of each straight, and where it leads.
    local x, y, dx, dy = loop.x[1] + r, loop.y[1], 1, 0
    for i = 0, 3 do
        local side = sides[i % 2 + 1]
        if s < side then return x + dx * s, y + dy * s, dx, dy end
        s = s - side
        x, y = x + dx * side, y + dy * side
        if s < turn then
            local a = s / r
            local along, across = math.sin(a), 1 - math.cos(a)
            return x + r * (dx * along - dy * across), y + r * (dy * along + dx * across),
                dx * math.cos(a) - dy * math.sin(a), dy * math.cos(a) + dx * math.sin(a)
        end
        s = s - turn
        x, y = x + r * (dx - dy), y + r * (dy + dx)
        dx, dy = -dy, dx
    end
    return x, y, dx, dy
end

local function ramp(t, start, finish)
    local x = math.max(0, math.min(1, (t - start) / (finish - start)))
    return x * x * (3 - 2 * x)
end

-- Script 31E draws a dark cover over a bulb when it goes out. The four
-- facings put the actor's anchor up to six pixels from the bulb center.
local bulb_cover = 32
local function lit(bulb, actors)
    for _, actor in ipairs(actors) do
        if actor.kind == bulb_cover and math.abs(actor.x - bulb.x) <= 8
                and math.abs(actor.y - bulb.y) <= 4 then
            return false
        end
    end
    return true
end

local function weather(view)
    local hour = (6 + view.seconds * 24 / day_seconds) % 24
    local sun = math.cos((hour - 12) * math.pi / 12)
    local daylight = ramp(sun, -0.35, 0.35)
    local dusk = 4 * daylight * (1 - daylight)

    -- Evaluate the whole storm from the clock, even after time spent indoors.
    local t = (view.seconds - 64) % 41
    local rain = ramp(t, 0, 5) * (1 - ramp(t, 15, 20))
    local wet = ramp(t, 1, 10) * (1 - ramp(t, 20, 36))
    local actors = view.actors or {}
    local rows = {
        {daylight, dusk, rain, wet},
        {0, math.max(0, reflection_multiplier), 0, 0},
    }
    for _, bulb in ipairs(lamps[view.map] or {}) do
        if lit(bulb, actors) then rows[#rows + 1] = bulb.point end
    end
    local room = rooms[view.map]
    for _, point in ipairs(room or fixtures[view.map] or {}) do
        rows[#rows + 1] = point
    end
    -- A positive z indexes a car. Negative values select a room.
    if room then rows[2][3] = -view.map end
    if room then rows[1] = {0, 0, 0, 0} end
    -- Mercurial's script spawns these at the stage edge during the intro.
    -- They give off light until the original animation ends.
    local concert = view.map == 0x56
    if concert then
        for _, actor in ipairs(actors) do
            if actor.kind == 0x55 then
                rows[#rows + 1] = {actor.world_x, actor.world_y, actor.world_z + 9, -spark}
            end
        end
    end
    rows[2][1] = #rows - 2
    local square = squares[view.map]
    if square then
        -- The row of the car, counted from zero.
        rows[2][3] = #rows
        rows[#rows + 1] = {drive(square, view.seconds * car_speed)}
    end
    -- Then everyone who can be lit, cast a shadow and be mirrored.
    for _, actor in ipairs(actors) do
        if #rows == 64 then break end
        if actor.kind ~= bulb_cover and not (concert and actor.kind == 0x55) then
            -- Closed morgue doors are overlays on the cabinet or wall.
            -- The shut tray ends above its anchor or stands against the wall.
            -- Jake's peek animation redraws the same door from a second anchor,
            -- 24 pixels below the door until the tray starts sliding out.
            local flush = view.map == 0x64 and (actor.kind == 0x1b
                or (actor.kind == 0x13 and (actor.world_y >= 510 or actor.lowest < 0))
                or (actor.kind == 0x24 and actor.lowest == -24))
            local mask = flush and -actor.mask or actor.mask
            rows[#rows + 1] = {actor.world_x, actor.world_y, actor.world_z, mask}
            rows[2][4] = rows[2][4] + 1
        end
    end
    return rows
end

for _, map in ipairs(outdoor) do
    register_map_effect(map, {
        shader = "street.wgsl", update = weather,
        meshes = lamps[map] ~= nil or squares[map] ~= nil or fixtures[map] ~= nil,
        sprites = squares[map] and car_kind,
    })
end

for map in pairs(rooms) do
    register_map_effect(map, {shader = "street.wgsl", update = weather, meshes = true})
end
