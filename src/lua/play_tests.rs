#[test]
fn play_recall_routes_by_id_and_filters_worlds() {
    let (session, reader) = session();
    let line = crate::model::Line::from("Alice says hello");
    {
        let mut wm = session.world_manager.lock().unwrap();
        wm.worlds.get_mut("b").unwrap().remember(&line);
        let mut hidden = crate::model::Line::from("hidden");
        hidden.flags.gag = true;
        wm.worlds.get_mut("b").unwrap().remember(&hidden);
        wm.active_world = "a".into();
    }
    let script = session.lua_script.lock().unwrap();
    eval(
        &script,
        Some("a"),
        "assert(#blight.recent_output()==0); ui.recall('alhe')",
    );
    script.dialog_key("tab", None);
    script.dialog_key("enter", None);
    assert!(reader
        .try_iter()
        .filter_map(|e| session.unwrap_event(e))
        .any(|(e, _)| matches!(e,Event::Recall(w,id) if w=="b" && id==line.id)));
}

#[test]
fn play_word_completion() {
    let (session, _events) = session();
    session.world_manager.lock().unwrap().active_world = "a".into();
    let script = session.lua_script.lock().unwrap();
    {
        let mut wm = session.world_manager.lock().unwrap();
        wm.worlds
            .get_mut("a")
            .unwrap()
            .remember(&crate::model::Line::from("Alice Alice tavern"));
        wm.worlds
            .get_mut("b")
            .unwrap()
            .remember(&crate::model::Line::from("Albert"));
    }
    let words = script.tab_complete_in("tell al", Some("a"));
    assert_eq!(words.get(0).unwrap(), "tell Alice");
    assert!(words.get(1).is_none());
}

#[test]
fn play_activity() {
    let (session, _events) = session();
    session.world_manager.lock().unwrap().active_world = "a".into();
    let script = session.lua_script.lock().unwrap();
    {
        let mut wm = session.world_manager.lock().unwrap();
        let line = crate::model::Line::from("recent message");
        let b = wm.worlds.get_mut("b").unwrap();
        b.remember(&line);
        b.tab_set.lock().unwrap().route_background(&line);
    }
    eval(&script, Some("a"), "ui.activity()");
    let wm = session.world_manager.lock().unwrap();
    let items = &wm.worlds["a"].dialog.as_ref().unwrap().items;
    assert!(items[0].starts_with("b  1 unread"));
    assert!(items[0].ends_with("recent message"));
}

