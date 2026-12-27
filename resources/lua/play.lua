local function command(name, fn)
    table.insert(ui.commands, "/" .. name)
    alias.add("^/" .. name .. "(?: +.*)?$", function(m)
        fn(m[1]:match("^/%S+ *(.*)$"))
    end)
end

local function world() return blight.current_world() or "\0console" end
local function label(name) return name == "\0console" and "console" or name end

function ui.recall(query)
    local picker = ui.list({modal=true, title="Output recall", scope="World",
        query=query, help="Tab scope  Ctrl-Y copy"})
    local entries = {}
    local function load(all)
        picker.scope = all and "Global" or "World"
        local items = {}
        entries = {}
        for i,line in ipairs(blight.recent_output(all)) do
            local text = string.format("%d %s %s  %s",i,os.date("%H:%M",line.time),label(line.world),line.text)
            items[i],entries[text] = text,line
        end
        picker:set_items(items)
    end
    load(false)
    picker:on_key("tab",function() load(picker.scope=="World") end)
    picker:on_key("ctrl-y",function()
        local line = entries[picker:current()]
        if line then blight.copy_text(line.text) end
    end)
    picker:on_select(function(item)
        local line = entries[item]
        blight.jump_output(line.world,line.id)
    end)
    picker:show()
end
command("recall",ui.recall)
blight.bind("alt-r",ui.recall)
if not tts.is_available() then blight.bind("ctrl-s",ui.recall) end

function ui.complete_words(input)
    if input:sub(1,1) == "/" then return {} end
    local before, word = input:match("^(.-)([%w_\128-\255'-]+)$")
    if not word or utf8.len(word) < 2 then return {} end
    local items, seen = {}, {}
    for _,line in ipairs(blight.recent_output(false,150)) do
        for candidate in line.text:gmatch("[%w_\128-\255'-]+") do
            local key = candidate:lower()
            if not seen[key] and #key > #word and key:sub(1,#word) == word:lower() then
                seen[key] = true
                items[#items+1] = before .. candidate
                if #items == 40 then return items end
            end
        end
    end
    return items
end

function ui.activity(query)
    local items, names = {}, {}
    local worlds = blight.worlds()
    table.sort(worlds,function(a,b)
        if a.unread ~= b.unread then return a.unread > b.unread end
        return a.id < b.id
    end)
    for _,w in ipairs(worlds) do
        local state = w.connected and "online" or w.pending and "connecting" or w.retrying and "retrying" or "offline"
        local idle = w.last_output and string.format("%ds",math.max(0,os.time()-w.last_output)) or "—"
        local item = string.format("%s  %d unread  %s  %s  %s",w.name,w.unread,state,idle,w.latest or "")
        items[#items+1],names[item] = item,w.name
    end
    local picker = ui.list({modal=true,title="Activity",items=items,query=query,help="Enter to focus"})
    picker:on_select(function(item) blight.switch_world(names[item]) end)
    picker:show()
end
command("activity",ui.activity)
blight.bind("alt-a",ui.activity)

local states = {}
local function state()
    local key = world()
    if not states[key] then states[key] = {} end
    return states[key]
end
function ui._clear_play(key) states[key] = nil end

local function lines(text)
    local result = {}
    for line in (text:gsub("\r\n?", "\n") .. "\n"):gmatch("([^\n]*)\n") do
        result[#result+1] = line
    end
    return result
end

function ui.editor(opts)
    opts = opts or {}
    local value = opts.text or ""
    local editor = ui.window({title=opts.title or "Compose", width=100,
        help="Enter newline  Tab controls  Ctrl-Z undo  Ctrl-Y redo  Esc cancel",
        children={
            ui.textarea({id="body",label="Document",value=value,document=true}),
            ui.label({id="error",label=""}),
            ui.row({ui.button({id="save",label=opts.action or "Save"}),
                    ui.button({id="cancel",label="Cancel"})})
        }})
    editor:on_click("save",function()
        local err = opts.save(editor:get("body"))
        if err then editor:update("error",{label=err}); editor:focus("body")
        else editor:close() end
    end)
    editor:on_click("cancel",function() editor:close() end)
    editor:show()
    return editor
end

function ui.compose(text)
    return ui.editor({text=text,action="Send lines",save=function(body)
        if not blight.is_connected() then return "World is disconnected" end
        for _,line in ipairs(lines(body)) do mud.send_to(world(),line) end
    end})
end
command("edit",ui.compose)
blight.bind("alt-e",function() ui.compose(prompt.get()) end)

function ui.push_input()
    local s = state()
    s.stack = s.stack or {}
    if prompt.get()=="" then return end
    table.insert(s.stack,{text=prompt.get(),cursor=prompt.get_cursor_pos()})
    prompt.set("")
end
function ui.pop_input()
    local stack = state().stack
    if not stack or #stack==0 then return end
    local draft = table.remove(stack)
    ui.push_input()
    prompt.set(draft.text)
    prompt.set_cursor_pos(draft.cursor)
end
blight.bind("ctrl-x",ui.push_input)
blight.bind("alt-x",ui.pop_input)

function ui.trigger_form(pattern)
    local form = ui.window({title="New trigger · " .. label(world()),children={
        ui.input({id="pattern",label="Regex",value=pattern}),
        ui.choice({id="action",label="Action",items={"Highlight","Gag","Replace","Send"}}),
        ui.input({id="argument",label="Replacement or reply"}),
        ui.checkbox({id="once",label="Once only"}),
        ui.label({id="error",label=""}),
        ui.button({id="add",label="Create trigger"})
    }})
    form:on_click("add",function()
        local v = form:values()
        local ok,re = pcall(regex.new,v.pattern)
        if not ok or not re or v.pattern=="" then
            form:update("error",{label="Enter a valid regular expression"})
            return
        end
        if v.action=="Send" and (v.argument=="" or not blight.current_world()) then
            form:update("error",{label="Select a world and enter a literal command"})
            return
        end
        local owner = world()
        local t = trigger.add(re,{world=owner,gag=v.action=="Gag",count=v.once and 1 or nil},function(_,line)
            if v.action=="Send" then mud.send_to(owner,v.argument)
            elseif v.action=="Replace" then line:replace(re:replace(line:line(),v.argument))
            elseif v.action=="Highlight" then line:replace(re:replace(line:line(),"\27[1;33m$0\27[0m")) end
        end)
        form:close()
        print("Created trigger "..t.id)
    end)
    form:show()
    return form
end
command("trigger",ui.trigger_form)
