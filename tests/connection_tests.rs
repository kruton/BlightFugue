use blightfugue::RuntimeConfig;
use common::{join_blightfugue, Server};

mod common;

#[test]
fn test_connect() {
    let mut server = Server::bind(0);

    println!("Test server running at: {}", server.local_addr);
    let mut rt = RuntimeConfig::default();
    rt.headless_mode = true;
    rt.eval = Some(include_str!("common/quit_on_disconnect.lua").to_string());
    rt.connect = Some(format!("{}", server.local_addr));
    rt.integration_test = true;
    let handle = common::start_blightfugue(rt);

    let connection = server.listen();
    assert!(connection.is_ok());
    let connection = connection.unwrap();
    assert!(connection.stream.is_some());
    connection.close();
    join_blightfugue(handle)
}

#[test]
fn test_connect_world() {
    let mut server = Server::bind(0);

    println!(
        "Test server running at: {} {}",
        server.local_addr.ip(),
        server.local_addr.port()
    );
    let mut rt = RuntimeConfig::default();
    rt.headless_mode = true;
    rt.integration_test = true;
    rt.eval = Some(format!(
        include_str!("connect_world.lua"),
        server.local_addr.ip(),
        server.local_addr.port()
    ));
    let handle = common::start_blightfugue(rt);

    let connection = server.listen();
    assert!(connection.is_ok());
    let connection = connection.unwrap();
    assert!(connection.stream.is_some());
    connection.close();
    join_blightfugue(handle);
}

#[test]
fn test_reconnect_world() {
    let server = Server::bind(0);

    let mut rt = RuntimeConfig::default();
    rt.headless_mode = true;
    rt.integration_test = true;
    rt.connect = Some(server.local_addr.to_string());
    rt.script = Some("tests/test_reconnect.lua".to_string());
    join_blightfugue(common::start_blightfugue(rt))
}

#[test]
fn test_is_connected() {
    let server = Server::bind(0);

    let mut rt = RuntimeConfig::default();
    rt.headless_mode = true;
    rt.integration_test = true;
    rt.connect = Some(server.local_addr.to_string());
    rt.script = Some("tests/is_connected.lua".to_string());
    join_blightfugue(common::start_blightfugue(rt))
}

#[test]
fn test_multi_world_connect() {
    let mut server_a = Server::bind(0);
    let mut server_b = Server::bind(0);

    let lua_script = format!(
        r#"
mud.connect("{ip_a}", {port_a}, false, false, "world_a")

local a_connected = false
local b_connected = false

local check_timer
check_timer = timer.add(0.05, 0, function()
    if mud.is_connected("world_a") and not b_connected then
        a_connected = true
        b_connected = true
        mud.connect("{ip_b}", {port_b}, false, false, "world_b")
    elseif a_connected and mud.is_connected("world_b") then
        timer.remove(check_timer)
        assert(mud.is_connected("world_a") == true, "world_a should still be connected")
        assert(mud.is_connected("world_b") == true, "world_b should be connected")
        assert(blight.active_world() == "world_b", "world_b should be active")
        blight.switch_world("world_a")
        timer.add(0.05, 1, function()
            assert(blight.active_world() == "world_a", "world_a should now be active")
            blight.quit()
        end)
    end
end)
"#,
        ip_a = server_a.local_addr.ip(),
        port_a = server_a.local_addr.port(),
        ip_b = server_b.local_addr.ip(),
        port_b = server_b.local_addr.port(),
    );

    let mut rt = RuntimeConfig::default();
    rt.headless_mode = true;
    rt.integration_test = true;
    rt.eval = Some(lua_script);
    let handle = common::start_blightfugue(rt);

    let conn_a = server_a.listen();
    assert!(conn_a.is_ok());
    let conn_a = conn_a.unwrap();
    assert!(conn_a.stream.is_some());

    let conn_b = server_b.listen();
    assert!(conn_b.is_ok());
    let conn_b = conn_b.unwrap();
    assert!(conn_b.stream.is_some());

    join_blightfugue(handle);
}

#[test]
fn background_world_receives_protocol_reply() {
    use std::time::Duration;

    let mut server_a = Server::bind(0);
    let mut server_b = Server::bind(0);
    let mut rt = RuntimeConfig::default();
    rt.headless_mode = true;
    rt.integration_test = true;
    rt.eval = Some(format!(
        r#"
        mud.on_connect(function(_, _, info)
            if info.name == "a" then
                mud.connect("127.0.0.1", {port_b}, false, false, "b")
            else
                mud.send_to("a", "ready")
            end
        end)
        mud.add_output_listener(function(line)
            if line:line():find("review_done") then blight.quit() end
        end)
        timer.add(3, 1, function() blight.quit() end)
        mud.connect("127.0.0.1", {port_a}, false, false, "a")
    "#,
        port_a = server_a.local_addr.port(),
        port_b = server_b.local_addr.port(),
    ));
    let handle = common::start_blightfugue(rt);
    let mut a = server_a.listen().unwrap();
    let mut b = server_b.listen().unwrap();
    assert!(a.recv_string().contains("ready"));
    // Ask the background connection for its terminal type.
    a.send(&[255, 253, 24, 255, 250, 24, 1, 255, 240]);
    a.stream
        .as_ref()
        .unwrap()
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let mut reply = Vec::new();
    loop {
        let data = a.recv();
        if data.is_empty() {
            break;
        }
        reply.extend(data);
        if reply.windows(2).any(|w| w == [255, 240]) {
            break;
        }
    }
    b.stream
        .as_ref()
        .unwrap()
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let wrong_world_reply = b.recv();
    a.send(b"review_done\r\n");
    join_blightfugue(handle);
    assert!(
        reply.windows(4).any(|w| w == [255, 250, 24, 0]),
        "missing TTYPE reply: {reply:?}"
    );
    assert!(
        wrong_world_reply.is_empty(),
        "reply leaked to active world: {wrong_world_reply:?}"
    );
}

