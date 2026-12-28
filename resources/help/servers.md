# Servers

Save a named connection with `/addworld home example.org 4000 tls`.
Use `/world home` to connect. Add `-b` before the name to connect
in the background. See `/help worlds` for direct connections and TLS.

- `/add_server name host port [tls [verify]]` also accepts `/addworld`.
- `/listworlds`, `/list_servers` and `/ls` show saved servers in name order.
- `/unworld home` or `/remove_server home` removes the saved definition.
- `/listsockets` shows open buffers, including disconnected ones.

##

***servers.add(name, host, port[, tls, verify, options])***
Saves a server to disk. If a server with the provided name already exists
the call will error. You can catch the error using `pcall()`

- `name`    A name for the server
- `host`    The server host
- `port`    The server port
- `tls`     Is the connection TLS, boolean *(optional)*
- `verify`  Verify the tls cert, boolean (default: true) *(optional)*

##

***servers.remove(name)***
Removes named server from storage. Will error if the server doesn't exist.

- `name`    The name of the server to remove

##

***servers.get(name) -> Server***
Returns a `Server` for the named server.

- `name`    The name of the server to get
- Returns a `Server`

##

***servers.get_all() -> [Server]***
Returns all stored servers sorted by name (case-sensitive).

##

# Server
An object describing a server. It contains the following data:

```lua
Server = {
    name="The name",
    host="The host",
    port=4000,
    tls=false,
    verify_cert=true
}
```

***servers.set_options(name, options)***
Replaces optional script, settings, reconnect, codec, protocols, and notifications for this saved definition. Existing saved records remain compatible. Changes apply when opening a buffer or starting a new connection. See `/help worlds` for the options table.

***servers.connect(name[, background])***
Opens a saved definition with its configured options. `/connect <name>` uses this operation. `servers.get(name).options` returns its options.

***servers.open_world(name[, background])***
Reuses an open buffer by name or ID, falling back to the saved definition. Both functions accept `true` to stay in the background and `false` to select the destination. By default they follow the calling world's foreground or background state.
