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
