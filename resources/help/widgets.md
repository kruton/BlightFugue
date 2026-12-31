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

## World panes

Use `/vsplit away` for side-by-side worlds or `/hsplit away` to stack
them. See `/help worlds` for navigation and resizing.

Lua can recreate a session layout once the widget screen is open.

```lua
ui.panes.vsplit("away")
ui.panes.hsplit("console")
ui.panes.resize(40)
ui.panes.focus("up")
```

These actions are queued in order and operate on the focused pane.
`ui.panes.close()`, `ui.panes.only()` and `ui.panes.balance()` match
their slash commands. `ui.panes.list()` returns the last displayed layout
with each pane's id, world, focused flag, one-based x and y origin, and
output width and height. `ui.panes.dimensions()` returns the output width
and height for the calling world when visible. Hidden worlds use the
ordinary single-world calculation. Telnet NAWS keeps the last advertised
size while a world is hidden. `blight.terminal_dimensions()` still returns
the physical terminal size.

## Mouse

Use `/set mouse_enabled on` if your saved settings disable mouse capture.

- Click a suggestion to put it in the editor. Click outside to dismiss it.
- Click in the input line to move the cursor.
- Click a history or Lua list item to choose it.
- Use the wheel over a list to move the highlight or over output to scroll.
- Drag with the left button to highlight visible text. Release to copy
  the selection to the terminal clipboard. A drag never activates a row.

BlightFugue sends plain text using OSC 52. Your terminal and any multiplexer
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

## Lua dialogs

Use `ui.window` to build a form in the current world. A key binding, timer,
trigger or protocol handler can show it. The window captures input while
the world keeps receiving output. Switching worlds preserves the form
and the original command draft. Closing a window reveals the previous
window in that world. Reloading a world's scripts clears its dialogs.

```lua
blight.bind("f6", function()
    local form = ui.window({
        title = "Profile", width = 54,
        children = {
            ui.input({id="name", label="Display name"}),
            ui.textarea({id="bio", label="Bio"}),
            ui.checkbox({id="public", label="Public profile"}),
            ui.choice({id="color", label="Color", items={"Blue", "Green"}}),
            ui.label({id="error", label=""}),
            ui.row({
                ui.button({id="save", label="Save"}),
                ui.button({id="cancel", label="Cancel"})
            })
        }
    })
    form:on_click("save", function()
        local values = form:values()
        if not values.name:match("%S") then
            form:update("error", {label="Enter a display name"})
            form:focus("name")
            return
        end
        print("Selected " .. values.name .. " in " .. values.color)
        form:close()
    end)
    form:on_click("cancel", function() form:close() end)
    form:show()
end)
```

Use Tab and Shift-Tab to move focus. Click a control or press Enter
to activate it. Space toggles a checkbox. Arrow keys and the wheel
change choices and numbers. In a text area, Enter inserts a newline
and Up and Down move between lines. Esc, Ctrl-C or Ctrl-G dismisses
the top dialog. In reader mode, split mode and very small terminals
the input line shows the focused field. World navigation shortcuts
remain available.

### Controls

Pass a table to each constructor. Give interactive controls unique
string IDs. Use `label` for the caption, `value` for the initial value,
`visible=false` to hide a control or `enabled=false` to skip it.
Controls stack vertically. `ui.row({ ... })` arranges short controls
side by side and wraps on narrow terminals.

- `ui.label("text")`, `ui.separator()` and `ui.frame({id="group", label="Title", children={...}})`
  provide text, rules and groups. Hiding or removing a frame includes its children.
- `ui.input`, `ui.password` and `ui.textarea` edit strings. Passwords are
  masked in the terminal and accessibility tree. Lua receives the actual
  value. Avoid logging it or sending the whole form indiscriminately.
- `ui.button` fires a click. `ui.checkbox` holds a boolean.
- `ui.choice`, `ui.radio`, `ui.listbox` and `ui.menu` select one string from
  `items`. The value defaults to the first string. `ui.spinner` and
  `ui.scale` take numeric `min`, `max` and `step` (defaults 0, 100 and 1).
