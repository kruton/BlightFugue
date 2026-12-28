# Multiple connections

Use `/world` to open a saved server or return to its buffer. Other connections keep running in the background. Try the following commands with your own hosts and ports.

```
/addworld home example.org 4000
/addworld away example.net 5000 tls
/world home
/world -b away
/listsockets
/send -waway look
/fg away
```

## Choosing a world

- `/world name` selects an open buffer, connects a saved server, or reopens a disconnected buffer. `/world host port [tls [verify]]` opens a direct connection. Direct buffers use `host:port` with brackets around IPv6 addresses.
- `/connect name` uses the saved definition. Both commands accept `-b` to keep the current display and `-f` to select the destination. Repeating a pending or connected request reuses the buffer. `/reconnect [world]` starts a fresh attempt.
- `/fg name` or `/switch name` displays an existing buffer without connecting. Use `/fg -<` and `/fg ->` or Alt-Left and Alt-Right to cycle in opening order. The permanent console is included. Use `/bg`, `/fg -n`, or `/console` to display it.
- Alt-W (Esc then w) selects the oldest unread activity. With no unread buffers it returns to the most recently visited buffer that is still open.
- `/listsockets` or `/world` lists open buffers, IDs, connection state, and unread counts. `/listworlds` lists saved definitions. `/addworld` and `/unworld` are aliases for `/add_server` and `/remove_server`.
- `/send text` sends literal text to the current world. `/send -wname text` targets one world and `/send -W text` broadcasts to every connected world.
- `/dc [world]` cancels pending attempts and retries. Unread output keeps the buffer open. Calling `/dc` on an already disconnected buffer discards it, including unread output. A command typed while disconnected stays in the editor until you submit it again.

Each world retains its draft, cursor, prompt mask, command recall, tabs, scroll position, status fields, tags, codec, protocol negotiation, and log. New worlds inherit the console's startup layout. The unread field counts each unread line once across tabs. Displaying a page acknowledges only that page.

## Reader mode

With `/set reader_mode on`, scrollback and search follow one continuous transcript. Switching worlds appends a world label, streams unread output from the selected tab, and shows a fresh prompt if one arrived in the background. Lines count as read when streamed. Your draft and cursor still follow the world. Use `/set reader_mode off` to return to the active world’s separate display.

## World panes

In widget mode, start in `home` and try the following layout.

```
/vsplit away
/hsplit console
```

This leaves home on the left, away at the top right and the console at
the bottom right. Each split focuses the new pane. An open world reuses
its buffer, including when disconnected. A saved world without a buffer
connects automatically. Selecting a world already on screen focuses its
pane. Other world switches replace just the focused pane.

- `/panes` lists visible panes and their output sizes.
- Click a pane, use Alt-Up or Alt-Down, or run `/pane prev` or `/pane next`.
- Move by direction with `/pane left`, `/pane right`, `/pane up` or `/pane down`.
- Drag a divider or run `/pane resize 60` to give the focused pane 60%
  of its immediate split. Use `/pane balance` to reset all ratios.
- `/pane close` hides the focused pane. `/pane only` hides the other panes.
  Both leave connections running.

The focused pane (◆) owns the editor and status bar. Other panes (◇)
keep receiving output and retain unread activity until focused. The
mouse wheel scrolls the pane under the pointer without moving focus.
A text selection stays inside the pane where the drag started.

Each pane needs at least 20 columns and 5 rows. If the terminal shrinks
too far, only the focused world appears until there is room again.
Reader and split modes also use one display. Switch back to widget mode
to restore the layout. Layouts persist only when explicitly saved with `/session save`.

## Which world does Lua use?

`blight.active_world()` reports the foreground buffer. `blight.current_world()` reports the destination of an implicit command. Each returns `nil` for the console.

- Typed commands, key bindings and keyboard completion run in the displayed buffer.
- An alias runs where its input was sent. Triggers, protocol handlers and connection callbacks run in the originating world, even for globally registered listeners.
- Timers and tasks created in a world keep that world across switches and yields. A global timer or task uses the foreground at execution time. Use `{scope="global"}` as the fourth argument to `timer.add`, or use `tasks.spawn_global`.
- An explicit destination takes precedence. `mud.send_to(name, text)` sends directly. `mud.input(text, name)` also runs aliases in the target. `mud.output(text)` injects local output in the current world.
- `blight.switch_world(name)` queues a display change. The current callback keeps its context. Use `blight.with_world(name, fn)` or `blight.with_foreground(fn)` to change context immediately for a block. Both restore the caller's context on return or error.
- Connections started by a background callback stay in the background by default. Override this with `servers.connect(name, false)` or the `background` option of `mud.connect`.

