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
        if line then
            blight.copy_text(line.text)
            picker.notice = "Sent to terminal clipboard"
        else
            picker.notice = "No line to copy"
        end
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
            ui.textarea({id="body",label="Document",value=value,document=true,language=opts.language}),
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

function ui.compose(text,language)
    return ui.editor({text=text,language=language,action="Send lines",save=function(body)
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

local jobs = {}
function ui.kill(id)
    if not id or not jobs[id] then return false end
    jobs[id] = nil
    timer.remove(id)
    return true
end

function ui.schedule(seconds, commands, count)
    local owner = blight.current_world()
    if not owner or not blight.is_connected(owner) then return nil,"World is disconnected" end
    if not seconds or seconds < 0.05 or seconds > 86400 or #commands==0 or
       (count and (count < 0 or count > 1000000 or count%1~=0)) then
        return nil,"Use 0.05–86400 seconds and a nonnegative integer count"
    end
    local job = {owner=owner,interval=seconds,count=count or #commands,sent=0}
    local id
    id = timer.add(seconds,job.count,function()
        if jobs[id] ~= job then return end
        if not blight.is_connected(owner) then ui.kill(id); return end
        mud.send_to(owner,commands[1 + job.sent % #commands])
        job.sent = job.sent+1
        if job.sent==job.count then jobs[id]=nil end
    end,{world=owner})
    jobs[id] = job
    return id
end
local function stop_jobs(owner)
    for id,j in pairs(jobs) do if owner==j.owner then ui.kill(id) end end
end
mud.on_disconnect(function() stop_jobs(world()) end)
local clear_play = ui._clear_play
function ui._clear_play(owner)
    stop_jobs(owner)
    clear_play(owner)
end
command("repeat",function(args)
    local seconds,count,text = args:match("^(%S+) +(%d+) +(.+)$")
    if not text then return print("Usage: /repeat seconds count command") end
    local id,err = ui.schedule(tonumber(seconds),{text},tonumber(count))
    print(err or "Started job "..tostring(id))
end)
command("quote",function(args)
    local delay,prefix = args:match("^(%S+) *(.*)$")
    ui.editor({title="Quote lines",action="Queue",save=function(text)
        local commands = lines(text)
        for i,line in ipairs(commands) do commands[i]=(prefix or "")..line end
        local id,err = ui.schedule(tonumber(delay or "0.5"),commands)
        if id then print("Started job "..id) end
        return err
    end})
end)
command("kill",function(arg)
    print(ui.kill(tonumber(arg)) and "Job cancelled" or "Unknown job")
end)
function ui.jobs()
    local items = {}
    for id,j in pairs(jobs) do
        items[#items+1] = string.format("%d  %s  %d/%s  every %gs",id,j.owner,j.sent,
            j.count==0 and "∞" or tostring(j.count),j.interval)
    end
    table.sort(items)
    local picker = ui.list({modal=true,title="Jobs",items=items,help="Enter cancels job"})
    picker:on_select(function(item) ui.kill(tonumber(item:match("^%d+"))) end)
    picker:show()
end
command("ps",ui.jobs)

local watches = {}
function ui.watch(pattern)
    if pattern=="" then
        local items = {}
        for key in pairs(watches) do items[#items+1] = key end
        table.sort(items)
        local p = ui.list({modal=true,title="Watch patterns",items=items,help="Enter removes"})
        p:on_select(function(key) watches[key]=nil end)
        return p:show()
    end
    local ok,re = pcall(regex.new,pattern,{case_insensitive=true})
    if not ok or not re then return print("Invalid watch pattern") end
    watches[pattern] = re
end
command("watch",ui.watch)
command("unwatch",function(key) watches[key]=nil end)
mud.add_output_listener(function(line)
    if line:gag() or line:prompt() then return line end
    for _,re in pairs(watches) do
        if re:test(line:line()) then
            line:replace("\27[1;33m"..(line:replacement() or line:raw()).."\27[0m")
            if blight.active_world()~=blight.current_world() then
                local name = label(world())
                blight.with_foreground(function()
                    print("[Watch "..name.."] "..line:line())
                end)
            end
            break
        end
    end
    return line
end)

local function normal_mode()
    local text,pos = prompt.get(),prompt.get_cursor_pos()
    local function handle(key)
        local n = utf8.len(text)
        if key=="h" then pos=math.max(1,pos-1)
        elseif key=="l" then pos=math.min(n+1,pos+1)
        elseif key=="0" then pos=1
        elseif key=="$" then pos=n+1
        elseif key=="x" and pos<=n then
            text=text:sub(1,utf8.offset(text,pos)-1)..text:sub(utf8.offset(text,pos+1))
        elseif key=="esc" then return nil
        elseif key=="i" or key=="a" or key=="enter" then
            prompt.set(text)
            prompt.set_cursor_pos(math.min(n+1,pos+(key=="a" and 1 or 0)))
            return nil
        end
        return "[N] "..text,pos+4
    end
    blight.capture_input(handle,handle(""))
end

local actions = {recall=ui.recall,activity=ui.activity,stash=ui.push_input,
    restore=ui.pop_input,history=history.search,normal=normal_mode,
    previous=history.previous_command,next=history.next_command}
for _,action in ipairs({"step_left","step_right","step_to_start","step_to_end",
    "step_word_left","step_word_right","delete_word_left","delete_word_right",
    "delete_to_end","delete_from_start","scroll_top","scroll_bottom"}) do
    actions[action]=function() blight.ui(action) end
end
local presets = {
    bash={home="step_to_start",["end"]="step_to_end",["ctrl-w"]="delete_word_left"},
    emacs={home="scroll_top",["end"]="scroll_bottom",["ctrl-w"]="delete_word_left",
        ["ctrl-p"]="previous",["ctrl-n"]="next",["alt-d"]="delete_word_right"},
    vim={esc="normal"}
}
local originals = {}
function ui.keymap(name)
    if name~="default" and not presets[name] then return print("Use default, bash, emacs or vim") end
    for key,previous in pairs(originals) do
        if previous then blight.bind(key,previous,{scope="global"})
        else blight.unbind(key,{scope="global"}) end
    end
    originals={}
    for key,action in pairs(presets[name] or {}) do
        originals[key]=(_scope.keys[key] or {})[false] or false
        blight.bind(key,actions[action],{scope="global"})
    end
end
command("keymap",ui.keymap)
command("keys",function(arg)
    local choices,keys = {},{}
    for key in pairs(_scope.keys) do keys[#keys+1]=key end
    for name in pairs(actions) do choices[#choices+1]=name end
    table.sort(keys)
    table.sort(choices)
    local form=ui.window({title="Global key bindings",children={
        ui.input({id="key",label="Key",value=arg}),
        ui.choice({id="action",label="Action",items=choices}),
        ui.button({id="bind",label="Bind"}),
        ui.listbox({id="keys",label="Bound",items=keys})
    }})
    form:on_click("keys",function()
        form:set("key",form:get("keys")); form:focus("action")
    end)
    form:on_click("bind",function()
        local key=form:get("key")
        if key=="" then return end
        blight.bind(key,actions[form:get("action")],{scope="global"})
        form:close()
    end)
    form:show()
end)

command("session",blight.session)

function ui.paste(text)
    local form = ui.window({title="Review paste",width=90,children={
        ui.textarea({id="body",label="Lines",document=true,value=text}),
        ui.input({id="prefix",label="Prefix"}),
        ui.input({id="suffix",label="Suffix"}),
        ui.checkbox({id="dot",label="Double leading dots"}),
        ui.spinner({id="ms",min=50,max=60000,step=50,value=250,label="Milliseconds per line"}),
        ui.label({id="error",label=""}),
        ui.row({ui.button({id="send",label="Queue"}),ui.button({id="cancel",label="Cancel"})})
    }})
    form:on_click("cancel",function() form:close() end)
    form:on_click("send",function()
        local v = form:values()
        local commands = lines(v.body)
        if #commands>1 and commands[#commands]=="" then table.remove(commands) end
        for i,line in ipairs(commands) do
            if v.dot then line=line:gsub("^%.","..") end
            commands[i]=v.prefix..line..v.suffix
        end
        local id,err=ui.schedule(v.ms/1000,commands)
        if not id then form:update("error",{label=err}); return end
        form:close()
        print("Started job "..id)
    end)
    form:show()
    return form
end
function ui._paste(text)
    if not state().preview_paste then return false end
    ui.paste(text)
    return true
end
command("paste",function(arg)
    if arg=="on" or arg=="off" then
        state().preview_paste=arg=="on"
        print("Paste review "..arg)
    else ui.paste(arg) end
end)
command("moo",function(text) ui.compose(text,"moo") end)

ui.object_actions = {
    {label="Show", command="@show %s"},
    {label="Look", command="look %s"},
    {label="Properties", command="@display %s."},
    {label="Verbs", command="@display %s:"},
    {label="List verb", command="@list %s"}
}

function ui.inspect(ref)
    local base,member = ref:match("^(#%-?%d+)(.*)$")
    local children = {
        ui.input({id="ref",label="Object",value=base or ref}),
        ui.input({id="member",label=".property or :verb",value=member or ""}),
        ui.label({id="message",label=""})
    }
    for i,action in ipairs(ui.object_actions) do
        children[#children+1] = ui.button({id="action"..i,label=action.label})
    end
    local form = ui.window({title="MOO inspector",children=children})
    for i,action in ipairs(ui.object_actions) do
        form:on_click("action"..i,function()
            local obj,field = form:get("ref"),form:get("member")
            if not obj:match("^#%-?%d+$") or (field~="" and not field:match("^[.:][%w_%-]+$")) then
                return form:update("message",{label="Use #123, #123.name or #123:verb"})
            end
            local target = obj..field
            if action.run then return action.run(target,form) end
            if not blight.is_connected() then return form:update("message",{label="World is disconnected"}) end
            local request = action.command:format(target)
            form:close()
            mud.send_to(world(),request)
        end)
    end
    form:show()
    return form
end
command("inspect",ui.inspect)
