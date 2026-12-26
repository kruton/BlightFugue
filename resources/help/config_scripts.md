# Config scripts

Lua files in `$CONFIGDIR` load at startup as global configuration. Use them for shared aliases, key bindings, plugins, and UI templates.

Associate a separate script with each saved server rather than resetting all scripts when a connection closes:

```lua
-- Create the definition once with /add_server, then configure it:
servers.set_options("example", {
    script = "~/scripts/example/main.lua",
    reconnect = false,
    settings = {save_history = true},
})
```

The associated file loads once when its buffer opens, before connecting. Its registrations belong to that world. For example, `~/scripts/example/main.lua` can contain:

```lua
local target = nil
alias.add("^target (.+)$", function(matches)
    target = matches[2]
    store.world_write("target", target)
end)
trigger.add("^You are ready.$", {}, function()
    if target then mud.send("attack " .. target) end
end)
blight.bind("f2", function() mud.send("look") end)
```

These callbacks keep their world's context when another buffer is displayed. Timers and tasks survive disconnects. `script.reload_world("example")` clears and reloads only that world's registrations. `script.reset()` reloads all configuration and open associated scripts; it preserves connections and scrollback.

See `/help worlds` for ownership options, per-world storage, and notification policies.
