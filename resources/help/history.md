# History

## Search with Ctrl-R

Press **Ctrl-R** to search the current world's commands. Your draft becomes
the initial query. Type to narrow the matches or press Ctrl-U to clear the
query. Characters match in order, ignoring case, so `lknr` finds `look north`.

- **Tab** toggles between **World** and **Global**, keeping the query.
- **Ctrl-R** or **Up** selects an older match. **Down** selects a newer one.
- **Enter** puts the selected command in the editor. Edit it or press Enter
  again to send it to the foreground world, even for a global match.
- **Esc**, **Ctrl-G**, or **Ctrl-C** cancels and restores the draft and cursor.
  Switching worlds also ends the search.

The WidgetScreen popup or one-line preview shows the scope, match number, query, and selected command.
Each command appears once, most recent first. Both scopes use the existing
100-command histories. Outside search, Up and Down stay local to the world.

The default binding is `blight.bind("ctrl-r", history.search)`. You can bind
`history.search` to another key in your Lua configuration.

## Context aware history
If you enable the setting `command_search` then these functions will step
through commands that are prefixed with what's already written in the prompt.
If anything is written. Otherwise it will behave as normal.

##

***history.previous_command()***
Will shift the current prompt to the previous command.

##

***history.next_command()***
Will shift the current prompt to the next command.
This requires that you previously navigated up through the history.

Recall and history navigation are separate for each world. `history.previous_global_command()` and `history.next_global_command()` navigate an explicit global history. World history persists when `save_history` is enabled for that world.

## Output and drafts

- Alt-R or `/recall` searches received lines. Ctrl-Y requests a clipboard
  copy of the selected text. See `/help recall`.
- To restore earlier output from existing session logs, use
  `history.restore_output(100)` in a connection callback.
  See `/help restore_output`.
- Ctrl-X and Alt-X stash and restore the current unsubmitted draft.
  See `/help stack` and `/help edit`.
