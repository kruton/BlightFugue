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
