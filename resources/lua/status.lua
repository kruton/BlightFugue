local status = {}
ui.status = status

local function shared(opts, default)
    if not opts or not opts.scope then return default end
    assert(opts.scope == "global" or opts.scope == "world", "invalid status scope")
    return opts.scope == "global"
end

function status.get_layout(opts)
    return json.decode(blight._status("get", shared(opts, false)))
end

local function edit_layout(opts)
    return json.decode(blight._status("get", shared(opts, true)))
end

function status.layout(layout, opts)
    blight._status("layout", shared(opts, true), nil, json.encode(layout))
    if status._resize then status._resize() end
end

function status.reset(opts)
    blight._status("reset", shared(opts, true))
    if status._resize then status._resize() end
end

local function visibility(hidden, opts)
    local layout = edit_layout(opts)
    layout.hidden = hidden
    status.layout(layout, opts)
end

function status.hide(opts) visibility(true, opts) end
function status.show(opts) visibility(false, opts) end

function status.set(key, value, opts)
    if type(value) == "string" then value = {text=value} end
    blight._status("set", shared(opts, false), key, json.encode(value))
end

function status.clear(key, opts)
    blight._status("set", shared(opts, false), key)
end

function status.describe()
    return blight._status("describe", false)
end

local function find(layout, name)
    for _, row in ipairs(layout.rows) do
        for i, field in ipairs(row) do
            if field.field == name then return row, i end
        end
    end
end

local function run(command)
    local args, opts, target = {}, {}, nil
    for word in command:gmatch("%S+") do
        if word == "-w" then opts.scope = "world"
        elseif word == "--row" then target = false
        elseif target == false then target = assert(tonumber(word), "expected row number")
        else args[#args+1] = word end
    end
    local op, name = args[2], args[3]
    local layout = edit_layout(opts)
    if args[1] == "/clock" then
        local row, i = find(layout, "clock")
        if op == "off" then
            if row then table.remove(row,i) end
        else
            row = row or layout.rows[#layout.rows]
            local format = not op or op == "on"
            local clock = row[i] or {field="clock", align="right"}
            clock.format = format and "%H:%M" or table.concat(args," ",2)
            row[i or #row+1] = clock
        end
    elseif not op then
        local text = status.describe()
        return print(text ~= "" and text or "Status bar empty or hidden")
    elseif op == "fields" then
        return print("world connection host port tags tab tabs worlds more active unread log clock + custom names")
    elseif op == "layout" then
        return print(json.encode(status.get_layout()))
    elseif op == "reset" or op == "hide" or op == "show" then
        return status[op](opts)
    else
        assert(name, "Expected /status add|move|remove FIELD")
        local row,i = find(layout,name)
        local item = {field=name}
        if op == "add" then
            assert(not row, "field already present")
        elseif op == "move" or op == "remove" then
            assert(row, "unknown field")
            item = table.remove(row,i)
        else error("unknown status command") end
        if op ~= "remove" then
            assert(target ~= false, "missing row number")
            local n = target or (not row and 1)
            if n then
                assert(n >= 1 and n <= #layout.rows+1 and n%1==0, "invalid row")
                layout.rows[n] = layout.rows[n] or {}
                row = layout.rows[n]
            end
            local pos = op == "move" and assert(tonumber(args[4]),"expected position") or #row+1
            table.insert(row,pos,item)
        end
    end
    status.layout(layout, opts)
end

alias.add([[^/(?:status|clock)(?:\s.*)?$]], function(m)
    local ok,err=pcall(run,m[1])
    if not ok then print("Status error: " .. tostring(err)) end
end)
