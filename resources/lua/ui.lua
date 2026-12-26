local ui = {}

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
        results = matches(items, self.query, opts.newest_first)
        index = 1
    end

    function picker:on_key(name, callback) keys[name] = callback end
    function picker:on_select(callback) selected = callback end
    function picker:close() closed = true end

    local function preview()
        local scope = picker.scope ~= "" and picker.scope or picker.title
        local n = math.min(index, #results)
        local label = string.format("[%s %d/%d] %s", scope, n, #results, picker.query)
        local hint = picker.help ~= "" and ("   [" .. picker.help .. "]") or ""
        return label .. " → " .. (results[index] or "No match") .. hint, utf8.len(label) + 1, {
            title = picker.title, scope = picker.scope, query = picker.query,
            items = results, selected = n, help = picker.help,
        }
    end

    local function handle(key, data)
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
        blight.capture_input(handle, preview())
    end
    return picker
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
