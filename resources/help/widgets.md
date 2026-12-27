# Widgets

The Ratatui screen is on by default. Use `/set widget_mode off` for split
mode and `/set widget_mode on` to switch back. Reader mode takes
precedence over both. Your worlds and command drafts survive the switch.

The status bar above the editor is configurable. See `/help status`.

Press Ctrl-R to open command history. Type to filter, use Tab to switch
between World and Global, and press Enter to edit the selection. Esc or
Ctrl-G restores your draft. See `/help history` for the other keys.
Split mode, reader mode and terminals smaller than 24 columns or 8 rows
use a one-line preview. Incoming text keeps arriving behind the picker.

## Mouse

Use `/set mouse_enabled on` if your saved settings disable mouse capture.

- Click a suggestion to put it in the editor. Click outside to dismiss it.
- Click in the input line to move the cursor.
- Click a history or Lua list item to choose it.
- Use the wheel over a list to move the highlight or over output to scroll.
- Drag with the left button to highlight visible text. Release to copy
  the selection to the terminal clipboard. A drag never activates a row.

Blightmud sends plain text using OSC 52. Your terminal and any multiplexer
must allow clipboard writes. If copying is blocked, use your terminal's
selection modifier (often Shift) or `/set mouse_enabled off`.

## Command suggestions

Type `/` at the start of the input line to see matching commands. Keep
typing to narrow the list. Match letters in order, even when separated.
For example, `/ep` finds `/help` and underlines the `e` and `p`. Prefixes
come first, followed by shorter fuzzy matches.

Up and Down move the highlight without changing
your draft and wrap at either end. Tab inserts the highlighted match.
Press Tab again to cycle through completions. After moving the highlight,
Enter inserts the selected suggestion and a second Enter submits it.
Without moving the highlight, Enter submits what you typed.
Esc hides the popup until the next edit and restores Up and Down for
history. Tab also works in split and reader modes.

Add a command name alongside your alias in a startup script.

```lua
alias.add("^/homebase$", function() mud.send("recall") end)
table.insert(ui.commands, "/homebase")
```

The list is shared across worlds. To offer suggestions for one world
or for other kinds of input, wrap the Lua function in a startup script.

```lua
local defaults = ui.suggest
function ui.suggest(input)
    if blight.current_world() == "Aardwolf" and input == "go" then
        return {"go north", "go south"}
    end
    return defaults(input)
end
```

Return a list of complete drafts in display order, or nil for no
suggestions. An optional second return value maps each draft to the
one-based character positions to underline. For example,
`return {"/help"}, {["/help"] = {3, 5}}` highlights the letters in `/ep`.
Keep this function fast and free of side effects. The
editor caches results until the draft changes. Existing
`blight.on_complete` callbacks run only on Tab and take priority.

To customize popup keys, override `ui.suggestion_key(key, index, count, navigated)`.
Return a one-based selection, zero to dismiss, or nil to pass the key
through to normal bindings. Return `index, true` to insert the choice.
The `navigated` flag indicates that the user has moved the highlight.
A click passes `click` and the clicked index, or `outside` for dismissal.

## Accessibility and motion

- `/set high_contrast on` uses black, white and yellow for widget controls.
- `/set reduce_motion on` disables transitions. High contrast also disables them.
- `/set animations off` disables the short fades on the status bar and picker.
  The default build includes TachyonFX via the `animations` feature.
- On Linux, build with `cargo build --features accessibility` and use
  `/set accessibility on` in widget mode to enable the experimental Molerat
  AT-SPI bridge. It exposes the command editor, latest output, world status,
  prompt, status fields and progress bars to local assistive technology.
  While a picker is open, it exposes the filter and selectable items instead.
  A client can focus or activate an item. This setting is independent of TTS.

## Lua lists

Open a list from a foreground key binding. Returning a string from
`on_select` puts it in the editor. Returning nil restores the original draft.

```lua
blight.bind("f4", function()
    local menu = ui.list({
        title = "Travel", items = {"north", "south", "east", "west"},
        help = "Tab for shortcuts"
    })
    menu:on_key("tab", function(list)
        list:set_items({"home", "gate"})
    end)
    menu:on_select(function(item, index)
        return "go " .. item
    end)
    menu:show()
end)
```

Use Up, Down, Home, End, PageUp or PageDown to move. Typing filters the
items in order, ignoring case. Set `filterable = false` to disable typing.
Use `scope` for a second heading and `query` for an initial filter.
`newest_first = true` reads the list in reverse, removes duplicates and
makes Up step toward older entries. The selection index starts at 1 in
the filtered list. Call `list:close()` inside a key callback to cancel.
Switching worlds cancels the picker.

## Lua progress bars

Use a unique label per world. Updates target the world of the running
callback. Values must be integers from zero to the positive maximum.

```lua
local hp = ui.progress({
    label = "Health", value = 72, maximum = 100,
    accessibility = {announce_below = 25}
})
hp:set(20)
```

The optional threshold prints a message when the value first drops below
it, including an initially low value. Reaching the threshold rearms the
message. The message also works in split and reader mode. Call `hp:close()`
to remove the bar. Reloading the world's scripts clears its bars.
