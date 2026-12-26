local function get_args(cmd)
    local args = {}
    for str in string.gmatch(cmd, "([^%s]+)") do
        table.insert(args, str)
    end
    return args
end

local function info(...)
    local args = { ... }
    for _, msg in ipairs(args) do
        print("[**] " .. msg)
    end
end

local function error(...)
    local args = { ... }
    for _, msg in ipairs(args) do
        print(cformat("<red>[!!]<reset> %s", msg))
    end
end

local function print_mud_output_usage()
    info("USAGE: /test <some string to test>")
end

alias.add("^/test$", function()
    print_mud_output_usage()
end)

alias.add("^/test (.*)$", function(matches)
    local line = matches[2]:gsub("%s+", " ")
    if line:len() > 0 then
        mud.output(line)
    else
        print_mud_output_usage()
    end
end)

local function state_label(state, label)
    local len = label:len() + 1
    if not state then
        label = "-" .. label
        return cformat("<red>%" .. len .. "s<reset>", label)
    else
        label = "+" .. label
        return cformat("<green>%" .. len .. "s<reset>", label)
    end
end

local function number_label(number, label)
    local color = C_RED
    if number and number > 0 then
        color = C_GREEN
    end
    return label .. color .. tostring(number) .. C_RESET
end

alias.add("^/aliases$", function()
    for id, alias in pairs(alias.get_group():get_aliases()) do
        local enabled = state_label(alias.enabled, "enabled")
        info(cformat("%4s : <yellow>%-20s<reset> %s", id, alias.regex:regex(), enabled))
    end
end)

alias.add("^/triggers$", function()
    for id, trigger in pairs(trigger.get_group():get_triggers()) do
        local enabled = state_label(trigger.enabled, "enabled")
        local gag = state_label(trigger.gag, "gag")
        local raw = state_label(trigger.raw, "raw")
        local prompt = state_label(trigger.prompt, "prompt")
        local count = number_label(trigger.count, "count: ")
        info(
            cformat(
                "%4s : <yellow>%-20s<reset> %s %s %s %s %s",
                id,
                trigger.regex:regex(),
                enabled,
                gag,
                raw,
                prompt,
                count
            )
        )
    end
end)

-- TTS
alias.add("^/tts (on|off)$", function(matches)
    tts.enable(matches[2] == "on")
end)

alias.add("^/tts_rate ([-\\d]+)$", function(matches)
    tts.set_rate(matches[2])
end)

alias.add("^/tts_keypresses (on|off)$", function(matches)
    tts.echo_keypresses(matches[2] == "on")
end)

-- Settings
alias.add("^/settings$", function()
    local list = settings.list()
    local lkeys = {}
    for key in pairs(list) do
        table.insert(lkeys, key)
    end
    table.sort(lkeys)
    for _, key in ipairs(lkeys) do
        local value = list[key]
        local key_format = cformat("<yellow>%-20s<reset>", key)
        local value_format
        if value then
            value_format = cformat("<bgreen>on<reset>")
        else
            value_format = cformat("<bred>off<reset>")
        end
        info(cformat("%s => %s", key_format, value_format))
    end
end)

alias.add("^/set ([^\\s]+)\\s*(on|off)?$", function(matches)
    local settings_table = settings.list()
    local key = matches[2]
    if settings_table[key] == nil then
        info(cformat("<red>Unknown setting: %s<reset>", key))
    else
        local value
        if matches[3] == "" then
            value = settings_table[key]
        else
            value = matches[3] == "on"
            settings.set(key, value)
        end
        local key_format = cformat("<yellow>%s<reset>", key)
        local value_format
        if value then
            value_format = cformat("<bgreen>on<reset>")
        else
            value_format = cformat("<bred>off<reset>")
        end
        info(cformat("%s => %s", key_format, value_format))
    end
end)