- `ui.datum` holds a hidden value. `ui.image` displays its text label.
  `ui.tree` displays a flat list of strings, which can include indentation.
  `ui.notebook` is a page selector. Use change callbacks to replace the
  tree items or show and hide frames for each page.

### Methods and events

- `show()`, `close()` and `focus(id)` control the window. Change its
  `title`, `width` or footer `help` and call `refresh()` to redraw.
- `add(control, parent_id)` appends a control. The parent ID is optional.
  `remove(id)` removes it. `update(id, {items={"A","B"}, value="B"})`
  changes options. `set(id, value)` changes just the value.
- `get(id)` reads a value. `values()` returns values keyed by ID.
- `on_change(id, function(value, window, event) ... end)` observes user edits.
  Programmatic updates are silent, so a server update does not echo back.
- `on_click(id, function(window, event) ... end)` handles activation.
  Buttons stay open until the callback closes the window.
- `on_event(function(event) ... end)` receives `focus`, `change`, `click`
  and `cancel` events in the owning world. Events include `type`, `window`
  and, where applicable, `id`, `value` and the one-based choice `index`.
  Calling `close()` directly does not emit a cancellation.

A protocol adapter can keep a table of windows by world and dialog ID,
map incoming data to these constructors, and translate events to replies.
BlightFugue does not negotiate a GUI protocol or evaluate server-supplied code
through this API.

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
By default switching worlds cancels a key-binding picker.
Set `modal=true` to open a world-owned list from an alias, timer or key
binding. It stays open in that world until dismissed. Supply
`search=function(query) ... end` to return ranked strings on each
edit in place of the standard filter. `list:current()` returns the
selected string and index. Set `list.notice` to replace the footer
until the next key. See `/help blight` for the help search provider.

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

## Output recall

To find and copy previous output, use Alt-R or `/recall [query]`.
The picker searches up to 2,000 recent output lines.
Ctrl-S also opens recall when speech is unavailable. Tab toggles world
and global scope, Ctrl-Y copies via OSC 52 and Enter jumps to the line
in the current tab of its world. The footer confirms the clipboard
request and resets on the next key. If pasting still gives the old text,
check that your terminal and any multiplexer allow OSC 52 clipboard writes.
In tmux, `set -s set-clipboard on` allows applications in all panes on
that server to write to the clipboard. The `external` setting blocks
application requests. Gagged and skip-log lines are excluded.
The in-memory index keeps up to 4,096 characters per line. Lua can use
`blight.recent_output(all, limit)`, `blight.jump_output(world, id)`
and `blight.copy_text(text)`.

## Recent word completion

Type at least two letters of the final word and press Tab to complete
a name or word from the current world's last 150 output lines. Tab cycles
through alternatives. Custom completion callbacks take priority.

## Activity

Alt-A or `/activity [query]` opens a searchable snapshot of worlds,
sorted by unread count. Each entry includes connection state, seconds
since the last output and a preview. Enter focuses that world.

## Multiline editing

`/edit [text]` opens a multiline draft. Alt-E starts with a copy of the
command line. Paste or type text, undo with Ctrl-Z, redo with Ctrl-Y and
Tab to Send lines. Enter inside the text inserts a newline. Each line is
sent literally to the owning world. Esc discards the copy. Scripts can
call `ui.editor({title="Notes",text="",save=function(text) ... end})`.
Return an error string from save to keep the editor open.

## Input stack

Press Ctrl-X to store a draft and its cursor in the current world. Alt-X
restores the most recent draft. Restoring over another draft swaps the two.
The stack stays in memory and clears when the world's scripts reload.

## Trigger builder

Use `/trigger [regex]` to highlight, gag, replace or send a literal reply
when a line matches. Choose Once only for a single match. Replacements
support regex captures such as `$1`. Triggers last until removed or
scripts are reloaded. Use `/triggers` to inspect them.

