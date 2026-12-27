local panes = {}
ui.panes = panes

function panes.list() return blight._pane("list") end
function panes.dimensions()
    local area = blight._pane("dimensions")
    if area.width then return area.width, area.height end
    local w, h = blight.terminal_dimensions()
    return w, math.max(1, h - tonumber(blight._status("reserved", false)))
end

for _, op in ipairs({"vsplit", "hsplit", "focus", "resize", "close", "balance", "only"}) do
    panes[op] = function(arg) blight._pane(op, arg and tostring(arg)) end
end

for _, op in ipairs({"vsplit", "hsplit"}) do
    table.insert(ui.commands, "/" .. op)
    alias.add("^/" .. op .. "(?: +.*)?$", function(m)
        local name = m[1]:match("^/%S+ +(.+)$")
        if name then panes[op](name) else print("Usage: /" .. op .. " <world>") end
    end)
end

table.insert(ui.commands, "/pane")
table.insert(ui.commands, "/panes")
alias.add("^/panes?(?: +.*)?$", function(m)
    local op, arg = m[1]:match("^/%S+ *(%S*) *(.*)$")
    if op == "" then
        for _, p in ipairs(panes.list()) do
            print(string.format("%s %d %s %dx%d", p.focused and "*" or " ", p.id, p.world, p.width, p.height))
        end
    elseif op == "resize" then panes.resize(arg)
    elseif op == "balance" or op == "close" or op == "only" then panes[op]()
    elseif ({left=true,right=true,up=true,down=true,next=true,prev=true})[op] then panes.focus(op)
    else print("Usage: /pane next|prev|left|right|up|down|close|only|balance|resize N") end
end)
blight.bind("alt-up", function() panes.focus("prev") end)
blight.bind("alt-down", function() panes.focus("next") end)
