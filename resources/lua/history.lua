local mod = {}

local states = {}
local global = {}
local force_global = false
local function key() return force_global and global or (blight.current_world() or "\0console") end
local function get_state(name)
    name = name or key()
    if not states[name] then
        local saved
        if settings.get("save_history") then
            if name == global then
                saved = store.disk_read("__command_history")
            else
                saved = store.world_disk_read("__command_history")
            end
        end
        local commands = json.decode(saved or "[]")
        local command_set = {}
        for _, command in ipairs(commands) do command_set[command] = true end
        states[name] = {commands = commands, command_set = command_set}
    end
    return states[name]
end
local state = setmetatable({}, {
    __index = function(_, key) return get_state()[key] end,
    __newindex = function(_, key, value) get_state()[key] = value end,
})

local function reset()
    state.index = nil
    state.orig_cmd = nil
    state.search_commands = nil
    state.search_index = nil
end

function mod.search()
    local picker = ui.list({
        title = "Command history", query = prompt.get(), newest_first = true,
        scope = "World", items = state.commands, help = "Tab: scope",
    })
    local function toggle()
        local all = picker.scope == "World"
        picker.scope = all and "Global" or "World"
        picker:set_items(all and get_state(global).commands or state.commands)
    end
    picker:on_key("tab", toggle)
    picker:on_key("backtab", toggle)
    picker:on_select(function(command)
        reset()
        return command
    end)
    picker:show()
end

local function startsWith(src, pat)
    return src:find(pat, 1) == 1
end

local function find_match_up()
    if not state.search_commands then
        local command_subset = { [state.orig_cmd] = true }
        state.search_commands = {}
        for i, c in ipairs(state.commands) do
            if startsWith(c, state.orig_cmd) then
                if not command_subset[c] then
                    table.insert(state.search_commands, i)
                end
                command_subset[c] = true
            end
        end
        state.search_index = #state.search_commands
    else
        state.search_index = math.max(state.search_index - 1, 1)
    end

    if state.search_index > 0 then
        return state.search_commands[state.search_index]
    else
        return 0
    end
end

local function find_match_down()
    if state.search_index then
        state.search_index = state.search_index + 1
        if state.search_index > #state.search_commands then
            return nil
        elseif state.search_commands == nil then
            return nil
        else
            return state.search_commands[state.search_index]
        end
    end
    return nil
end

function mod.previous_command()
    if not state.orig_cmd then
        state.orig_cmd = prompt.get()
    end
    if state.orig_cmd == "" or not settings.get("command_search") then
        if not state.index then
            state.index = #state.commands
        else
            state.index = math.max(state.index - 1, 1)
        end
    else
        state.index = find_match_up()
    end
    if state.index > 0 then
        if tts.is_available() then
            tts.speak(state.commands[state.index], true)
        end
        prompt.set(state.commands[state.index])
    else
        reset()
    end
end

function mod.next_command()
    if state.orig_cmd then
        if state.orig_cmd == "" or not settings.get("command_search") then
            if state.index then
                state.index = state.index + 1
                if state.index > #state.commands then
                    state.index = nil
                end
            end
        else
            state.index = find_match_down()
        end
        if state.index then
            if tts.is_available() then
                tts.speak(state.commands[state.index], true)
            end
            prompt.set(state.commands[state.index])
        else
            if tts.is_available() then
                tts.speak(state.orig_cmd, true)
            end
            prompt.set(state.orig_cmd)
            reset()
        end
    end
end

local function write_to_disk()
    if settings.get("save_history") then
        if force_global then store.disk_write("__command_history", json.encode(state.commands))
        else store.world_disk_write("__command_history", json.encode(state.commands)) end
    end
end

blight.on_quit(function()
    for name in pairs(states) do
        if name == global then force_global = true; write_to_disk(); force_global = false
        else blight.with_world(name, write_to_disk) end
    end
end)
mud.on_disconnect(write_to_disk)
script.on_reset(write_to_disk)

local function shift_commands(new_cmd)
    if state.command_set[new_cmd] then
        for i, cmd in ipairs(state.commands) do
            if cmd == new_cmd then
                table.remove(state.commands, i)
            end
        end
    end
    table.insert(state.commands, new_cmd)
end

mud.add_input_listener(function(line)
    reset()
    if line:source() == "user" then
        local str = line:line()
        if str ~= state.commands[#state.commands] and #str > 0 then
            if settings.get("smart_history") then
                shift_commands(str)
            else
                table.insert(state.commands, str)
            end
            state.command_set[str] = true
        end
        if #state.commands > 100 then
            table.remove(state.commands, 1)
        end
    end
    write_to_disk()
    if line:source() == "user" then
        local submitted = line:line()
        force_global = true
        if #submitted > 0 and submitted ~= state.commands[#state.commands] then
            table.insert(state.commands, submitted)
            if #state.commands > 100 then table.remove(state.commands, 1) end
            state.command_set[submitted] = true
        end
        write_to_disk()
        force_global = false
    end
    return line
end)

for _, direction in ipairs({"previous", "next"}) do
    mod[direction .. "_global_command"] = function()
        force_global = true
        local ok, result = pcall(mod[direction .. "_command"])
        force_global = false
        if not ok then error(result) end
        return result
    end
end
function mod.clear_world(world) states[world] = nil end
mod.restore_output = log.restore_output
return mod
