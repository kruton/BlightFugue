local stacks = {}
local function current() return blight.current_world() or "\0console" end
local function top(owner)
    local stack = stacks[owner]
    return stack and stack[#stack]
end

local text = {input=true, password=true, textarea=true}
local choice = {choice=true, radio=true, listbox=true, menu=true, tree=true, notebook=true}
local number = {spinner=true, scale=true}
local static = {label=true, separator=true, frame=true, datum=true, image=true}

for _, kind in ipairs({"input", "password", "textarea", "button", "checkbox", "choice",
        "radio", "listbox", "menu", "tree", "notebook", "spinner", "scale", "datum",
        "label", "separator", "frame", "image"}) do
    ui[kind] = function(options)
        local c = {kind=kind}
        if type(options) == "string" then c.label = options
        else for k, v in pairs(options or {}) do c[k] = v end end
        return c
    end
end

function ui.row(children) return {kind="row",children=children} end

local function normalize(c)
    local k = c.kind
    if text[k] then
        c.value = tostring(c.value or "")
        if k ~= "textarea" then c.value = c.value:gsub("[\r\n]", " ") end
        c.cursor = #c.value
        if c.document then
            c.document=blight._document(c.value)
            c.current=c.value:match("[^\n]*$")
        end
    elseif choice[k] then
        c.items = c.items or {}
        local index = 1
        for i, item in ipairs(c.items) do
            assert(type(item) == "string", "choice items must be strings")
            if item == c.value then index = i end
        end
        c.index, c.value = index, c.items[index]
    elseif number[k] then
        c.min, c.max, c.step = c.min or 0, c.max or 100, c.step or 1
        assert(c.min <= c.max and c.step > 0, "invalid numeric range")
        c.value = math.max(c.min, math.min(c.max, tonumber(c.value) or c.min))
    elseif k == "checkbox" then
        c.value = not not c.value
    else
        assert(k == "button" or static[k], "unknown control")
    end
end

local function editable(c)
    return c and not static[c.kind] and c.enabled ~= false
end

local function move(c, delta)
    if choice[c.kind] then
        c.index = math.max(1, math.min(#c.items, c.index + delta))
        c.value = c.items[c.index]
    elseif number[c.kind] then
        c.value = math.max(c.min, math.min(c.max, c.value + delta * c.step))
    end
end

-- The insertion point is a UTF-8 byte boundary. Only the rendered caret uses characters.
local function edit(c, key, data)
    local s, pos = c.value, c.cursor
    local prev = (utf8.offset(s, -1, pos+1) or 1) - 1
    local nextpos = (utf8.offset(s, 2, pos+1) or (#s+1)) - 1
    local before, after = s:sub(1,pos), s:sub(pos+1)
    if key == "left" then c.cursor = prev
    elseif key == "right" then c.cursor = nextpos
    elseif key == "home" then c.cursor = #(before:match(".*\n") or "")
    elseif key == "up" or key == "down" then
        local start = #(before:match(".*\n") or "")
        local column = utf8.len(before:sub(start+1))
        local target
        if key == "up" and start > 0 then
            target = #(s:sub(1,start-1):match(".*\n") or "")
        elseif key == "down" then target = s:find("\n",pos+1,true) end
        if target then
            local line = s:sub(target+1):match("^[^\n]*")
            c.cursor = target + (utf8.offset(line,column+1) or (#line+1))-1
        end
    elseif key == "end" then c.cursor = pos + #after:match("^[^\n]*")
    elseif key == "backspace" or key == "ctrl-h" then
        c.value, c.cursor = s:sub(1,prev) .. after, prev
    elseif key == "delete" then c.value = before .. s:sub(nextpos+1)
    elseif key == "ctrl-u" then c.value, c.cursor = "", 0
    else
        local insert
        if key == "paste" then insert = c.kind == "textarea" and data or data:gsub("\n"," ")
        elseif key == "enter" and c.kind == "textarea" then insert = "\n"
        elseif utf8.len(key) == 1 then insert = key end
        if insert then c.value, c.cursor = before .. insert .. after, pos + #insert end
    end
end

local function clean(s)
    if s == nil then return "" end
    return (tostring(s):gsub("%c", " "))
end

function ui.window(opts)
    opts = opts or {}
    local owner = current()
    local win = {title=opts.title or "Dialog", width=opts.width or 60, help=opts.help}
    local controls, by_id, visible, targets = {}, {}, {}, {}
    local clicks, changes, listener, focus = {}, {}, nil, nil
    local function shown(c)
        return c.visible ~= false and c.kind ~= "datum" and (not c.parent or shown(c.parent))
    end
    local function lookup(id) return assert(by_id[id], "unknown control: " .. tostring(id)) end

    local function render()
        if top(owner) ~= win then return end
        local rows, items, selected = {}, {}, 0
        visible, targets = {}, {}
        local function row(c, label, value, display, cursor, target)
            local prev = targets[#rows] and targets[#rows].control
            local join = c.group and prev and prev.group == c.group and prev ~= c
            rows[#rows+1] = {kind=c.kind, label=label, value=value, cursor=cursor,
                enabled=editable(c), moo=c.language=="moo", document=c.document, join=join or false}
            targets[#rows] = {control=c, target=target}
            items[#rows] = display
            if focus == c and (not target or cursor or target == c.index) then selected = #rows end
        end
        for _, c in ipairs(controls) do
            if shown(c) then
                if editable(c) then visible[#visible+1] = c end
            end
        end
        if not editable(focus) or not shown(focus) then focus = visible[1] end
        for _, c in ipairs(controls) do
            if shown(c) then
                local k = c.kind
                local label = clean(c.label or c.id)
                local v = clean(c.value)
                if c.document then
                    row(c,label,c.value,clean(c.current))
                elseif text[k] then
                    local start = 0
                    for line in (c.value .. "\n"):gmatch("([^\n]*)\n") do
                        local cursor
                        if c.cursor >= start and c.cursor <= start + #line then
                            cursor = utf8.len(line:sub(1,c.cursor-start))
                        end
                        local shown = k == "password" and string.rep("•",utf8.len(line)) or clean(line)
                        row(c, label, shown, label .. ": " .. shown, cursor, start)
                        start = start + #line + 1
                    end
                elseif k == "listbox" or k == "tree" or k == "radio" or k == "menu" then
                    if #c.items == 0 then row(c,label,"",label .. " (empty)") end
                    for i, item in ipairs(c.items) do
                        local prefix = i == c.index and "● " or "○ "
                        row(c,label,clean(item),label .. "  " .. prefix .. clean(item),nil,i)
                    end
                else
                    local display = label
                    if k == "button" then display = "[ " .. label .. " ]"
                    elseif k == "checkbox" then display = (c.value and "☑ " or "☐ ") .. label
                    elseif k == "separator" then display = "────────────────"
                    elseif k == "frame" then display = "── " .. label .. " ──"
                    elseif choice[k] or number[k] then display = label .. "  ‹ " .. v .. " ›"
                    end
                    row(c,label,v,display)
                end
            end
        end
        blight._dialog(owner,{title=clean(win.title), width=win.width, controls=rows,
            scope="",query="",items=items,selected=selected,
            help=clean(win.help or "Tab focus   Enter activate   Esc cancel")})
    end

    local function emit(kind,c)
        local id = c and c.id
        local event = {type=kind,id=id,value=c and c.value,index=c and c.index,window=win}
        if listener then listener(event) end
        if kind == "click" and clicks[id] then clicks[id](win,event) end
        if kind == "change" and changes[id] then changes[id](c.value,win,event) end
    end

    function win:on_click(id,fn) clicks[id] = fn end
    function win:on_change(id,fn) changes[id] = fn end
    function win:on_event(fn) listener = fn end
    function win:get(id) return lookup(id).value end
    function win:values()
        local result = {}
        for id,c in pairs(by_id) do result[id] = c.value end
        return result
    end
    local function add(spec,parent,group)
        if spec.kind == "row" then
            local group_id = {}
            for _,child in ipairs(spec.children) do add(child,parent,group_id) end
            return
        end
        local c = {}
        for k,v in pairs(spec) do c[k] = v end
        c.parent, c.group = parent, group
        assert(c.id or static[c.kind], "interactive controls need an id")
        assert(not by_id[c.id], "duplicate control id")
        normalize(c)
        controls[#controls+1] = c
        if c.id then by_id[c.id] = c end
        for _,child in ipairs(c.children or {}) do add(child,c) end
    end
    function win:add(spec,parent_id)
        add(spec,parent_id and lookup(parent_id))
        render()
    end
    function win:remove(id)
        local c = lookup(id)
        local removed = {[c]=true}
        local keep = {}
        for _,item in ipairs(controls) do
            if removed[item] or removed[item.parent] then
                removed[item] = true
                if item.id then by_id[item.id] = nil end
                if focus == item then focus = nil end
            else keep[#keep+1] = item end
        end
        controls = keep
        render()
    end
    function win:update(id,patch)
        local c = lookup(id)
        local next_state = {}
        for k,v in pairs(c) do next_state[k] = v end
        for k,v in pairs(patch) do
            assert(k ~= "id" and k ~= "kind" and k ~= "group" and k ~= "parent"
                and k ~= "children", "control identity and layout are fixed")
            next_state[k] = v
        end
        normalize(next_state)
        if text[c.kind] and patch.value == nil then next_state.cursor = c.cursor end
        c.value = next_state.value
        for k,v in pairs(next_state) do c[k] = v end
        render()
    end
    function win:set(id,value) self:update(id,{value=value}) end
    function win:focus(id)
        local c = lookup(id)
        assert(editable(c) and shown(c),"control cannot take focus")
        focus = c
        render()
    end
    function win:show()
        local stack = stacks[owner] or {}
        stacks[owner] = stack
        for i,item in ipairs(stack) do if item == self then table.remove(stack,i); break end end
        stack[#stack+1] = self
        render()
    end
    function win:close()
        local stack = stacks[owner] or {}
        for i,item in ipairs(stack) do
            if item == self then
                table.remove(stack,i)
                if top(owner) then top(owner):refresh() else blight._dialog(owner,nil) end
                break
            end
        end
    end
    function win:refresh() render() end
    local keys = {}
    function win:on_key(key,handler) keys[key]=handler end
    function win:_key(key,data)
        if keys[key] then return keys[key](self,data) end
        if key == "esc" or key == "ctrl-c" or key == "ctrl-g" then
            self:close()
            emit("cancel")
            return
        end
        local previous = focus
        local target = (key == "focus" or key == "select") and targets[tonumber(data)]
        if target then
            if not editable(target.control) then return end
            focus = target.control
        end
        if not focus then return end
        local c, old, k = focus, focus.value, focus.kind
        local click = false
        if key == "tab" or key == "backtab" then
            for i,item in ipairs(visible) do
                if item == c then
                    focus = visible[(i-1+(key=="tab" and 1 or -1)) % #visible + 1]
                    break
                end
            end
        elseif target then
            if text[k] and target.target then
                c.cursor = (c.value:find("\n",target.target+1,true) or (#c.value+1))-1
            elseif choice[k] and target.target then
                c.index,c.value = target.target,c.items[target.target]
            end
            click = key == "select" and not text[k]
        elseif c.document then c.value,c.current = c.document:edit(key,data)
        elseif text[k] and not (key=="enter" and k~="textarea") then edit(c,key,data)
        elseif key=="left" or key=="up" or key=="wheel-up" then move(c,-1)
        elseif key=="right" or key=="down" or key=="wheel-down" then move(c,1)
        elseif key=="enter" or key==" " then click = true end
        if click and k=="checkbox" then c.value = not c.value end
        render()
        if previous ~= focus then emit("focus",focus) end
        if old ~= c.value then emit("change",c) end
        if click then emit("click",c) end
    end

    for _,c in ipairs(opts.children or {}) do win:add(c) end
    return win
end

function ui._dialog_key(key,data)
    local win = top(current())
    if win then win:_key(key,data) end
end

function ui._clear_dialogs(world) stacks[world] = nil end

-- A world-owned list can also be opened by an alias or a timer.
function ui._show_picker(handle, _, _, view)
    local owner = current()
    local stack = stacks[owner] or {}
    stacks[owner] = stack
    local page = {}
    function page:refresh() blight._dialog(owner, view) end
    function page:_key(key,data)
        local _, _, next_view = handle(key == "ctrl-g" and "esc" or key, data)
        if next_view then
            view = next_view
            if top(owner) == page then self:refresh() end
        else
            for i, item in ipairs(stack) do
                if item == page then table.remove(stack,i); break end
            end
            if top(owner) then top(owner):refresh() else blight._dialog(owner,nil) end
        end
    end
    stack[#stack+1] = page
    page:refresh()
end