local function is_truth_string(option, value, usage_cb)
    if value == "true" or value == "on" or value == option then
        return true
    elseif value == "false" or value == "off" or value == string.format("no-%s", option) then
        return false
    else
        error(
            string.format("Invalid value for `%s`: %s", option, value),
            string.format("Valid values are %s/true/on/no-%s/false/off", option, option)
        )
        if usage_cb then
            print("")
            usage_cb()
        end
    end
end

local function print_connect_usage()
    info(
        "USAGE: /connect [-b|-f] <host> <port> [<tls> <verify>]",
        "USAGE: /connect [-b|-f] <server>",
        "EXAMPLE: /connect examplemud.org 4000",
        "EXAMPLE: /connect example-tls-mud.org 4000 tls",
        "EXAMPLE: /connect bad-cert-tls-mud.org 4000 tls no-verify",
        "EXAMPLE: /connect stored-server-name"
    )
end

-- Connection
local function connect(args)
    local background
    if args[2] == "-b" or args[2] == "-f" then
        background = table.remove(args, 2) == "-b"
    end
    if #args == 2 then
        local open = args[1] == "/world" and servers.open_world or servers.connect
        local ok, err = pcall(open, args[2], background)
        if not ok then error(err) end
        return
    end
    local port = tonumber(args[3])
    if #args > 5 or not port or port % 1 ~= 0 or port < 1 or port > 65535 then
        return print_connect_usage()
    end
    local tls, verify = false, true
    if args[4] then
        tls = is_truth_string("tls", args[4], print_connect_usage)
        if tls == nil then return end
    end
    if args[5] then
        verify = is_truth_string("verify", args[5], print_connect_usage)
        if verify == nil then return end
    end
    mud.connect(args[2], port, tls, verify, nil, {background = background})
end

alias.add("^(?:/disconnect|/dc)(?:\\s.*)?$", function(m)
    local args = get_args(m[1])
    if #args >= 2 then
        mud.disconnect(args[2], true)
    else
        mud.disconnect(nil, true)
    end
end)
alias.add("^(?:/reconnect|/rc)(?:\\s.*)?$", function(m)
    local args = get_args(m[1])
    if #args >= 2 then
        mud.reconnect(args[2])
    else
        mud.reconnect()
    end
end)

local function list_sockets()
    local worlds = blight.worlds()
    if #worlds == 0 then info("No open worlds") end
    for _, w in ipairs(worlds) do
        local status = w.pending and "connecting" or w.retrying and "retrying"
            or w.connected and "connected" or "disconnected"
        info(string.format("%s %d %s  %s  %d unread  %s:%d",
            w.active and "*" or " ", w.id, w.name, status, w.unread, w.host or "", w.port or 0))
    end
end

alias.add("^/listsockets$", list_sockets)
alias.add("^(?:/world|/connect)(?:\\s.*)?$", function(m)
    local args = get_args(m[1])
    if args[1] == "/world" and #args == 1 then return list_sockets() end
    connect(args)
end)

alias.add("^(?:/fg|/switch)(?:\\s.*)?$", function(m)
    local args = get_args(m[1])
    if #args == 1 then return list_sockets() end
    if #args ~= 2 then return error("USAGE: /fg <world> | -< | -> | -n") end
    if args[2] == "-<" then return blight.previous_world() end
    if args[2] == "->" then return blight.next_world() end
    if args[2] == "-n" then return blight.show_console() end
    blight.switch_world(args[2])
end)

alias.add("^/send(?:\\s.*)?$", function(m)
    local text = m[1]:match("^/send%s+(.+)$")
    if not text then return error("USAGE: /send [-w<world> | -W] <text>") end
    local target, message = text:match("^%-w%s*(%S+)%s+(.+)$")
    if target then
        if not mud.is_connected(target) then return error("Not connected: " .. target) end
        mud.send_to(target, message)
    elseif text:match("^%-W%s+%S") then
        message = text:match("^%-W%s+(.+)$")
        for _, w in ipairs(blight.worlds()) do
            if w.connected then mud.send_to(w.name, message) end
        end
    elseif text:match("^%-[wW]") then
        error("USAGE: /send [-w<world> | -W] <text>")
    else
        mud.send(text)
    end
end)

