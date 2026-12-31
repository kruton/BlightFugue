# The script module

Exposes methods to load and reset lua code in blightfugue.

##

***script.load(file)***
Loads a script file in the calling context. For a specific destination use `blight.with_world("home", function() script.load(path) end)`. You can also use the regular `require` command for this.

- `file`  The filename of the script to load.
 
When loading a file the Lua `package.path` will be prepended with the current
dir of this script. Eg. If you
`script.load("/home/user/scripts/mud/script.lua")` then package path will be
prepended with `"/home/user/scripts/mud/?.lua" .. package.path`.  So within
`script.lua` file you can require other lua files as needed without worrying
about the package path.

Eg.
```lua
require("module") -- To include "module.lua" from the same dir
require("submodule.module") -- To include "submodule/module.lua" from the same dir.
```

The prepended path will be removed from the lua state once `script.load`
completes. So you don't need to worry about conflicts with future loads and
paths.

##

***script.reset()***
Reloads the shared Lua environment, global configuration, and all open associated world scripts. The startup files in the configuration directory (or the file passed with `--script`) run again. Connections, scrollback, drafts, and session storage are preserved.

##

***script.on_reset(cb)***
Register a callback that will be triggered right before a `script.reset()` executes.

- `cb`  The callback function to trigger

***script.reload_world(world)***
Clears and reloads only the selected associated script and its owned registrations. Other worlds and connections keep running.

## Tips and tricks

- Try to create one *main* lua script which you load using `script.load()`.
  Additional files can be included through this file using `require`.
- Associate files with saved definitions using `servers.set_options(name, {script=path})`. They load before connecting and retain ownership across disconnects.
