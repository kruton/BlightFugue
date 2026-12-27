-- See https://www.rfc-editor.org/rfc/rfc1073.html
local NAWS_PROTOCOL = 31
local naws_enabled = {}

-- Return table with the network byte order (e.g. big endian) encoding of the
-- width and height given.
local function network_dimensions(width, height)
    local bytes = {}
    local append_byte = function(c)
        table.insert(bytes, string.byte(c))
    end
    string.pack(">i2", width):gsub(".", append_byte)
    string.pack(">i2", height):gsub(".", append_byte)
    return bytes
end

local function send_dimensions(width, height)
    height = math.max(1, height - tonumber(blight._status("reserved", false)))
    local name = blight.current_world() or "\0console"
    local last = naws_enabled[name]
    if last and last.width == width and last.height == height then return end
    naws_enabled[name] = {width = width, height = height}
    core.subneg_send(NAWS_PROTOCOL, network_dimensions(width, height))
end

-- Advertise NAWS support.
core.enable_protocol(NAWS_PROTOCOL)

-- If NAWS is negotiated update our enabled status and send the current
-- window dimensions.
core.on_protocol_enabled(function(proto)
    if proto == NAWS_PROTOCOL then
        mud.add_tag("NAWS")
        naws_enabled[blight.current_world() or "\0console"] = {}
        send_dimensions(blight.terminal_dimensions())
    end
end)

core.on_protocol_disabled(function(proto)
    if proto == NAWS_PROTOCOL then
        mud.remove_tag("NAWS")
        naws_enabled[blight.current_world() or "\0console"] = nil
    end
end)

-- When dimensions change, send an updated NAWS message when enabled.
local function resize(width, height)
    for world in pairs(naws_enabled) do
        blight.with_world(world, function() send_dimensions(width, height) end)
    end
end
blight.on_dimensions_change(resize)

mud.on_disconnect(function() naws_enabled[blight.current_world() or "\0console"] = nil end)

ui.status._resize = function()
    resize(blight.terminal_dimensions())
end
