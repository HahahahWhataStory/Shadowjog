-- All entrances share one clock. Change to 1440 for a 24-minute day.
local day_seconds = 96
-- Scale mirrored scenery, actors and streetlight streaks. Zero leaves just wet ground.
local reflection_multiplier = 1.0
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

local function ramp(t, start, finish)
    local x = math.max(0, math.min(1, (t - start) / (finish - start)))
    return x * x * (3 - 2 * x)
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
    local lights = lamps[view.map] or {}
    return {
        {daylight, dusk, rain, wet},
        {#lights, math.max(0, reflection_multiplier), 0, 0},
        table.unpack(lights),
    }
end

for _, map in ipairs(outdoor) do
    register_map_effect(map, {shader = "street.wgsl", update = weather})
end
