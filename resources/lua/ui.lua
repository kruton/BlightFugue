local ui = {}

ui.commands = {
    "/add_plugin", "/add_server", "/addworld", "/aliases", "/bg", "/clock", "/connect",
    "/console", "/dc", "/disable_plugin", "/disconnect", "/enable_plugin", "/fg", "/help",
    "/list_servers", "/listsockets", "/listworlds", "/load", "/load_plugin", "/ls",
    "/lua", "/plugins", "/q", "/quit", "/rc", "/reconnect", "/remove_plugin",
    "/remove_server", "/s", "/search", "/send", "/set", "/settings", "/start_log",
    "/status", "/stop_log", "/switch", "/test", "/triggers", "/tts", "/tts_keypresses",
    "/tts_rate", "/unworld", "/update_plugins", "/world"
}

local function match_positions(name, query)
    local positions = {}
    if #query == 0 then return positions end
    local index = 0
    for _, code in utf8.codes(name:lower()) do
        index = index + 1
        if index > 1 and code == query[#positions + 1] then
            positions[#positions + 1] = index
            if #positions == #query then return positions end
        end
    end
end

function ui.suggest(input)
    if not input:match("^/%S*$") then return {} end
    local query, prefix = {}, input:lower()
    for _, code in utf8.codes(prefix:sub(2)) do
        query[#query + 1] = code
    end
    local results, fuzzy, highlights = {}, {}, {}
    local exact = false
    for _, name in ipairs(ui.commands) do
        if name == input then
            exact = true
        elseif not highlights[name] then
            local positions = match_positions(name, query)
            if positions then
                highlights[name] = positions
                local list = name:lower():sub(1, #prefix) == prefix and results or fuzzy
                list[#list + 1] = name
            end
        end
    end
    table.sort(results)
    if not exact then
        table.sort(fuzzy, function(a, b)
            local x, y = utf8.len(a), utf8.len(b)
            if x ~= y then return x < y end
            return a < b
        end)
        for _, name in ipairs(fuzzy) do results[#results + 1] = name end
    end
    return results, highlights
end

function ui.suggestion_key(key, index, count, navigated)
    if key == "click" then return index, true end
    if key == "outside" then return 0 end
    if navigated and (key == "enter" or key == "ctrl-j") then return index, true end
    if key == "down" then return index % count + 1 end
    if key == "up" then return (index - 2) % count + 1 end
    if key == "esc" then return 0 end
end

local function matches(commands, query, newest_first)
    local chars = {}
    for _, code in utf8.codes(query) do
        chars[#chars + 1] = string.format("\\x{%x}", code)
    end
    local pattern = regex.new(table.concat(chars, ".*"), {case_insensitive = true})
    local results, seen = {}, {}
    for i = 1, #commands do
        local cmd = commands[newest_first and (#commands + 1 - i) or i]
        if (not newest_first or not seen[cmd]) and pattern:test(cmd) then
            results[#results + 1] = cmd
            seen[cmd] = true
        end
    end
    return results
end

function ui.list(opts)
    local picker = {
        title = opts.title or "Choose", scope = opts.scope or "",
        query = opts.query or "", help = opts.help or "",
    }
    local keys, selected, closed = {}, nil, false
    local items, results, index = opts.items or {}, {}, 1

    function picker:set_items(next_items)
        items = next_items
        results = opts.search and opts.search(self.query) or matches(items, self.query, opts.newest_first)
        index = 1
    end

    function picker:on_key(name, callback) keys[name] = callback end
    function picker:on_select(callback) selected = callback end
    function picker:current() return results[index], index end
    function picker:close() closed = true end

    local function preview()
        local scope = picker.scope ~= "" and picker.scope or picker.title
        local n = math.min(index, #results)
        local label = string.format("[%s %d/%d] %s", scope, n, #results, picker.query)
        local help = picker.notice or picker.help
        local hint = help ~= "" and ("   [" .. help .. "]") or ""
        return label .. " → " .. (results[index] or "No match") .. hint, utf8.len(label) + 1, {
            title = picker.title, scope = picker.scope, query = picker.query,
            items = results, selected = n, help = help,
        }
    end

    local function handle(key, data)
        picker.notice = nil
        if key == "esc" or key == "ctrl-c" then return nil end
        if key == "focus" or key == "select" then
            local target = tonumber(data)
            if results[target] then index = target else return preview() end
            if key == "select" then key = "enter" end
        end
        if keys[key] then
            keys[key](picker)
            if closed then return nil end
        elseif key == "enter" and results[index] then
            if selected then return selected(results[index], index) end
            return results[index]
        elseif key == "wheel-up" then index = math.max(1, index - 1)
        elseif key == "wheel-down" then index = math.min(#results, index + 1)
        elseif key == "up" or key == "ctrl-p" or key == "ctrl-r" then
            local step = opts.newest_first and 1 or -1
            index = math.max(1, math.min(index + step, #results))
        elseif key == "down" or key == "ctrl-n" then
            local step = opts.newest_first and -1 or 1
            index = math.max(1, math.min(index + step, #results))
        elseif key == "home" then index = 1
        elseif key == "end" then index = math.max(1, #results)
        elseif key == "pageup" then index = math.max(1, index - 5)
        elseif key == "pagedown" then index = math.max(1, math.min(index + 5, #results))
        elseif opts.filterable ~= false then
            if key == "paste" then
                picker.query = picker.query .. data
            elseif key == "ctrl-u" then
                picker.query = ""
            elseif key == "backspace" or key == "ctrl-h" then
                local query = picker.query
                if #query > 0 then picker.query = query:sub(1, utf8.offset(query, -1) - 1) end
            elseif utf8.len(key) == 1 then
                picker.query = picker.query .. key
            else
                return preview()
            end
            picker:set_items(items)
        end
        return preview()
    end

    function picker:show()
        closed = false
        self:set_items(items)
        if opts.modal then ui._show_picker(handle,preview())
        else blight.capture_input(handle, preview()) end
    end
    return picker
end

function ui.help(query)
    local search = blight.help_search()
    local targets = {}
    local picker = ui.list({
        title="Search help", query=query, modal=true, help="Ctrl-U clear",
        search=function(text)
            local items = {}
            targets = {}
            for i,hit in ipairs(search(text, true)) do
                local label = hit.topic:gsub("#", "  ·  ", 1) .. "  —  " .. hit.description
                items[i],targets[label] = label,hit.topic
            end
            return items
        end
    })
    picker:on_select(function(label)
        blight.show_console()
        blight.show_help(targets[label], true)
    end)
    picker:show()
end

function ui.progress(opts)
    local label = assert(opts.label, "progress requires a label")
    local maximum = opts.maximum or 100
    local threshold = opts.accessibility and opts.accessibility.announce_below
    local low = false
    local bar = {}
    function bar:set(value)
        blight.widget_progress(label, value, maximum)
        if threshold then
            if value < threshold and not low then
                blight.output(string.format("%s low: %d/%d", label, value, maximum))
            end
            low = value < threshold
        end
    end
    function bar:close() blight.widget_progress(label, nil, maximum) end
    bar:set(opts.value or 0)
    return bar
end

return ui
