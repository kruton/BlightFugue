# Changes

This file lists some of the things that are new between the versions of
BlightFugue and upstream Blightmud. It doesn't list all new features but will always list breaking
changes where you might need to take action.

---
## Unreleased

BlightFugue is a fork of [Blightmud](https://github.com/Blightmud/Blightmud).
The executable is `blightfugue`. The Lua API retains the `blight` module.
Release builds use `~/.config/blightfugue` and `~/.local/share/blightfugue`.

- Manage multiple connections with `/world`, `/fg` and `/send`. Drafts,
  tabs, protocol state and logs belong to each world. Check `/help context`
  before migrating scripts that send data from callbacks.
- Widget mode is on by default. Choose `/set widget_mode off` for split
  mode or `/set reader_mode on` for a continuous transcript. See
  `/help panes`, `/help mouse`, `/help accessibility` and `/help dialogs`.
- Crossterm uses named keys. Replace raw escape bindings as described
  in `/help bindings`. Empty Enter sends a blank line by default.
  Use `/set last_command on` to restore command repetition.
- Search commands with Ctrl-R, output with Alt-R and help with `/help`.
  See `/help completion`, `/help keys`, `/help stack` and `/help edit`.
- Create rules with `/trigger` or `/watch`. Schedule repeated commands
  with `/repeat`, inspect jobs with `/ps` and review pastes with `/paste`.
- See `/help moo`, `/help inspect` and `/help simpleedit` for MOO tools.
- Register MCP 2.1 packages in Lua with `mcp.register`. See `/help mcp`.
- Audio is an optional build feature. See `/help audio`.

The new field layouts replace `blight.status_line` and `blight.status_height`.
See `/help status` for migration examples.

# Changes in Blightmud v5.0

## TTYPE changes

- Modifiying the MTTS value should now work as intended
- Unless manually altered Blightmud should atomatically toggle SCREEN_READER (`0x40`) in MTTS
- Introduces functions `ttype.add_option` and `ttype.rem_option`
- `ttype.set_mtts` now takes a numerical MTTS value instead of the entire payload in string form *(breaking)*

See `/help ttype` for more info

# Changes in Blightmud v4.0

## Changes to prompt handling

Due to poor user experience when playing muds that don't send telnet `GA` or
`EOR` the displaying of the prompt in split_view mode (not reader_mode) has
been re-done. The last line in the output area (line above the status bar) will
now contain what is perceived (by blightmud) as the muds prompt.

For muds that send `GA` or `EOR` this is the only place where the muds
promptline will be printed. If you don't like this it can easily be solved with
a prompt trigger:

```lua
trigger.add("^.*$", {prompt=true, gag=true}, function (_, line)
    print(line:raw())
end)
```

For muds that don't send `GA` or `EOR` the prompt will still show up in regular
output as well as on the "mud prompt line".

For muds that don't send a prompt (or end their prompt with a newline) this new
"mud prompt line" will be blank while you are playing.

## Changes to file monitoring

Due to changes in a library we utilize file the monitoring event is now less
informative. Essentially you will just get an event when a files is "touched".
There will be no way to distinguish what happened to the file.

See `/help fs`

---
# Changes in Blightmud v3.0
The `blight` module in lua has now been separated into multiple modules. You
will need to apply the following changes to your scripts.

## Blight module

- `blight:output(...)` => `blight.output(...)`
- `blight:terminal_dimension(...)` => `blight.terminal_dimension(...)`
- `blight:bind(...)` => `blight.bind(...)`
- `blight:unbind(...)` => `blight.unbind(...)`
- `blight:ui(...)` => `blight.ui(...)`
- `blight:status_height(...)` => `blight.status_height(...)`
- `blight:status_line(...)` => `blight.status_line(...)`
- `blight:version(...)` => `blight.version(...)`

## Triggers

- `blight:add_trigger(...)` => `trigger.add(...)`
- `blight:remove_trigger(id)` => `trigger.remove(id)`
- `blight:clear_triggers()` => `trigger.clear()`
- `blight:enable_trigger(id, bool)` => `trigger.get(id):set_enabled(bool)`
- `blight:gag` => `Line:gag(true)`

For more info about triggers and lines see `/help trigger` and `/help line`
There are now exists a group system for triggers for bulk trigger handling.

## Aliases

- `blight:add_alias(...)` => `alias.add(...)`
- `blight:remove_alias(id)` => `alias.remove(id)`
- `blight:clear_aliases()` => `alias.clear()`
- `blight:enable_alias(id, bool)` => `alias.get(id):set_enabled(bool)`

Just as with triggers aliases now have additional functionality through groups.
See `/help alias` for more information.

## Mud communication
- `blight:on_connect(...)` => `mud.on_connect(...)`
- `blight:on_disconnect(...)` => `mud.on_disconnect(...)`
- `blight:connect(...)` => `mud.connect(...)`
- `blight:send(...)` => `mud.send(...)`
- `blight:send_bytes(...)` => `mud.send_bytes(...)`
- `blight:user_input(...)` => `mud.input(...)`
- `blight:mud_output(...)` => `mud.output(...)`

## Logging
- `blight:start_log(...)` => `log.start(...)`
- `blight:stop_log(...)` => `log.stop(...)`

## Scripts
- `blight:load(...)` => `script.load(...)`
- `blight:reset()` => `script.reset()`

## Timers
- `blight:add_timer(...)` => `timer.add(...)`
- `blight:clear_timers()` => `timer.clear()`
- `blight:remove_timer(...)` => `timer.remove(...)`
- `blight:get_timer_ids()` => `timer.get_ids()`

## Storage
- `blight:store(...)` => `store.disk_write(...)`
- `blight:read(...)` => `store.disk_read(...)`
- `core:store(...)` => `store.session_write(...)`
- `core:read(...)` => `store.session_read(...)`

## Core
- `core:enable_protocol(...)` => `core.enable_protocol(...)`
- `core:disable_protocol(...)` => `core.disable_protocol(...)`
- `core:on_protocol_enabled(...)` => `core.on_protocol_enabled(...)`
- `core:subneg_recv(...)` => `core.subneg_recv(...)`
- `core:subneg_send(...)` => `core.subneg_send(...)`
- `core:exec(...)` => `core.exec(...)`

## TTS
- `tts:speak(...)` => `tts.speak(...)`
- `tts:speak_direct(...)` => `tts.speak_direct(...)`
- `tts:stop(...)` => `tts.stop(...)`
- `tts:enable(...)` => `tts.enable(...)`
- `tts:set_rate(...)` => `tts.set_rate(...)`
- `tts:change_rate(...)` => `tts.change_rate(...)`
- `tts:echo_keypresses(...)` => `tts.echo_keypresses(...)`
- `tts:step_back(...)` => `tts.step_back(...)`
- `tts:step_forward(...)` => `tts.step_forward(...)`
- `tts:scan_back(...)` => `tts.scan_back(...)`
- `tts:scan_forward(...)` => `tts.scan_forward(...)`
- `tts:scan_input_back(...)` => `tts.scan_input_back(...)`
- `tts:scan_input_forward(...)` => `tts.scan_input_forward(...)`
- `tts:step_begin(...)` => `tts.step_begin(...)`
- `tts:step_end(...)` => `tts.step_end(...)`

---
# Changes in Blightmud v2.0

## The GMCP module has been re-worked
All the gmcp related functionality now resides in the `gmcp` module.
It's already imported and ready to use. The following changes to your scripts will let you have a smooth transition.

`blight:on_gmcp_ready` is now referenced as `gmcp.on_ready`
`blight:register_gmcp` is now referenced as `gmcp.register`
`blight:add_gmcp_receiver` is now referenced as `gmcp.receive`
`blight:send_gmcp` is now referenced as `gmcp.send`
