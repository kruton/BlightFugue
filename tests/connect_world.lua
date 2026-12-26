-- {0} and {1} are replaced in rust integration test
local ok, server = pcall(servers.get, "test_world")
if ok then
    servers.remove(server.name)
end
mud.input("/addworld test_world {0} {1}")
mud.input("/world test_world")
mud.on_connect(function()
    assert(blight.active_world() == "test_world")
    assert(blight.worlds()[1].stored_server_name == "test_world")
end)
mud.on_disconnect(function()
    mud.input("/unworld test_world")
    blight.quit()
end)