For example, a global trigger can reply to the server that sent a question and display a notice in the foreground.

```lua
trigger.add("^Ready to continue[?]$", {}, function()
    local source = blight.current_world()
    if not source then return end
    mud.send("yes")
    blight.with_foreground(function()
        blight.output("Answered " .. source)
    end)
end)
```

`blight.worlds()` lists open server buffers in opening order, excluding the console. Each entry includes `name`, `id`, `stored_server_name`, `active`, `connected`, `pending`, `retrying`, `unread`, and, when output exists, `latest` and `last_output` (Unix time). Select a world by name or by its runtime ID converted to a string. Names take precedence. Colliding saved and direct connections receive distinct selectors.

## Script ownership

There is one shared Lua runtime. Startup configuration runs globally. A script loaded with `/load` in a world inherits that world. Global aliases, triggers, and callbacks still work. Registrations created by a world's associated script belong to that world. World aliases take precedence over global user aliases; core commands remain available. Both global and local triggers run. Local key bindings override global bindings. Listener registrations accept an optional `{scope="global"}` or `{world="selector"}` table. Alias options are their third argument; trigger ownership options are part of the existing options table. Timer options are their fourth argument. `tasks.spawn_global()` explicitly creates a global task.

Owned timers/tasks survive disconnects. Closing a buffer or `script.reload_world(world)` removes that world's registrations, timers, tasks, and module cache. A world script loads once, before its first connection attempt. A failed load removes partial registrations and aborts that attempt. `script.reset()` reloads the global runtime/configuration and all open associated scripts while preserving connections and histories.

`store.session_*` and `store.disk_*` remain shared. `store.world_read/write` retain isolated memory until the buffer closes; `store.world_disk_read/write` persist by world identity. Associated scripts use `require` with a separate module cache per world. Avoid storing world-specific state in ordinary global variables.

## Saved options

Use `servers.set_options(name, options)` before opening the definition, or supply an options table as the sixth argument to `servers.add`/`mud.connect`. `servers.connect(name)` opens a saved definition with its options.

```lua
servers.set_options("example", {
    script = "~/scripts/example/main.lua",
    reconnect = false,
    codec = "UTF-8",
    settings = {echo_input = true, save_history = true},
    notifications = "visual",
    -- protocols = {24, 31, 42, 69, 70, 201},
})
```

`reconnect` is opt-in, with delays of 1, 2, 4 seconds up to 60 seconds. Manual disconnects, script failures, and fatal TLS/configuration errors stop retries. Retrying never changes the selected buffer. Notifications can be `visual` (default), `first-activity` (a console notice), or `speech` (background speech). Explicit speech and sound calls remain available; their physical device is shared.

World settings can override `echo_input`, `last_command`, `save_history`, `smart_history`, `command_search`, `logging_enabled`, `log_timestamps`, and `keepalive_enabled`. Other settings describe the terminal or device and remain global. Up and Down recall commands from the current world. Use Ctrl-R to search and Tab to toggle World or Global results (see `/help history`). `history.previous_global_command()` and `history.next_global_command()` navigate the explicit global history.

## Session snapshots

Use `/session save` to write one local snapshot. This stores connection
addresses, the pane layout, focus, unmasked world drafts and up to 200
recent output lines per world in plain text in the data directory's
`session.json`. Exclude private drafts and output before saving.
The console, dialog contents, tabs and running jobs are not saved.

Run `/session restore` from a fresh console to reopen those buffers.
Previously online worlds reconnect. Saved servers use their current
definitions. Direct connections reuse their stored address and TLS
settings. Nothing is submitted from a restored draft. Put
`blight.session("restore")` in startup Lua for automatic restoration.
Use `/session clear` to delete the snapshot.

## Previous session output

Use `history.restore_output(100)` inside `mud.on_connect` to prepend
older output from the world's session logs. See `/help restore_output`.
