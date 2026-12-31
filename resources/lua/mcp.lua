local mcp, sessions = {}, {}
local MAX_BYTES, MAX_LINES, MAX_PENDING = 1024 * 1024, 20000, 8

function mcp._disconnect(owner)
    sessions[owner] = nil
end
mud.on_disconnect(function()
    local owner = blight.current_world()
    if owner then sessions[owner] = nil end
end)

function mcp._session(world)
    return sessions[world or blight.current_world()]
end

function mcp.active(world)
    return mcp._session(world) ~= nil
end

local function parse(text)
    local fields, pos, multiline = {}, 1, false
    while pos <= #text do
        local key, star, start = text:match("^([%w_-]+)(%*?):%s*()", pos)
        if not key then return end
        key = key:lower()
        if fields[key] ~= nil then return end
        if text:sub(start, start) == '"' then
            pos = start + 1
            while pos <= #text and text:sub(pos, pos) ~= '"' do
                pos = pos + (text:sub(pos, pos) == "\\" and 2 or 1)
            end
            if pos > #text then return end
            fields[key] = text:sub(start + 1, pos - 1):gsub("\\(.)", "%1")
            pos = pos + 1
            if pos <= #text and not text:match("^%s", pos) then return end
        else
            fields[key], pos = text:match("^(%S+)()", start)
            if not pos then return end
        end
        if star == "*" then
            fields[key], multiline = {}, true
        end
        pos = text:match("^%s*()", pos)
    end
    return fields, multiline
end

function mcp._write(session, text)
    mud.send_to(session.owner, "#$#" .. text, {gag=true, skip_log=true, mcp=true})
end

local function single_line(value)
    return type(value) == "string" and not value:find("[\r\n%z]")
end

local function encode(value)
    if value:match('^[^%s"\\:*]+$') then return value end
    return '"' .. value:gsub('(["\\])', '\\%1') .. '"'
end

function mcp._send(session, name, fields)
    if sessions[session.owner] ~= session then
        return false, "Connection changed. Request a fresh copy."
    end
    if type(fields) ~= "table" then return false, "Expected a field table" end
    local keys, seen = {}, {}
    for key in pairs(fields) do
        if type(key) ~= "string" or not key:match("^[%w_-]+$")
            or key:lower() == "_data-tag" or seen[key:lower()] then
            return false, "Invalid MCP field name"
        end
        seen[key:lower()] = true
        table.insert(keys, key)
    end
    table.sort(keys)
    local header, lines, tag, size = {name, session.key}, {}, nil, 0
    for _, key in ipairs(keys) do
        local value = fields[key]
        if type(value) == "table" then
            tag = tag or blight._mcp_token()
            table.insert(header, key .. '*: ""')
            for i in pairs(value) do
                if math.type(i) ~= "integer" or i < 1 or i > #value then
                    return false, "Expected a list of lines"
                end
            end
            for i = 1, #value do
                local line = value[i]
                if not single_line(line) then return false, "Invalid MCP line" end
                size = size + #line
                if size > MAX_BYTES or #lines >= MAX_LINES then return false, "Message too large" end
                table.insert(lines, "* " .. tag .. " " .. key .. ": " .. line)
            end
        elseif single_line(value) then
            table.insert(header, key .. ": " .. encode(value))
        else
            return false, "Expected a string or list of lines"
        end
    end
    if tag then table.insert(header, "_data-tag: " .. tag) end
    mcp._write(session, table.concat(header, " "))
    for _, line in ipairs(lines) do mcp._write(session, line) end
    if tag then mcp._write(session, ": " .. tag) end
    return true
end

local function continuation(session, name, tag, args)
    if not tag and name == ":" and session.count == 1 then tag = next(session.pending) end
    local message = session.pending[tag]
    if not message then return false end
    if name == ":" then
        session.pending[tag], session.count = nil, session.count - 1
        if message.fields and args == "" then message.dispatch(message.fields) end
    elseif message.fields then
        local key, value = args:match("^([%w_-]+): ?(.*)$")
        local lines = key and message.fields[key:lower()]
        if type(lines) ~= "table" or message.size + #value > MAX_BYTES or message.count >= MAX_LINES then
            message.fields = nil
        else
            table.insert(lines, value)
            message.size, message.count = message.size + #value, message.count + 1
        end
    end
    return true
end

function mcp._receive(line)
    local owner = blight.current_world()
    if not owner then return false end
    local name, rest = line:match("^#%$#(%S+)%s*(.*)$")
    if not name then return false end
    name = name:lower()
    if name == "mcp" then
        local offer, multiline = parse(rest)
        if not offer or multiline or not mcp._overlap("2.1", "2.1", offer.version, offer.to or offer.version) then
            return false
        end
        local session = {owner=owner, key=blight._mcp_token(), pending={}, count=0, versions={}}
        sessions[owner] = session
        mcp._write(session, "mcp authentication-key: " .. session.key .. " version: 2.1 to: 2.1")
        mcp._advertise(session)
        return true
    end
    local session = sessions[owner]
    if not session then return false end
    local token, args = rest:match("^(%S+)%s*(.*)$")
    if name == "*" or name == ":" then return continuation(session, name, token, args or "") end
    if token ~= session.key then return false end
    local dispatch = mcp._handler(session, name)
    if not dispatch then return true end
    local fields, multiline = parse(args)
    if not fields then return true end
    if not multiline then
        dispatch(fields)
    else
        local tag = fields["_data-tag"]
        if type(tag) == "string" and tag:match("^%S+$") and not session.pending[tag]
            and session.count < MAX_PENDING then
            fields["_data-tag"] = nil
            session.pending[tag] = {dispatch=dispatch, fields=fields, size=0, count=0}
            session.count = session.count + 1
        end
    end
    return true
end

return mcp
