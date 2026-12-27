local WORLD = "testing_world_name"

local ok, server = pcall(servers.get, WORLD)
if ok then
    servers.remove(server.name)
end


servers.add(WORLD, "0.0.0.0", 9876, false, false)

server = servers.get(WORLD)

assert(server.name == WORLD)
assert(server.host == "0.0.0.0")
assert(server.port == 9876)
assert(not server.tls)
assert(not server.verify_cert)
local names = {"testing_zulu", "testing_Alpha", "testing_mike"}
for _, name in ipairs(names) do
    servers.add(name, "localhost", 4000)
end

local lists = {}
for i = 1, 5 do
    lists[i] = servers.get_all()
end
for _, name in ipairs(names) do
    servers.remove(name)
end

for _, list in ipairs(lists) do
    assert(#list >= #names + 1)
    for i = 2, #list do
        assert(list[i-1].name < list[i].name)
    end
end

servers.remove(WORLD)
assert(not pcall(servers.get, WORLD))

blight.quit()
