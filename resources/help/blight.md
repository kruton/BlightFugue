# The blight module

Exposes methods to print to BlightFugue's output area and bind keys.

##

***blight.output(str...)***
Prints output to the screen. Also aliased as `print()`.

- `str...`  The string(s) to output.
 
```lua
-- Standard printing
blight.output("A", "nice", "message")

-- Color printing
blight.output(C_RED .. "Red message" .. C_RESET);
blight.output(C_BWHITE .. BG_BLUE .. "White text with blue background" .. C_RESET);

-- Lua's print()
print("Another", BG_BLUE .. "nice" .. C_RESET, "message")
```
For a list of available colors se `/help colors`

##

***blight.terminal_dimensions() -> width, height***
Gets the current terminal dimensions (these can change on window resize).
```lua
width, height = blight.terminal_dimensions()
```

##

***blight.on_dimensions_change(callback: function(width: int, height: int) -> nil)***
Registers a callback function to be called when the terminal dimensions change.
The callback function will receive the updated terminal width and height as
arguments.

```lua
blight.on_dimensions_change(function (width, height)
    print("Terminal is now ".. width .. "x".. height)
end)
```

##

***blight.is_reader_mode() -> bool***
Returns true or false depending on if reader mode is enabled or not.

##

***blight.version() -> name, version***
Returns BlightFugue name and version in string format

##

***blight.config_dir() -> Path***
Returns BlightFugue's config directory path on the current system

##

***blight.history_capacity([capacity]) -> int***
Get or set the scrollback buffer capacity. When called without arguments,
returns the current capacity. When called with a capacity argument, sets the
new capacity and trims excess lines if necessary.

- `capacity`  The maximum number of lines to keep in the scrollback buffer (int)
- Returns the current history capacity

```lua
-- Get current capacity
local cap = blight.history_capacity()
print("Current capacity: " .. cap)

-- Set new capacity
blight.history_capacity(5000)
```

##

***blight.data_dir() -> Path***
Returns BlightFugue's data directory path on the current system

##

***blight.show_help(subject, lock_scroll)***
Render a topic in the console. Use `"help"` for the index or a name
such as `"widgets#Output recall"` for a specific section. In widget
mode an empty name opens the browser. `ui.help(query)` opens the
search modal directly.

`blight.help_search()` builds a local index and returns a function.
Pass a query to that function to get ranked topic and section names.
An empty query lists topics in alphabetical order. Pass `true` as the
second argument for a list of records with `topic` and `description`.
Use the topic as the argument to `blight.show_help`.

```lua
local search = blight.help_search()
local hits = search("resize panes", true)
if hits[1] then
    print(hits[1].description)
    blight.show_help(hits[1].topic, true)
end
```

- `subject`     The name of the helpfile to show
- `lock_scroll` Lock scroll to top of the helpfile

##

***blight.find_backward(regex)***
Searches for a string backward from current position

- `regex`    The `regex` to search for

##

***blight.find_forward(regex)***
Searches for a string forward from current position

- `regex`    The `regex` to search for

##

***blight.on_complete(callback: function(input: string) -> [string], lock | nil)***
Allows users to insert custom tab completion logic into BlightFugue

- `callback`    The function that gets called on a `complete` event. 

The `input` argument to the callback function is the current promptline in its
entirety.  Eg. If user types `/connect bat<tab>` then `input` will contain
`/connect bat`.

The callback function should return a list of completions or `nil` if no
completions were found. The completions should be complete lines (prefix
included) and not just the suffix or completion part of the line.

The callback function may also return a boolean value 'lock'. If true any
subsequent completion functions will be omitted. This defaults to false.

You may register multiple completion callbacks, the execution order of these is
undefined however the default completion inside BlightFugue will always be
executed after custom completion functions.

All completions from custom functions and default completions will be
concatenated into a list with duplicates removed (order preserved). Subsequent
completion calls (default `tab` presses) will step through this list.

### Example
1. User types: `bat<tab>`
2. Completion functions are called returning `[batman, batgirl]`
3. `batman` is inserted into users prompt
4. User types: `<tab>`
5. `batgirl` is inserted into users prompt
6. User types: `<tab>`
7. `bat` is inserted into users prompt (back to start)
8. User types `g<tab>` (prompt is `batg`, completions are cleared)
9. Completion functions are called returning `[batgirl]`

```lua
blight.on_complete(function (input)
    if string.sub(input, 1, 4) == "kill" then
        return target_list, true
    else
        return {}
    end
end)
```

##

***blight.filter_tag_color(color)***
Filter output lines by tag color. Lines with a matching tag color will be hidden.
Pass `nil` to clear the color filter.

- `color`  The tag color string to filter on, or `nil` to clear.

##

***blight.filter_tag_key(key)***
Filter output lines by tag key. Lines with a matching tag key will be hidden.
Pass `nil` to clear the key filter.

- `key`  The tag key string to filter on, or `nil` to clear.

##

***blight.filter_tag_symbol(symbol)***
Filter output lines by tag symbol. Lines with a matching tag symbol will be hidden.
Pass `nil` to clear the symbol filter.

- `symbol`  A single-character string for the tag symbol to filter on, or `nil` to clear.

##

***blight.filter_tag_reverse([val]) -> bool***
Get or set the filter reverse flag. When `false` (default), lines matching the
filter are hidden. When `true`, lines that do *not* match the filter are hidden
(i.e. only matching lines are shown). Pass `nil` or omit to get the current
value without changing it.

- `val`  `true` to reverse filter behavior, `false` to restore default behavior.
- Returns the current value of the reverse flag.

##

***blight.filter_tag_reset()***
Clears all active tag filters, including the reverse flag.

##

***blight.quit()***
Exit BlightFugue

##

***blight.on_quit(callback)***
Registers a function to be called when blightfugue exits

- `callback`    The function to be called

##

***blight.next_world()***

***blight.previous_world()***

Cycle through open buffers in opening order, including disconnected worlds and the permanent console. Alt-Left selects the previous buffer and Alt-Right selects the next.

These functions queue a switch, just like `blight.switch_world(name)`.

***blight.show_console()*** displays the permanent client console.

***blight.next_activity()*** selects the oldest unread activity, or the previously displayed buffer if none remains.

***blight.active_world()*** reports the displayed world; ***blight.current_world()*** reports a callback's source world. Both return nil for the console. See `/help worlds` for ownership and world-scoped UI behavior.

***blight.with_world(name, callback)*** runs a callback in a specific world.

***blight.with_foreground(callback)*** runs a callback in the displayed buffer. Both helpers return the callback's results and restore the caller's context even if the callback raises an error. See `/help worlds` for examples.
