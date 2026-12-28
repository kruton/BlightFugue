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
By default, line breaks and tabs become spaces. Use `/paste on` for
multiline review in the current world. Review the command and press Enter to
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
- `"delete_word_left"`  : Deletes the word before the cursor
- `"delete_word_right"` : Deletes the word after the cursor
- `"delete_to_end"`     : Deletes from the cursor to the end of the line
- `"delete_from_start"` : Deletes from the start of the input line to the cursor
- `"scroll_up"`         : Scroll output view up
- `"scroll_down"`       : Scroll output view down
- `"scroll_top"`        : Scroll output view to the top
- `"scroll_bottom"`     : Scroll the output view to the bottom
- `"complete"`          : Perform *tab-completion* on the current word

## Default keys

- Alt-Left and Alt-Right cycle worlds. Alt-W visits unread activity.
  Alt-A opens the activity list. Alt-Up and Alt-Down cycle visible panes.
- Ctrl-R searches commands. Alt-R searches output. Ctrl-S stops speech
  when speech support is available and opens recall otherwise.
- Up or Ctrl-P goes back in history. Down or Ctrl-N goes forward.
  In an open suggestion popup, Up and Down move the selection.
- Ctrl-A and Ctrl-E go to the start and end of input. Ctrl-B and Ctrl-F
  move one character. Alt-B and Alt-F or Ctrl-Left and Ctrl-Right move by word.
- Ctrl-H and Ctrl-D delete left and right. Alt-Backspace and Alt-D
  delete a word. Ctrl-U and Ctrl-K delete to the start and end.
- Ctrl-X stashes the draft. Alt-X restores it. Alt-E edits a multiline copy.
- Home and End jump to the top and bottom of scrollback. PageUp and
  PageDown scroll. Ctrl-Up and Ctrl-Down repeat an output search.
  Ctrl-PageUp and Ctrl-PageDown locate earlier and later input.
- Tab completes a command or recent word. Ctrl-T toggles tags,
  Ctrl-L redraws the screen and Ctrl-C requests quit outside dialogs.

Use `/keys` to assign an action and `/keymap` to select a preset.
See `/help keys` for the available layouts. In Lua, use
`blight.bind("f2", ui.activity, {scope="global"})` for all worlds or
`{world="home"}` for one. Local bindings take priority.
