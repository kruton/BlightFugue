# MCP 2.1

The [MUD Client Protocol](https://www.moo.mud.org/mcp/mcp2.html) lets a
MOO exchange structured messages with Lua scripts. BlightFugue handles the
handshake, quoting, authentication keys and multiline messages separately
for each world. SimpleEdit is built in. See `/help simpleedit` for editing
server documents and `/help gmcp` for the separate Telnet protocol.

## Register a package

Put this example in a startup script before connecting. A server that
advertises the example package can send `dns-org-example-notes-show`.
The callback displays the title and replies with `dns-org-example-notes-seen`.

```lua
local notes = "dns-org-example-notes"
mcp.register(notes, "1.0", "1.2", {
    show = function(fields, reply)
        if type(fields.title) ~= "string" then return end
        blight.output(fields.title)
        local ok, err = reply("seen", {title = fields.title})
        if not ok then blight.output(err) end
    end
})
```

- `mcp.register(package, min, max, handlers[, options])` advertises the
  package at the next handshake. Use version strings such as `"1.10"`.
  Handler keys are message suffixes. Use `[""]` for the bare package name.
- Startup registrations apply to all worlds. Registrations made in a world
  callback belong to that world. Pass `{scope="global"}` or `{world="home"}`
  to choose explicitly. Register each package once per scope.
- Callbacks run in the receiving world's context. Field names are lowercase.
  Values are strings or lists of lines, including blank lines. Treat them
  as untrusted input. Check types before using them.
- Save `reply` for a dialog or timer to respond to the original connection.
  It returns `false, reason` after a reconnect instead of sending a stale edit.
- By default a handler requires a compatible server advertisement.
  `{accept_unadvertised=true}` allows requests and replies from older servers
  that omit the package announcement. An incompatible version still blocks them.

## Send a message

```lua
local notes = "dns-org-example-notes"
if mcp.version(notes) then
    local ok, err = mcp.send(notes, "post", {
        title = "Shopping list",
        body = {"Tea", "", "Coffee"}
    })
    if not ok then blight.output(err) end
end
```

- `mcp.active([world])` reports whether the MCP handshake has succeeded.
- `mcp.version(package[, world])` returns the highest mutually supported
  version string or nil if the package has not been negotiated.
- `mcp.send(package, suffix[, fields[, world]])` uses the current world
  unless you supply a world name. It returns true on queuing the message
  or `false, reason` if validation or negotiation fails. Omit fields for
  a message with no arguments. Use a list for multiline text. Each string
  must fit on one line. BlightFugue supplies the data tag automatically.

Each world can receive eight unfinished messages at once. A message's
multiline values can contain up to 20,000 lines and 1 MiB in total.
Protocol messages bypass normal output triggers and logging. Remove old
handshake and SimpleEdit triggers when migrating a standalone MCP script.
