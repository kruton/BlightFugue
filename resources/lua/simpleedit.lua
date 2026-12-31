local function open(doc, reply)
    if type(doc.reference) ~= "string" or doc.reference:find("%c")
        or (doc.name and type(doc.name) ~= "string")
        or (doc.type ~= "string" and doc.type ~= "string-list" and doc.type ~= "moo-code") then
        return
    end
    local text = doc.content
    if type(text) == "table" then text = table.concat(text, "\n") end
    if type(text) ~= "string" then return end
    local owner = blight.current_world()
    ui.editor({
        title="SimpleEdit · " .. (doc.name or doc.reference),
        text=text,
        language=doc.type == "moo-code" and "moo" or nil,
        save=function(body)
            if not blight.is_connected(owner) then return "Connection changed. Request a fresh copy." end
            if doc.type == "string" and body:find("\n") then return "Expected one line" end
            local lines = {}
            for line in (body .. "\n"):gmatch("([^\n]*)\n") do table.insert(lines, line) end
            local ok, err = reply("set", {reference=doc.reference, type=doc.type, content=lines})
            if not ok then return err end
        end
    })
end

-- Some MOOs send edit requests without advertising SimpleEdit.
mcp.register("dns-org-mud-moo-simpleedit", "1.0", "1.0", {content=open},
    {accept_unadvertised=true})
