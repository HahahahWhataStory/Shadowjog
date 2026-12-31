-- One accelerated day. Set this to 1440 for a 24-minute day.
local day_seconds = 96
local function street(lamps)
    return {
        shader = "street.wgsl",
        texture = "ripples.png",
        update = function(view)
            local t = view.seconds
            local hour = (6 + t * 24 / day_seconds) % 24
            local sun = math.cos((hour - 12) * math.pi / 12)
            local daylight = math.max(0, math.min(1, 0.5 + sun * 1.6))
            local dusk = 4 * daylight * (1 - daylight)
            -- Independent weather front. The road takes longer to dry.
            local function shower(seconds)
                return math.max(0, math.min(1, 0.25 + 1.2 * math.cos((seconds - 74) * 2 * math.pi / 41)))
            end
            local rain = shower(t)
            local wet = math.max(rain, shower(t - 5))
            return {
                {daylight, dusk, rain, wet},
                table.unpack(lamps),
            }
        end
    }
end

-- Each lamp has a bulb (x, y) and a pavement position (x, y) in map pixels.
register_scene_effect(SCENE.kitsune_0ab, street({
    {316, 95, 304, 151},
    {492, 109, 480, 165},
    {455, 267, 448, 324},
}))
register_scene_effect(SCENE.leather_jacket_002, street({
    {522, 228, 512, 271},
    {635, 171, 624, 228},
}))
