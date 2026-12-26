local OPT = 201

local function GMCP()
    local states = {}
    local function current_state()
        local world = blight.current_world() or "\0console"
        if not states[world] then
            states[world] = {
                receivers = {}, ready_listeners = {},
                echo_gmcp = store.world_read("__echo_gmcp") == "true",
                gmcp_ready = store.world_read("__gmcp_ready") == "true",
                recv_cache = json.decode(store.world_read("__gmcp_recv_cache") or "{}"),
            }
        end
        return states[world]
    end
    local self = setmetatable({}, {
        __index = function(_, key) return current_state()[key] end,
        __newindex = function(_, key, value) current_state()[key] = value end,
    })

    local function listeners(field, key)
        local local_values = self[field]
        local global_values = states["\0console"] and states["\0console"][field] or {}
        if key then local_values = local_values[key] or {}; global_values = global_values[key] or {} end
        local result = {}
        for _, callback in ipairs(local_values) do result[#result + 1] = callback end
        if (blight.current_world() or '\0console') ~= '\0console' then
            for _, callback in ipairs(global_values) do result[#result + 1] = callback end
        end
        return result
    end
    local function parse_gmcp(msg)
        local mod = msg
        local body = ""
        local split = string.find(msg, " ")
        if split ~= nil then
            mod = string.sub(msg, 0, split - 1)
            body = string.sub(msg, split)
        end
        return mod, body
    end

    local function string_to_bytes(str)
        local values = {}
        for i, v in utf8.codes(str) do
            values[i] = v
        end
        return values
    end

    local _on_enable = function(proto)
        if proto == OPT then
            mud.add_tag("GMCP")
            self.gmcp_ready = true
            store.world_write("__gmcp_ready", "true")
            local program, version = blight.version()
            local hello_obj = {
                version = version,
                client = program,
            }
            core.subneg_send(201, string_to_bytes("Core.Hello " .. json.encode(hello_obj)))
            for _, cb in ipairs(listeners('ready_listeners')) do
                cb()
            end
        end
    end

    local _on_disable = function(proto)
        if proto == OPT then
            mud.remove_tag("GMCP")
            self.gmcp_ready = false
        end
    end

    -- Convert a table of integer byte values to a UTF-8 encoded string, supporting
    -- multi-byte characters.
    local function _utf8_from(t)
        local bytearr = {}
        for _, v in ipairs(t) do
            local utf8byte = v < 0 and (0xFF + v + 1) or v
            table.insert(bytearr, string.char(utf8byte))
        end
        return table.concat(bytearr)
    end

    local _subneg_recv = function(proto, data)
        if proto == OPT then
            local msg = _utf8_from(data)
            local mod, json_data = parse_gmcp(msg)
            self.recv_cache[mod] = json_data
            store.world_write("__gmcp_recv_cache", json.encode(self.recv_cache))
            if self.echo_gmcp then
                blight.output("[GMCP]: " .. msg)
            end
            for _, cb in ipairs(listeners('receivers', mod)) do cb(json_data) end
        end
    end

    local echo = function(enabled)
        store.world_write("__echo_gmcp", tostring(enabled))
        self.echo_gmcp = enabled
    end

    local register = function(mod)
        core.subneg_send(OPT, string_to_bytes('Core.Supports.Add ["' .. mod .. ' 1"]'))
    end

    local unregister = function(mod)
        core.subneg_send(OPT, string_to_bytes('Core.Supports.Remove ["' .. mod .. ' 1"]'))
    end

    local receive = function(mod, callback)
        if self.receivers[mod] == nil then
            self.receivers[mod] = {}
        end
        table.insert(self.receivers[mod], _scope.wrap(callback))
        if self.recv_cache[mod] ~= nil then
            callback(self.recv_cache[mod])
        end
    end

    local send = function(msg)
        core.subneg_send(OPT, string_to_bytes(msg))
    end

    local on_ready = function(cb)
        table.insert(self.ready_listeners, _scope.wrap(cb))
        if self.gmcp_ready then
            cb()
        end
    end

    local _reset = function()
        self.gmcp_ready = false
        self.recv_cache = {}
        store.world_write("__gmcp_recv_cache", "{}")
        store.world_write("__gmcp_ready", tostring(false))
    end

    local function cleanup_world(world)
        local state = states[world]
        if state then
            state.ready_listeners = {}; state.receivers = {}
        end
    end

    return {
        on_ready = on_ready,
        send = send,
        receive = receive,
        register = register,
        unregister = unregister,
        echo = echo,
        _subneg_recv = _subneg_recv,
        _on_enable = _on_enable,
        _on_disable = _on_disable,
        _reset = _reset,
        _cleanup_world = cleanup_world,
    }
end

local gmcp = GMCP()

-- Register the module
core.enable_protocol(OPT)
core.on_protocol_enabled(function(proto)
    gmcp._on_enable(proto)
end)
core.on_protocol_disabled(function(proto)
    gmcp._on_disable(proto)
end)
core.subneg_recv(function(proto, data)
    gmcp._subneg_recv(proto, data)
end)
mud.on_disconnect(function()
    gmcp._reset()
end)

return gmcp
