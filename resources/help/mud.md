# Mud

This module allows you to interact with the active mud. Such as capturing lines
and sending input and output.

##

***mud.send(str, options)***
Sends a command to the MUD.

- `str`     The command to send.
- `options` An optional table of options (see `Options` below)

**Options**
- `gag`         Gag echoing of what was sent in the client
- `skip_log`    Don't print the send command in the log

##

***mud.send_to(world, text[, options])***
Send literal text to the specified world. Use `mud.input(text, world)` to run aliases there.

***mud.send_bytes(bytes[, world])***
Sends bytes to the MUD

- `bytes`       A list of bytes to send

##

***mud.output(str)***
Sends a line of text as if it was received from the mud. This can be useful to
test triggers etc.

##

***mud.input(str)***
Sends a line to the client as if it was typed at the prompt (this will trigger
aliases).

##

***mud.connect(host, port[, tls, verify, name, options])***
Connect to a server

- `host`   The host
- `port`   The port
- `tls`    Tls connection? true/false *(optional)*
- `verify` Verify tls cert (default: true) *(optional)*
- `name`   Server name for identification in callbacks *(optional)*

- `options` World options from `/help worlds`. Set `background=true` to keep the displayed buffer or `false` to select the new one.

##

***mud.on_connect(callback)***
Registers a callback that is triggered when the client successfully connects to
a server.

- `callback`   A Lua function to be called upon connection. (host, port, info)

The callback receives three arguments:
- `host`   The hostname/IP connected to
- `port`   The port number
- `info`   A connection info object with additional metadata

The `info` object has the following fields:
- `info.host`        The hostname/IP connected to
- `info.port`        The port number
- `info.tls`         Boolean indicating if TLS is enabled
- `info.verify_cert` Boolean indicating if certificate verification is enabled
- `info.name`        Server name (if connecting via saved server, otherwise nil)
- `info.id`          Connection ID

```lua
mud.on_connect(function (host, port, info)
    -- Basic usage (backward compatible)
    blight.output("Connected to:", host, port)

    -- Access additional info
    if info.name then
        blight.output("Server name:", info.name)
        -- Load per-server settings here
    end
    if info.tls then
        blight.output("Connection is encrypted")
    end
end)
```

- `options` World options from `/help worlds`. Set `background=true` to keep the displayed buffer or `false` to select the new one.

##

***mud.on_connect_failed(callback)***
Registers a callback that is triggered when a connection attempt fails.

- `callback`   A Lua function to be called upon connection failure.

```lua
mud.on_connect_failed(function ()
    blight.output("Connection failed")
end)
```

##

***mud.disconnect([world [, close]])***
Disconnect from the current mud.

The optional `world` selects a world by name; omitted or nil means the current
world. With `close=true` (used by `/dc` and `/disconnect`), the buffer closes
after disconnecting if it has no unread output. Calling `/dc` on an already
disconnected world closes it even if it has unread output. Closing the active
world displays the next buffer in opening order, including the console.

Connection lookup, connection attempts, success, failure, and disconnection
messages are written to the corresponding world's buffer. A pending attempt
can be cancelled with `/dc`; it will not reopen the buffer later.

##

***mud.on_disconnect(callback)***
Registers a callback that is triggered upon disconnecting from a server.

- `callback`   A Lua function to be called upon disconnect.

```lua
mud.on_disconnect(function ()
    blight.output("Disconnected from server")
end)
```

##

***mud.is_connected([world]) -> bool***
Returns mud connection state

##

***mud.reconnect([world])***
Reconnect to the specified world or the current callback’s world.

##

***mud.add_output_listener(callback)***

This method will add a listener for mud output. All lines received from the mud
will be provided to the registered callback for processing. This is one of the
core systems in blightfugue and what's being used for the trigger system to
operate. For a general user this method should not be needed.

The provided callback will receive one argument. A line object. See `/help
line` for information about this object.

The provided line object must be returned at the end of the callback otherwise
modifications to the line will not be accounted for in later processing.

##

***mud.add_input_listener(callback)***

This method will add a listener for user input to the mud. All input lines from
the user will be sent to this callback.  This is one of the core systems in
blightfugue and what's being used for the alias system to operate. For a general
user this method should not be needed.

The provided callback will receive one argument. A line object. See `/help
line` for information about this object.

The provided line object must be returned at the end of the callback otherwise
modifications to the line will not be accounted for in later processing.

##

***mud.add_tag(tag)***
Adds a tag for the current mud in the topbar of BlightFugue after the hostname.

- `tag` The tag you want to add

```lua
mud.add_tag("GMCP")
mud.add_tag("MSDP")
-- Will display "somemud.org:4000 [GMCP][MSDP]" in the top bar of BlightFugue
```

The primary use for this function is to indicate what telnet protocols are
active for the current mud.

##

***mud.clear_tags()***
Removes all tags from the topbar of BlightFugue except for the hostname