## Background jobs

`/repeat 2 5 look` sends look five times, two seconds apart. Count zero
repeats until cancelled. `/quote [seconds [prefix]]` opens a multiline
editor and queues each line with the literal prefix and a default
interval of half a second. No shell or file expansion is performed.
Use `/ps` to select a job to cancel or `/kill id`. Jobs stay with their
world across switches and stop at disconnect or reload.

## Watch list

`/watch Alice|pages you` adds a case-insensitive regex for all worlds.
Matches are highlighted and background matches are also printed in the
foreground with the source world. Use `/watch` to select a rule to remove
or `/unwatch pattern`. Rules are session-local.

## Keyboard presets

`/keymap bash` gives Home and End command-line movement. The Emacs
preset retains scrollback Home and End. Both add Ctrl-W to delete a
word. `/keymap vim` lets Esc start a small normal mode with h, l, 0,
$, x and i or a to resume editing. Esc again cancels those edits.
`/keymap default` restores previous bindings. `/keys [key]` lists keys
and assigns a global action for this session. Call `ui.keymap("bash")`
in startup Lua to select a preset each time.

## Paste review

`/paste` opens a multiline preview. `/paste on` automatically reviews
bracketed multiline pastes in this world. `/paste off` restores the
default single-line paste. Adjust the prefix, suffix, dot escaping and
delay before choosing Queue. A final newline is ignored. Use `/ps`
to stop a transfer.

## MOO code

`/moo [text]` opens the multiline composer with syntax colors for MOO
keywords, strings, numbers and references. It sends the lines exactly
as edited. Include any programming command and terminator your MOO
expects. Lua editors can request `language="moo"`.

## MOO inspector

`/inspect #123`, `/inspect #123.name` or `/inspect #123:verb` opens an
object and property inspector. Choose an action to request details in the
world's output. The defaults assume LambdaCore-style commands and your
usual server permissions. Customize them by adding entries to
`ui.object_actions`, for example
`table.insert(ui.object_actions,{label="Copy",run=function(ref, form) blight.copy_text(ref) form:close() end})`.

In widget mode click an underlined #123 reference in output to open the
inspector in that pane’s world. Drag to copy without activating it.

## MCP SimpleEdit

On a server offering MCP 2.1, BlightFugue negotiates SimpleEdit 1.0.
See `/help mcp` for the Lua API used by this package.
A server edit request opens a document in its world. Tab to Save and
press Enter to submit changes, or cancel with Esc. Saving a string
requires a single line. MOO code receives syntax highlighting.

Nothing is submitted until you save. Reconnecting invalidates outstanding
edits. Request another copy from the server before saving again.

## Lua workflow controls

The following helpers use the calling world's context. Call them from
a key binding or alias. See `/help context` for background callbacks.

- `ui.activity(query)` and `ui.recall(query)` open searchable lists.
  Omit the query to start unfiltered. `ui.complete_words(input)` returns
  complete draft strings. `ui.push_input()` and `ui.pop_input()` manage drafts.
- `ui.compose(text, "moo")` opens the code composer. Omit the language
  for plain text. `ui.paste(text)` opens paste review and
  `ui.inspect("#42")` opens object actions.
- `ui.trigger_form(pattern)` opens the trigger builder. `ui.watch(pattern)`
  registers a global watch. Pass an empty string to manage existing watches.
- `ui.jobs()` opens the job list. `ui.schedule(seconds, lines, count)`
  returns a job ID or nil and an error. The interval must be between
  0.05 and 86,400 seconds. The default sends each line once. A count
  cycles through the list for that many sends, with zero repeating
  until cancelled. `ui.kill(id)` returns whether it cancelled a job.

```lua
blight.bind("f6", function()
    local id, err = ui.schedule(1, {"look", "score"})
    if not id then print(err) end
end)
```
