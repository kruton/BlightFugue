require "tests.common"

local fuzzy, highlights = ui.suggest("/ep")
assert(fuzzy[1] == "/help")
assert(table.concat(highlights["/help"], ",") == "3,5")
local prefix = ui.suggest("/con")
assert(prefix[1] == "/connect" and prefix[2] == "/console")
assert(prefix[3] == "/reconnect" and prefix[4] == "/disconnect")
assert(#ui.suggest("/connect") == 0)
assert(#ui.suggest("/zzzzz") == 0)
table.insert(ui.commands, "/café")
local unicode, positions = ui.suggest("/fé")
assert(unicode[1] == "/café")
assert(table.concat(positions["/café"], ",") == "4,5")
table.remove(ui.commands)

table.insert(ui.commands, "/custom")
table.insert(ui.commands, "/custom")
assert(table.concat(ui.suggest("/cus"), ",") == "/custom")
assert(#ui.suggest("/custom") == 0)
assert(#ui.suggest("/custom arg") == 0)
assert(#ui.suggest("say /cus") == 0)
table.remove(ui.commands)
table.remove(ui.commands)

local aliases = alias.add_group()
local triggers = trigger.add_group()

script.on_reset(function ()
    blight.quit()
end)

local trigger_triggered = false
triggers:add("^trigger$", {}, function ()
    print("Trigger triggered")
    trigger_triggered = true
end)

local alias_triggered = false
aliases:add("^alias$", function ()
    print("Alias triggered")
    alias_triggered = true
end)

mud.input("/triggers")
mud.input("/aliases")
mud.input("/world")
mud.input("/switch")

mud.input("alias")
mud.output("trigger")

timer.add(1, 1, function ()
    assert(alias_triggered)
    assert(trigger_triggered)

    script.reset()
end)

assert(core.time() > 0)
assert(#core.command_line() > 0)
