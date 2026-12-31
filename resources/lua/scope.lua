-- Registration ownership is independent of the currently displayed buffer.
local scope = { epochs = {}, owners = setmetatable({}, {__mode = 'k'}), timers = {}, keys = {}, modules = {} }
_G._scope = scope
local function methods(object) return debug.getmetatable(object).__index end
function scope.owner(options)
    if options and options.scope == 'global' then return nil end
    local world = options and options.world or blight.callback_world()
    if world then
        for _, info in ipairs(blight.worlds()) do
            if info.name == world then return world end
        end
        for _, info in ipairs(blight.worlds()) do
            if tostring(info.id) == tostring(world) then return info.name end
        end
    end
    return world
end
function scope.valid(world, epoch)
    return not world or scope.epochs[world] == epoch
end
function scope.wrap(callback, options, bound)
    local world = scope.owner(options)
    if world and scope.epochs[world] == nil then scope.epochs[world] = 0 end
    local epoch = world and scope.epochs[world]
    local wrapped = function(...)
        if not scope.valid(world, epoch) then return ... end
        if not bound and world and world ~= blight.current_world() then return ... end
        local args = table.pack(...)
        if bound then
            return blight.with_world(world, function() return callback(table.unpack(args, 1, args.n)) end)
        end
        return callback(table.unpack(args, 1, args.n))
    end
    scope.owners[wrapped] = {world = world, epoch = epoch}
    return wrapped
end
function scope.alive(callback)
    local owner = scope.owners[callback]
    return not owner or scope.valid(owner.world, owner.epoch)
end
function scope.cleanup(world)
    scope.epochs[world] = (scope.epochs[world] or 0) + 1
    for id, owner in pairs(scope.timers) do
        if owner == world then timer.remove(id); scope.timers[id] = nil end
    end
    for key, bindings in pairs(scope.keys) do
        bindings[world] = nil
        if next(bindings) == nil then methods(blight).unbind(key, {scope = 'global'}); scope.keys[key] = nil end
    end
    scope.modules[world] = nil
    ui._clear_dialogs(world)
    ui._clear_play(world)
    mcp._cleanup_world(world)
    gmcp._cleanup_world(world)
    msdp._cleanup_world(world)
    trigger.clear_world(world)
    alias.clear_world(world)
    tasks.clear_world(world)
end
for _, entry in ipairs({
    {mud, {'on_connect', 'on_disconnect', 'on_connect_failed', 'add_input_listener', 'add_output_listener'}},
    {core, {'on_protocol_enabled', 'on_protocol_disabled', 'subneg_recv'}},
    {blight, {'on_complete', 'on_dimensions_change', 'on_quit'}}, {script, {'on_reset'}},
    {prompt, {'add_prompt_listener'}}, {timer, {'on_tick'}}
}) do
    local table = methods(entry[1])
    for _, name in ipairs(entry[2]) do
        local original = table[name]
        if original then table[name] = function(callback, options)
            return original(scope.wrap(callback, options, name == 'on_dimensions_change' or name == 'on_tick' or name == 'on_quit' or name == 'on_reset'))
        end end
    end
end
local fs_methods = methods(fs)
local monitor = fs_methods.monitor
function fs_methods.monitor(path, callback, options)
    return monitor(path, scope.wrap(callback, options, true))
end
local timer_methods = methods(timer)
local timer_add = timer_methods.add
function timer_methods.add(duration, count, callback, options)
    local owner = scope.owner(options)
    local id = timer_add(duration, count, scope.wrap(callback, options, true))
    if owner then scope.timers[id] = owner end
    return id
end
local timer_clear = timer_methods.clear
function timer_methods.clear(options)
    local owner = scope.owner(options)
    if not owner then return timer_clear() end
    for id, world in pairs(scope.timers) do if world == owner then timer.remove(id); scope.timers[id] = nil end end
end
local blight_methods = methods(blight)
local bind, unbind = blight_methods.bind, blight_methods.unbind
local function normalize_key(key)
    if string.lower(string.sub(key, 1, 4)) == 'alt-' then return 'alt-' .. string.sub(key, 5) end
    return string.lower(key)
end
function blight_methods.bind(key, callback, options)
    key = normalize_key(key)
    local owner = scope.owner(options) or false
    local bindings = scope.keys[key] or {}
    scope.keys[key] = bindings
    bindings[owner] = callback
    bind(key, function()
        local current = blight.active_world()
        local callback = bindings[current or false] or bindings[false]
        if callback then blight.with_foreground(callback) end
    end)
end
function blight_methods.unbind(key, options)
    key = normalize_key(key)
    local owner = scope.owner(options) or false
    if scope.keys[key] then scope.keys[key][owner] = nil
    else unbind(key) end
    if scope.keys[key] and next(scope.keys[key]) == nil then unbind(key); scope.keys[key] = nil end
end
-- Load user modules separately for each world's script, retaining shared core libraries.
local original_require = require
function _G.require(name)
    local world = blight.callback_world()
    if not world then return original_require(name) end
    local file = package.searchpath(name, package.path)
    if not file then return original_require(name) end
    local cache = scope.modules[world] or {}
    scope.modules[world] = cache
    if cache[file] ~= nil then return cache[file] end
    cache[file] = true -- Same recursive-load behavior as require.
    local ok, value = pcall(function() return assert(loadfile(file))(name, file) end)
    if not ok then cache[file] = nil; error(value, 0) end
    if value ~= nil then cache[file] = value end
    return cache[file]
end
return scope
