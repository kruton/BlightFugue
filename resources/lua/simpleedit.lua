local package_name = "dns-org-mud-moo-simpleedit"
local sessions = {}

local clear_play = ui._clear_play
function ui._clear_play(owner)
    sessions[owner] = nil
    clear_play(owner)
end
mud.on_disconnect(function()
    local owner = blight.current_world()
    if owner then sessions[owner] = nil end
end)

local function fields(text)
    local result, pos = {}, 1
    while pos <= #text do
        local key, start = text:match("^%s*([%w_*-]+):%s*()",pos)
        if not key then break end
        key = key:lower()
        if text:sub(start,start) == '"' then
            pos = start + 1
            while pos <= #text and text:sub(pos,pos) ~= '"' do
                pos = pos + (text:sub(pos,pos) == "\\" and 2 or 1)
            end
            if pos > #text then return {} end
            result[key] = text:sub(start+1,pos-1):gsub("\\(.)","%1")
            pos = pos+1
        else
            result[key],pos = text:match("^(%S+)()",start)
            if not pos then break end
        end
    end
    return result
end

local function send(session,text)
    mud.send_to(session.owner,"#$#"..text,{gag=true,skip_log=true})
end

local function open(session,doc)
    ui.editor({
        title="SimpleEdit · "..(doc.name or doc.reference),
        text=table.concat(doc.lines,"\n"),
        language=doc.type=="moo-code" and "moo" or nil,
        save=function(body)
            if sessions[session.owner] ~= session or not blight.is_connected(session.owner) then
                return "Connection changed. Request a fresh copy."
            end
            if doc.type=="string" and body:find("\n") then return "Expected one line" end
            if body:find("[\r%z]") then return "Invalid control character" end
            local tag = blight._mcp_token()
            local ref = doc.reference:gsub('(["\\])','\\%1')
            send(session,package_name.."-set "..session.key..' reference: "'..ref..
                '" type: '..doc.type..' content*: "" _data-tag: '..tag)
            for line in (body.."\n"):gmatch("([^\n]*)\n") do
                send(session,"* "..tag.." content: "..line)
            end
            send(session,": "..tag)
        end
    })
end

function ui._mcp(line)
    local owner = blight.current_world()
    if not owner then return false end
    local name,rest = line:match("^#%$#(%S+)%s*(.*)$")
    if not name then return false end
    name = name:lower()
    if name=="mcp" then
        local offer = fields(rest)
        local low,high = tonumber(offer.version),tonumber(offer.to or offer.version)
        if not low or not high or low>2.1 or high<2.1 then return false end
        local s = {owner=owner,key=blight._mcp_token(),pending={},count=0}
        sessions[owner] = s
        send(s,"mcp authentication-key: "..s.key.." version: 2.1 to: 2.1")
        send(s,"mcp-negotiate-can "..s.key.." package: "..package_name.." min-version: 1.0 max-version: 1.0")
        send(s,"mcp-negotiate-end "..s.key)
        return true
    end
    local s = sessions[owner]
    if not s then return false end
    local token,args = rest:match("^(%S+)%s*(.*)$")
    if name=="*" or name==":" then
        if not token and name==":" and s.count==1 then token=next(s.pending) end
        local doc = s.pending[token]
        if not doc then return false end
        if name==":" then
            s.pending[token],s.count = nil,s.count-1
            if doc.lines then open(s,doc) end
        elseif doc.lines then
            local value = args:match("^content: ?(.*)$")
            if value and doc.size+#value <= 1024*1024 and #doc.lines<20000 then
                table.insert(doc.lines,value)
                doc.size = doc.size+#value
            else
                doc.lines = nil
            end
        end
        return true
    end
    if token~=s.key then return false end
    if name=="mcp-negotiate-can" or name=="mcp-negotiate-end" then return true end
    if name~=package_name.."-content" then return false end
    local doc = fields(args)
    local tag = doc["_data-tag"]
    if tag and doc.reference and not doc.reference:find("%c") and doc["content*"]
        and (doc.type=="string" or doc.type=="string-list" or doc.type=="moo-code")
        and not s.pending[tag] and s.count<8 then
        doc.lines,doc.size = {},0
        s.pending[tag],s.count = doc,s.count+1
    end
    return true
end