#[test]
fn dc_closes_connected_world_and_returns_to_console_in_opening_order() {
    let server_a = Server::bind(0);
    let server_b = Server::bind(0);
    let mut rt = RuntimeConfig::default();
    rt.headless_mode = true;
    rt.integration_test = true;
    rt.eval = Some(format!(
        r#"
        local stage = 0
        mud.connect("127.0.0.1", {port_a}, false, false, "a")
        timer.add(0.05, 0, function()
            if stage == 0 and mud.is_connected("a") then
                stage = 1
                mud.connect("127.0.0.1", {port_b}, false, false, "b")
            elseif stage == 1 and mud.is_connected("b") then
                stage = 2
                mud.disconnect(nil, true)
            elseif stage == 2 and blight.active_world() == nil then
                assert(mud.is_connected("a"))
                assert(#blight.worlds() == 1, "dc should remove b")
                blight.quit()
            end
        end)
        timer.add(5, 1, function() error("dc did not close the world") end)
    "#,
        port_a = server_a.local_addr.port(),
        port_b = server_b.local_addr.port()
    ));
    join_blightfugue(common::start_blightfugue(rt));
}

fn expect(connection: &mut common::server::Connection, text: &str) {
    use std::io::Read;
    let mut data = vec![0; text.len()];
    connection
        .stream
        .as_mut()
        .unwrap()
        .read_exact(&mut data)
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&data), text);
}

#[test]
fn world_commands_keep_background_connections_and_route_sends() {
    let mut a = Server::bind(0);
    let mut b = Server::bind(0);
    let rt = RuntimeConfig {
        headless_mode: true,
        integration_test: true,
        no_update_check: true,
        eval: Some(format!(
            r#"
            trigger.add("^received$", {{}}, function() blight.quit() end)
            local b = "127.0.0.1:{port_b}"
            local stage = 0
            timer.add(5, 1, function() error("world commands stalled at " .. stage) end)
            timer.add(0.05, 0, function()
                if stage == 0 and mud.is_connected("a") then
                    stage = 1
                    mud.input("/world -b 127.0.0.1 {port_b}")
                elseif stage == 1 and mud.is_connected(b) then
                    assert(blight.active_world() == "a")
                    stage = 2
                    mud.input("/send -w" .. b .. " hello  there")
                    mud.input("/world " .. b)
                elseif stage == 2 and blight.active_world() == b then
                    assert(#blight.worlds() == 2)
                    stage = 3
                    mud.input("/bg")
                elseif stage == 3 and not blight.active_world() then
                    stage = 4
                    mud.input("/fg a")
                elseif stage == 4 and blight.active_world() == "a" then
                    assert(mud.is_connected(b))
                    mud.input("/send -W done")
                    stage = 5
                end
            end)
            mud.connect("127.0.0.1", {port_a}, false, false, "a")
            "#,
            port_a = a.local_addr.port(),
            port_b = b.local_addr.port(),
        )),
        ..Default::default()
    };
    let handle = common::start_blightfugue(rt);
    let mut a = a.listen().unwrap();
    let mut b = b.listen().unwrap();
    expect(&mut a, "done\r\n");
    expect(&mut b, "hello  there\r\ndone\r\n");
    a.send(b"received\r\n");
    join_blightfugue(handle);
}

#[test]
fn background_trigger_can_address_source_foreground_and_explicit_world() {
    let mut a = Server::bind(0);
    let mut b = Server::bind(0);
    let rt = RuntimeConfig {
        headless_mode: true,
        integration_test: true,
        no_update_check: true,
        eval: Some(format!(
            r#"
            timer.add(5, 1, function() error("missing reply") end)
            mud.on_connect(function(_, _, info)
                if info.name == "a" then
                    mud.connect("127.0.0.1", {port_b}, false, false, "b")
                else
                    mud.send_to("a", "ready")
                end
            end)
            trigger.add("^question$", {{}}, function()
                assert(blight.current_world() == "a" and blight.active_world() == "b")
                mud.send("source")
                blight.with_foreground(function()
                    mud.send("visible")
                    mud.send_to("a", "explicit")
                end)
                timer.add(0.05, 1, function() mud.send("delayed") end)
                mud.input("answer", "b")
            end)
            alias.add("^answer$", function() mud.send("alias-" .. blight.current_world()) end)
            trigger.add("^done$", {{}}, function() blight.quit() end)
            mud.connect("127.0.0.1", {port_a}, false, false, "a")
            "#,
            port_a = a.local_addr.port(),
            port_b = b.local_addr.port(),
        )),
        ..Default::default()
    };
    let handle = common::start_blightfugue(rt);
    let mut source = a.listen().unwrap();
    let mut foreground = b.listen().unwrap();
    expect(&mut source, "ready\r\n");
    source.send(b"question\r\n");
    expect(&mut source, "source\r\nexplicit\r\ndelayed\r\n");
    expect(&mut foreground, "visible\r\nalias-b\r\n");
    foreground.send(b"done\r\n");
    join_blightfugue(handle);
}
