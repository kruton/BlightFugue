# Log

This module allows you to interact with the logging capabilities of BlightFugue.

##

***log.start(worldname)***
Start logging to a specified "world" name.

If a log is already started then this command has no effect. So if you choose to use this manual logging then make
sure automatic logging is disabled. See `/help logging` for more information.

- `worldname` Folder to write logs.

##

***log.stop()***
Stop logging.

## Previous output

`log.restore_output(limit)` is also available as
`history.restore_output(limit)`. Use it in a connection callback to
prepend previous session output to the world's scrollback.
See `/help restore_output` for limits and a startup example.