#[test]
fn play_editor() {
    let (session, _events) = session();
    session.world_manager.lock().unwrap().active_world = "a".into();
    let script = session.lua_script.lock().unwrap();
    eval(
        &script,
        None,
        r#"ui.editor({text="hello",save=function(s) saved=s end})"#,
    );
    for k in ["enter", "界", "ctrl-z", "ctrl-y", "tab", "enter"] {
        script.dialog_key(k, None);
    }
    eval(&script, None, r#"assert(saved=="hello\n界")"#);
}

#[test]
fn play_input_stack() {
    let (session, _events) = session();
    session.world_manager.lock().unwrap().active_world = "a".into();
    let script = session.lua_script.lock().unwrap();
    eval(
        &script,
        Some("a"),
        r#"prompt.set("draft"); ui.push_input(); assert(prompt.get()=="")"#,
    );
    eval(
        &script,
        Some("b"),
        r#"ui.pop_input(); assert(prompt.get()=="")"#,
    );
    eval(
        &script,
        Some("a"),
        r#"prompt.set("second"); ui.pop_input(); assert(prompt.get()=="draft"); ui.pop_input(); assert(prompt.get()=="second")"#,
    );
}

#[test]
fn play_trigger_form() {
    let (session, _events) = session();
    session.world_manager.lock().unwrap().active_world = "a".into();
    let script = session.lua_script.lock().unwrap();
    eval(
        &script,
        Some("a"),
        r#"local f=ui.trigger_form("ping"); f:set("action","Replace"); f:set("argument","pong"); f:focus("add")"#,
    );
    script.dialog_key("enter", None);
    for (world, expected) in [("b", "ping"), ("a", "pong")] {
        let mut line = crate::model::Line::from("ping");
        line.world = Some(world.into());
        script.on_mud_output(&mut line);
        assert_eq!(line.clean_line(), expected);
    }
}

#[test]
fn play_jobs() {
    let (session, _events) = session();
    session.world_manager.lock().unwrap().active_world = "a".into();
    let script = session.lua_script.lock().unwrap();
    eval(
        &script,
        Some("a"),
        r#"
assert(not ui.schedule(1,{"test"}))
local api=debug.getmetatable(blight).__index
local original=api.is_connected
api.is_connected=function() return true end
assert(not ui.schedule(0,{"x"}))
job=assert(ui.schedule(1,{"look"},3))
api.is_connected=original
ui.jobs()
"#,
    );
    assert_eq!(
        session.world_manager.lock().unwrap().worlds["a"]
            .dialog
            .as_ref()
            .unwrap()
            .items
            .len(),
        1
    );
    script.dialog_key("enter", None);
    eval(&script, None, "assert(not ui.kill(job))");
}

#[test]
fn play_watches() {
    let (session, _events) = session();
    session.world_manager.lock().unwrap().active_world = "a".into();
    let script = session.lua_script.lock().unwrap();
    eval(&script, None, r#"ui.watch("waves")"#);
    let mut line = crate::model::Line::from("Alice WAVES");
    line.world = Some("b".into());
    script.on_mud_output(&mut line);
    assert!(line.line().contains("33m"));
    assert!(script
        .get_output_lines()
        .iter()
        .any(|l| l.clean_line().contains("[Watch b]")));
}

#[test]
fn play_keymaps() {
    let (session, _events) = session();
    session.world_manager.lock().unwrap().active_world = "a".into();
    let script = session.lua_script.lock().unwrap();
    eval(
        &script,
        Some("a"),
        r#"local original=_scope.keys.home[false]
ui.keymap("bash"); assert(_scope.keys.home[false]~=original)
ui.keymap("vim"); assert(_scope.keys.home[false]==original and _scope.keys.esc[false])
ui.keymap("default"); assert(not _scope.keys.esc)"#,
    );
}

#[test]
fn play_paste_review() {
    let (session, _events) = session();
    session.world_manager.lock().unwrap().active_world = "a".into();
    let script = session.lua_script.lock().unwrap();
    eval(
        &script,
        Some("a"),
        r#"
local schedule = ui.schedule
ui.schedule=function(seconds,items) delay=seconds; queued=items; return 99 end
local p=ui.paste(".foo\n\nbar\n")
p:set("prefix","> ")
p:set("dot",true)
p:focus("send")
"#,
    );
    script.dialog_key("enter", None);
    eval(
        &script,
        None,
        r#"assert(delay==0.25 and #queued==3 and queued[1]=="> ..foo" and queued[2]=="> ")"#,
    );
}

#[test]
fn play_inspector() {
    let (session, _events) = session();
    session.world_manager.lock().unwrap().active_world = "a".into();
    let script = session.lua_script.lock().unwrap();
    eval(
        &script,
        Some("a"),
        r##"
ui.object_actions={{label="Inspect",run=function(id,form) seen=id; form:close() end}}
f=ui.inspect("#123.test")
f:focus("action1")
"##,
    );
    script.dialog_key("enter", None);
    eval(&script, None, r##"assert(seen=="#123.test")"##);
}

#[test]
fn simpleedit_keeps_auth_and_documents_in_their_world() {
    let (session, _events) = session();
    let script = session.lua_script.lock().unwrap();
    eval(
        &script,
        Some("a"),
        r##"
sent={}
mud=setmetatable({},{__index=mud})
blight=setmetatable({},{__index=blight})
mud.send_to=function(world,line,opts)
    assert(world=="a" and opts.gag and opts.skip_log)
    table.insert(sent,line)
end
ui.editor=function(opts) document=opts end
assert(mcp._receive("#$#mcp version: 2.1 to: 2.1"))
key=sent[1]:match("authentication%-key: (%d+)")
function start(k)
    return mcp._receive('#$#dns-org-mud-moo-simpleedit-content '..k..' reference: "#1.test" name: "Test field" type: moo-code content*: "" _data-tag: foo')
end
assert(not start("bad"))
assert(start(key))
"##,
    );
    eval(
        &script,
        Some("b"),
        r##"assert(not start(key) and not mcp._receive("#$#: foo"))"##,
    );
    eval(
        &script,
        Some("a"),
        r##"
assert(mcp._receive("#$#* foo content:   return 1;"))
assert(mcp._receive("#$#* foo content: "))
assert(mcp._receive("#$#: foo"))
assert(document.text=="  return 1;\n" and document.language=="moo" and #sent==4)
blight.is_connected=function() return true end
assert(not document.save("new\nline"))
assert(sent[5]:find('reference: #1.test',1,true) and sent[6]:match("content: new$"))
assert(mcp._receive("#$#mcp version: 2.1 to: 2.1"))
assert(document.save("stale"))
"##,
    );
}

#[test]
fn empty_screen_clear_drops_recall_and_completion_for_one_world() {
    let (session, _events) = session();
    let mut wm = session.world_manager.lock().unwrap();
    for key in ["a", "b"] {
        wm.worlds
            .get_mut(key)
            .unwrap()
            .remember(&crate::model::Line::from("Alice"));
    }
    wm.worlds
        .get_mut("a")
        .unwrap()
        .remember(&crate::model::Line::from("\x1b[2J"));
    assert!(wm.worlds["a"].recent.is_empty());
    assert_eq!(wm.worlds["b"].recent.len(), 1);
}

#[test]
fn help_picker_searches_body_text_and_opens_the_section() {
    let (session, reader) = session();
    session.world_manager.lock().unwrap().active_world = "a".into();
    let script = session.lua_script.lock().unwrap();
    eval(
        &script,
        Some("a"),
        r#"
        local search = blight.help_search()
        local key = search("player names")[1]
        local hit = search("player names", true)[1]
        assert(key == "widgets#Recent word completion" and hit.topic == key)
        assert(hit.description:find("Complete names"))
        ui.help()
    "#,
    );
    script.dialog_key("paste", Some("copy previous output"));
    script.dialog_key("enter", None);
    assert!(reader
        .try_iter()
        .filter_map(|e| session.unwrap_event(e))
        .any(|(e, _)| matches!(e,Event::ShowHelp(key,true) if key=="widgets#Output recall")));
    assert!(session.world_manager.lock().unwrap().worlds["a"]
        .dialog
        .is_none());
}

#[test]
fn every_suggested_command_has_a_help_destination() {
    let (session, _reader) = session();
    let script = session.lua_script.lock().unwrap();
    let commands: Vec<String> = script.state.load("return ui.commands").eval().unwrap();
    let index = crate::ui::HelpIndex::load();
    for command in commands {
        assert!(index.has_topic(&command), "{command}");
    }
}

#[test]
fn log_restore_is_scoped_and_bounded() {
    let (session, reader) = session();
    session.world_manager.lock().unwrap().active_world = "a".into();
    let script = session.lua_script.lock().unwrap();
    eval(&script, Some("b"), "assert(not pcall(history.restore_output,0)); assert(not pcall(history.restore_output,2001)); history.restore_output()");
    assert!(reader
        .try_iter()
        .filter_map(|e| session.unwrap_event(e))
        .any(|(e, owner)| e == Event::RestoreOutput(100) && owner.as_deref() == Some("b")));
}

#[test]
fn mcp_packages_negotiate_and_reply_in_the_originating_session() {
    let (session, _events) = session();
    let script = session.lua_script.lock().unwrap();
    eval(
        &script,
        Some("a"),
        r##"
sent = {}
mud = setmetatable({}, {__index=mud})
mud.send_to = function(world, line, opts)
    assert(opts.gag and opts.skip_log)
    table.insert(sent, {world, line})
end
mcp.register("test-pkg", "1.2", "1.12", {
    ["read-doc"] = function(fields, reply)
        assert(blight.current_world()=="a")
        received, respond = fields, reply
    end,
    ping = function() calls = (calls or 0) + 1 end
}, {scope="global"})
function connect(high)
    sent = {}
    assert(mcp._receive("#$#mcp version: 2.0 to: 2.1"))
    local key = sent[1][2]:match("authentication%-key: (%d+)")
    assert(sent[4][2]=="#$#mcp-negotiate-can "..key.." package: test-pkg min-version: 1.2 max-version: 1.12")
    assert(sent[5][2]=="#$#mcp-negotiate-end "..key)
    assert(mcp._receive("#$#mcp-negotiate-can "..key.." package: TEST-PKG min-version: 1.0 max-version: "..high))
    assert(mcp._receive("#$#mcp-negotiate-end "..key))
    return key
end
a = connect("1.10")
assert(mcp.version("test-pkg")=="1.10")
assert(not mcp._receive("#$#test-pkg-ping bad"))
assert(mcp._receive("#$#test-pkg-ping "..a))
assert(calls==1)
assert(mcp._receive('#$#test-pkg-read-doc '..a..' Name: "a\\"b" body*: "" meta*: "" _data-tag: x'))
assert(mcp._receive("#$#* x body:   indented"))
assert(mcp._receive("#$#* x META: "))
assert(not received)
"##,
    );
    eval(
        &script,
        Some("b"),
        r##"
b = connect("1.1")
assert(not mcp.version("test-pkg"))
assert(not mcp.send("test-pkg", "ping"))
assert(not mcp._receive("#$#: x"))
mcp._receive("#$#test-pkg-ping "..b)
assert(calls==1)
"##,
    );
    eval(
        &script,
        Some("a"),
        r##"
assert(mcp._receive("#$#: x"))
assert(received.name=='a"b' and received.body[1]=="  indented" and received.meta[1]=="")
assert(not received["_data-tag"])
assert(not mcp.send("test-pkg", "post", {body={"ok","bad\nline"}}))
assert(#sent==5)
"##,
    );
    eval(
        &script,
        Some("b"),
        r##"
assert(respond("post", received))
assert(sent[6][1]=="a" and sent[6][2]:find('#$#test-pkg-post '..a..' body*: "" meta*: "" name: "a\\"b"',1,true))
local tag = sent[6][2]:match("_data%-tag: (%d+)")
assert(sent[7][2]=="#$#* "..tag.." body:   indented")
assert(sent[8][2]=="#$#* "..tag.." meta: ")
assert(sent[9][2]=="#$#: "..tag)
"##,
    );
    eval(
        &script,
        Some("a"),
        r##"
connect("1.12")
assert(not respond("post", received))
assert(#sent==5)
_scope.cleanup("a")
assert(not mcp.version("test-pkg"))
"##,
    );
}

#[test]
fn mcp_world_packages_and_partial_messages_do_not_survive_cleanup() {
    let (session, _events) = session();
    let script = session.lua_script.lock().unwrap();
    eval(
        &script,
        Some("a"),
        r##"
mud = setmetatable({}, {__index=mud})
mud.send_to = function(_, line)
    if line:find("package: private ", 1, true) then offers = offers + 1 end
    key = line:match("authentication%-key: (%d+)") or key
end
offers = 0
function handshake()
    assert(mcp._receive("#$#mcp version: 2.1"))
    assert(mcp._receive("#$#mcp-negotiate-can "..key.." package: private min-version: 1.0 max-version: 1.0"))
end
assert(not mcp._receive("#$#mcp version: 2.10"))
assert(not mcp.active())
mcp.register("private", "1.0", "1.0", {[""]=function() invoked = true end})
handshake()
assert(offers==1 and mcp.version("private")=="1.0")
assert(mcp._receive('#$#private '..key..' body*: "" _data-tag: z'))
assert(mcp._receive('#$#* z undeclared: invalid'))
assert(mcp._receive('#$#: z'))
assert(not invoked)
assert(mcp._receive('#$#private '..key..' body*: "" _data-tag: z'))
"##,
    );
    eval(
        &script,
        Some("b"),
        r##"
handshake()
assert(offers==1 and not mcp.version("private") and mcp.active("a"))
"##,
    );
    eval(
        &script,
        Some("a"),
        r##"
_scope.cleanup("a")
assert(not mcp.active() and mcp.active("b"))
handshake()
assert(not mcp._receive('#$#: z'))
assert(offers==1 and not mcp.version("private"))
"##,
    );
}
