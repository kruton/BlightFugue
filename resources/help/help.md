# Help

Type `/help` in widget mode to browse topics with short descriptions.
Search by task, keyboard shortcut, Lua function or slash command.
For example, try `stash unfinished command`, `Ctrl-R`, `history.restore_output`
or `/vsplit`.

Search covers descriptions, keywords, aliases, the full manual and installed
plugin READMEs. It ranks exact names, matching words and related sections
using word embeddings built locally from the help text. No download or
network connection is needed.

- Use Up, Down, PageUp and PageDown to select a result. Enter opens
  the topic or matching section in the console. Click to open a result.
- Ctrl-U clears the search. Esc or Ctrl-G dismisses the window.
- `/help ? split worlds` starts a search with a query already entered.
- `/help recall` or `/help /recall` opens that command directly.
  `/help widgets#Output recall` opens a section by heading.
- Reader and split modes show text. Use `/help help` for this index
  in any mode. Unknown topics produce ranked suggestions. Direct help
  goes to `/console`, keeping the current world connected.

## First connection

```
/addworld home example.org 4000
/world home
/world -b away.example.org 5000
/listsockets
/fg home
```

Use your own addresses. Try `/send -whome look` to send to home from
another world. Alt-Left and Alt-Right switch buffers. Alt-W jumps to
unread activity. Each world keeps its own draft and cursor.
Use `/dc` to disconnect, `/rc` to reconnect, and `/quit` or `/q` to exit.

## Find a feature

Run `/help` followed by any name below.

- **worlds**, **servers**, **activity**, **panes**, **session** cover
  connections, unread messages, splits and restoring a layout.
- **history** searches commands with Ctrl-R. **recall** searches
  received text with Alt-R. **search** locates a regex in scrollback.
- **restore_output** prepends a previous session log on connection.
- **completion**, **words**, **stack**, **edit** and **paste** cover
  slash suggestions, player names, drafts and multiline input.
- **bindings**, **keys** and **keymap** cover shortcuts and presets.
- **widgets**, **reader**, **accessibility**, **mouse**, **status**,
  **tabs**, **tags**, **scrolling** and **top_area** cover the display.
- **trigger_builder**, **watch** and **jobs** cover interactive rules,
  background notifications and queued commands.
- **moo**, **inspect** and **simpleedit** cover code editing,
  clickable object references and server-requested edits.
- **settings**, **command_line**, **logging**, **audio**, **tts**,
  **spellcheck**, **changes** and **welcome** cover setup and upgrades.

## Scripting reference

Use `/lua print(blight.current_world())` to try Lua interactively.
Use `/load path/to/script.lua` to load a file into the current scope.

- Getting started — **scripting**, **config_scripts**, **script_example**,
  **context**, **plugin**, **plugin_developer**.
- Commands and events — **alias**, **trigger**, **line**, **regex**,
  **timers**, **tasks**, **script**, **log**.
- Interface — **blight**, **dialogs**, **lists**, **progress**, **colors**,
  **prompt**, **prompt_mask**.
- Connections — **mud**, **socket**, **core**, **mcp**, **gmcp**, **msdp**,
  **mssp**, **ttype**.
- Data — **storage**, **fs**, **json**.