-- Logging
alias.add("^/start_log.*$", function(m)
    local args = get_args(m[1])
    if #args == 2 then
        log.start(args[2])
    else
        info("USAGE: /start_log <name>")
    end
end)
alias.add("^/stop_log$", function()
    log.stop()
end)
alias.add("^/load.*$", function(m)
    local args = get_args(m[1])
    if args[1] == "/load" then
        if #args > 1 then
            script.load(table.concat(args, " ", 2))
        else
            info("USAGE: /load <path>")
        end
    elseif args[1] ~= "/load_plugin" then
        mud.send(m[1], { gag = true, skip_log = true })
    end
end)

-- Server handling
alias.add("^(?:/list_servers|/listworlds|/ls)$", function()
    local stored = servers.get_all()
    table.sort(stored, function(a, b)
        return a.name < b.name
    end)

    for _, s in ipairs(stored) do
        local tls_str = cformat("TLS: <red>off<reset>")
        if s.tls then
            tls_str = cformat("TLS:  <green>on<reset>")
        end
        local verify_str = cformat("Verify: <red>off<reset>")
        if s.verify_cert then
            verify_str = cformat("Verify:  <green>on<reset>")
        end
        info(
            cformat(
                "<yellow>%-12s<reset> Host: %-25s Port: <blue>%4s<reset> %s %s",
                s.name,
                s.host,
                s.port,
                tls_str,
                verify_str
            )
        )
    end
end)

local function print_add_server_usage()
    info("USAGE: /add_server <name: String> <host: String> <port: Number> [<tls: String> <verify: String>]")
    info("EXAMPLE: /add_server example no-ssl-mud.com 4000")
    info("EXAMPLE: /add_server example ssl-mud.com 4400 tls")
    info("EXAMPLE: /add_server example bad-cert-ssl-mud.com 4000 tls no-verify")
end

alias.add("^(?:/add_server|/addworld)(?:\\s.*)?$", function(m)
    local args = get_args(m[1])
    if #args > 3 then
        local name = args[2]
        local host = args[3]
        local port = tonumber(args[4])
        local tls = false
        local validate = false
        if args[5] then
            tls = is_truth_string("tls", args[5], print_add_server_usage)
            if tls == nil then
                return
            end
            validate = true
        end
        if args[6] then
            validate = is_truth_string("verify", args[6], print_add_server_usage)
            if validate == nil then
                return
            end
        end
        local result, err = pcall(servers.add, name, host, port, tls, validate)
        if result then
            info(cformat("Server added: <yellow>%s<reset>", name))
        else
            error(err)
        end
    else
        print_add_server_usage()
    end
end)
alias.add("^(?:/remove_server|/unworld)(?:\\s.*)?$", function(m)
    local args = get_args(m[1])
    if #args > 1 then
        local name = args[2]
        local result, err = pcall(servers.remove, name)
        if result then
            info(cformat("Server removed: <yellow>%s<reset>", name))
        else
            error(err)
        end
    else
        info("USAGE: /remove_server <name: String>")
    end
end)
alias.add("^(?:/quit|/q)$", blight.quit)
alias.add("^/help.*$", function(m)
    local args = get_args(m[1])
    if #args > 1 then
        local name = args[2]
        blight.show_help(name, true)
    else
        blight.show_help("help", true)
    end
end)

-- Search
alias.add("^(?:/search|/s ).*$", function(m)
    local args = get_args(m[1])
    if #args == 1 then
        info("USAGE: /search <regex>", "USAGE: /s <regex>")
    else
        search.search(args[2])
    end
end)

alias.add("^(?:/console|/bg)$", blight.show_console)
