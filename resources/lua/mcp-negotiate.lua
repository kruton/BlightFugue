local global, worlds = {}, {}

function mcp._cleanup_world(world)
    worlds[world] = nil
    mcp._disconnect(world)
end

local function version(value)
    if type(value) ~= "string" then return end
    local major, minor = value:match("^(%d+)%.(%d+)$")
    if major and #major <= 9 and #minor <= 9 then
        return tonumber(major) * 1000000000 + tonumber(minor)
    end
end

function mcp._overlap(low, high, remote_low, remote_high)
    local a, b, c, d = version(low), version(high), version(remote_low), version(remote_high)
    if a and b and c and d and math.max(a, c) <= math.min(b, d) then
        return b <= d and high or remote_high
    end
end

local function message_name(package, suffix)
    if suffix == "" then return package end
    if type(suffix) == "string" and suffix:match("^[%w_-]+$") then
        return package .. "-" .. suffix:lower()
    end
end

function mcp.register(name, low, high, callbacks, options)
    assert(type(name) == "string" and name:match("^[%w_-]+$"), "Invalid MCP package name")
    name = name:lower()
    local owner = _scope.owner(options)
    if owner and not worlds[owner] then worlds[owner] = {} end
    local registry = worlds[owner] or global
    assert(name ~= "mcp" and not global[name] and not registry[name], "Reserved or duplicate MCP package")
    assert(mcp._overlap(low, high, low, high), "Invalid MCP version range")
    local handlers = {}
    for suffix, callback in pairs(callbacks) do
        local full = message_name(name, suffix)
        assert(full and type(callback) == "function", "Invalid MCP handler")
        assert(not handlers[full], "Duplicate MCP handler")
        handlers[full] = callback
    end
    registry[name] = {low=low, high=high, handlers=handlers,
        accept_unadvertised=options and options.accept_unadvertised}
end

function mcp._advertise(session)
    local names, packages = {}, {}
    for name, package in pairs(global) do packages[name] = package end
    for name, package in pairs(worlds[session.owner] or {}) do packages[name] = package end
    session.packages, session.handlers = packages, {}
    for name in pairs(packages) do table.insert(names, name) end
    table.sort(names)
    for _, name in ipairs(names) do
        local package = packages[name]
        for full, callback in pairs(package.handlers) do
            local previous = session.handlers[full]
            if not previous or #previous.package < #name then
                session.handlers[full] = {package=name, callback=callback}
            end
        end
        mcp._write(session, ("mcp-negotiate-can %s package: %s min-version: %s max-version: %s")
            :format(session.key, name, package.low, package.high))
    end
    mcp._write(session, "mcp-negotiate-end " .. session.key)
end

function mcp.version(name, world)
    local session = mcp._session(world)
    if session then return session.versions[name:lower()] or nil end
end

local function send(session, package, suffix, fields)
    local name = message_name(package, suffix)
    if not name then return false, "Invalid MCP message name" end
    return mcp._send(session, name, fields or {})
end

function mcp.send(package, suffix, fields, world)
    local session = mcp._session(world)
    if not mcp.version(package, world) then return false, "Package has not been negotiated" end
    return send(session, package:lower(), suffix, fields)
end

mcp.register("mcp-negotiate", "1.0", "2.0", {
    can = function(fields)
        local session = mcp._session()
        if session.complete or type(fields.package) ~= "string" then return end
        local name = fields.package:lower()
        local package = session.packages[name]
        if package then
            session.versions[name] = mcp._overlap(package.low, package.high,
                fields["min-version"], fields["max-version"]) or false
        end
    end,
    ["end"] = function() mcp._session().complete = true end,
})

function mcp._handler(session, name)
    local handler = session.handlers[name]
    if not handler then return end
    local package = handler.package
    if package ~= "mcp-negotiate" and not session.versions[package] then
        if not session.packages[package].accept_unadvertised or session.versions[package] == false then return end
    end
    local function reply(suffix, fields)
        return send(session, package, suffix, fields)
    end
    return function(fields)
        local ok, err = pcall(handler.callback, fields, reply)
        if not ok then blight.output("MCP " .. name .. ": " .. tostring(err)) end
    end
end
