# Bindings

***blight.bind(cmd, callback)***

Bind a named key to a Lua callback. Which combinations are distinct depends
on your terminal and any terminal multiplexer in use.

- Control letters such as `ctrl-a` and `ctrl-r` are case insensitive.
- Alt letters are case sensitive. `alt-H` and `alt-h` can run different callbacks.
- Use names such as `f1`, `up`, `ctrl-left`, `alt-right`, `shift-down`, `home`,
  `end`, `pageup`, `pagedown`, `backspace`, `delete`, `enter`, `tab`, `backtab`
  (Shift-Tab), and `esc`.

Crossterm decodes terminal input before it reaches Lua. Arbitrary raw escape
sequences are not supported as key bindings. Replace `\x1b[5;5~` with
`ctrl-pageup` and `\x1b[6;5~` with `ctrl-pagedown` in existing scripts.

In terminals with bracketed paste, pasting inserts text at the cursor.
Line breaks and tabs become spaces. Review the command and press Enter to
submit it. Terminals without bracketed paste can deliver pasted newlines
as individual Enter keystrokes.

```lua
blight.bind("f1", function ()
    mud.send("kick " .. target)
end)
blight.bind("ctrl-left", function ()
    blight.ui("step_word_left")
end)
```

For a filterable list with keyboard navigation and a one-line fallback, see `ui.list` in `/help widgets`.

***blight.capture_input(handler, text, cursor)***

From a foreground key binding, temporarily display a single line and handle
keystrokes in Lua. The cursor is a 1-based character position. The editor
keeps its draft and cursor while the preview is visible.

A bracketed paste calls `handler("paste", text)` once. For other input,
the handler receives a typed character or a key name such as `enter`, `esc`,
`backspace`, `tab`, `up`, `down`, or `ctrl-r`. Return new preview text and
a cursor to continue, a string alone to place it in the editor, or `nil`
to cancel. Ctrl-G always cancels. Alt bindings remain available for world
navigation. Switching worlds cancels the preview.

```lua
blight.bind("f4", function()
    blight.capture_input(function(key)
        if key == "enter" then return "look" end
        return nil
    end, "Press Enter to edit 'look'", 1)
end)
```

See `history.search` in `resources/lua/history.lua` for a complete example.

***blight.unbind(cmd)***
Is the command to use when you want to remove a binding
You can't unbind `Ctrl-c` or `Ctrl-l`

***blight.ui(cmd)***
Allows for interactions with the UI.

The following options are available for `cmd`:
- `"step_left"`         : Moves the cursor left
- `"step_right"`        : Moves the cursor right
- `"step_to_start"`     : Moves the cursor to the start of the input line
- `"step_to_end"`       : Moves cursor to the end of the input line
- `"step_word_left"`    : Moves cursor left by one word
- `"step_word_right"`   : Moves cursor right by one word
- `"delete"`            : Deletes the character before the cursor
- `"delete_right"`      : Deletes the character after the cursor
- `"delete_word_left"`  : Deletes the word after the cursor
- `"delete_word_right"` : Deletes the word before the cursor
- `"delete_to_end"`     : Deletes from the cursor to the end of the line
- `"delete_from_start"` : Deletes from the start of the input line to the cursor
- `"scroll_up"`         : Scroll output view up
- `"scroll_down"`       : Scroll output view down
- `"scroll_top"`        : Scroll output view to the top
- `"scroll_bottom"`     : Scroll the output view to the bottom
- `"complete"`          : Perform *tab-completion* on the current word

What follows is the default configuration that blightmud starts with. You can
override this as you please using `blight.unbind` and `blight.bind`

```lua
local function bind(cmd, event)
    blight.bind(cmd, function()
        blight.ui(event)
    end)
end

bind("alt-b", "step_word_left")
bind("ctrl-left", "step_word_left") -- Ctrl + left
bind("alt-f", "step_word_right")
bind("ctrl-right", "step_word_right") -- Ctrl + right
bind("alt-backspace", "delete_word_left")
bind("alt-d", "delete_word_right")
bind("ctrl-a", "step_to_start")
bind("ctrl-b", "step_left")
bind("ctrl-e", "step_to_end")
bind("ctrl-f", "step_right")
bind("ctrl-d", "delete_right")
bind("ctrl-h", "delete")
bind("ctrl-k", "delete_to_end")
bind("ctrl-u", "delete_from_start")

-- World navigation
blight.bind("alt-left", blight.previous_world)
blight.bind("alt-right", blight.next_world)
blight.bind("alt-w", blight.next_activity)

-- Scrolling
bind("home", "scroll_top")
bind("end", "scroll_bottom")
bind("pageup", "scroll_up")
bind("pagedown", "scroll_down")

-- ctrl + up/down
blight.bind("ctrl-up", search.find_up)
blight.bind("ctrl-down", search.find_down)

-- ctrl + pgup/pgdn
blight.bind("ctrl-pageup", search.find_last_input)
blight.bind("ctrl-pagedown", search.find_next_input)
blight.bind("ctrl-s", function()
    tts:stop()
end)

-- History navigation
blight.bind("ctrl-r", history.search)
blight.bind("up", history.previous_command)
blight.bind("down", history.next_command)
blight.bind("ctrl-p", history.previous_command)
blight.bind("ctrl-n", history.next_command)

-- Toggle tag rendering
blight.bind("ctrl-t", function()
    print("Toggling tags")
    blight.show_tags(not blight.show_tags())
end)
```
