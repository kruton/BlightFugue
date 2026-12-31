# Session logs

`/set logging_enabled on` starts a separate log when each world connects.
Set it before connecting. `/set logging_enabled off` disables automatic
logging on future connections. Use `/start_log name` and `/stop_log`
to start or stop the current world's log immediately. See `/help log`
for Lua controls.

Files are plain text under `$LOGDIR/<world>/<date-time>.log`. Automatic
logging uses the world buffer name. A direct connection uses its host and
port. Folder names encode punctuation such as a colon as `%3A`.
Manual logging uses the name you supply. Colors are stripped.
`/set log_timestamps on` adds a local `[HH:MM:SS]` to subsequent lines.

Logs can contain login details, private conversations and lines hidden
by triggers. Review them before sharing or restoring them.

## Restore previous output

Put this in your startup script to prepend up to 100 lines each time
you open a world with a previous log.

```lua
mud.on_connect(function()
    history.restore_output(100)
end)
```

To limit this to one world, put the callback in its associated script
or pass `{world="home"}` as the second argument to `mud.on_connect`.
For a one-time request, run `/lua history.restore_output(50)` while
viewing the world.

- The default is 100 lines. Choose 1 to 2,000. The request is queued
  for the calling world, even if another world is in front.
- BlightFugue reads the last MiB of the newest previous log in the
  world's folder. It skips the open log, blank lines and lines marked
  as input with `> `, including timestamped input. A server line using
  that same prefix is skipped too. Each line is limited to 4,096 characters.
- Restored lines go before live output in the main tab and appear in
  `/recall`. Existing timestamps stay in the text. Recall uses the log
  file's modification time. No history file is created.
- Restoring bypasses triggers, unread counters and logging. It sends
  nothing to the server. If the world has no previous log, nothing changes.
- Reconnecting to a retained buffer preserves its scrollback. The first
  request per buffer wins. A session snapshot with output already counts
  as restored. Close and reopen the buffer to start fresh.

Ctrl-R searches typed commands separately. See `/help history`.
