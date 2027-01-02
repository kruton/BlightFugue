use super::*;
use ratatui::backend::TestBackend;

pub(super) fn sample() -> Arc<Picker> {
    Arc::new(Picker {
        controls: None,
        width: None,
        title: "History".into(),
        scope: "Global".into(),
        query: "ca".into(),
        items: vec!["cast".into(), "cancel".into()],
        selected: Some(1),
        help: "Tab scope".into(),
    })
}

#[test]
fn cursor_tracks_wide_prompt_decorations_without_counting_ansi() {
    let mut model = Model::new(History::for_tab(1), Options::default());
    let prefix = "\x1b[31m界\x1b[0ma";
    model.input = (format!("{prefix}bc"), prefix.chars().count());
    let mut terminal = ratatui::Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| {
            model.draw(frame);
        })
        .unwrap();
    assert_eq!(terminal.get_cursor_position().unwrap(), (5, 23).into());
}

#[test]
fn opening_a_picker_moves_focus_without_touching_the_draft() {
    let mut model = Model::new(History::for_tab(1), Options::default());
    model.input = ("draft".into(), 2);
    assert_eq!(model.focus(), Focus::Command);
    model.picker = Some(sample());
    assert_eq!(model.focus(), Focus::Option(1));
    let mut terminal = ratatui::Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| {
            model.draw(frame);
        })
        .unwrap();
    let text = format!("{}", terminal.backend());
    for label in ["History", "Global", "cast", "cancel"] {
        assert!(text.contains(label), "{text}");
    }
    model.picker = None;
    assert_eq!(model.focus(), Focus::Command);
    assert_eq!(model.input, ("draft".into(), 2));
}

#[test]
fn tiny_frames_and_empty_results_are_safe() {
    let mut model = Model::new(History::for_tab(1), Options::default());
    model.picker = Some(Arc::new(Picker {
        items: vec![],
        selected: None,
        ..(*sample()).clone()
    }));
    assert_eq!(model.focus(), Focus::Filter);
    for (width, height) in [(1, 1), (10, 4), (22, 9), (80, 25)] {
        let mut terminal = ratatui::Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| {
                model.draw(frame);
            })
            .unwrap();
    }
}

#[test]
fn reduced_motion_overrides_effects() {
    let options = Options {
        animations: true,
        reduce_motion: true,
        ..Default::default()
    };
    assert!(!options.motion());
}

#[test]
fn activity_counts_only_clear_for_visible_output_outside_the_popup() {
    let mut model = Model::new(History::for_tab(1), Options::default());
    for n in 0..14 {
        let line = Line::from(n.to_string());
        model
            .history
            .activity
            .lock()
            .unwrap()
            .pending
            .insert(line.id);
        model.history.append_line(line);
    }
    let size = ratatui::layout::Size::new(80, 10);
    model.picker = Some(sample());
    model.mark_visible_read(size);
    assert_eq!(model.history.unread(), 14);
    model.picker = None;
    model.suggestions = [Suggestion {
        text: "/world".into(),
        ..Default::default()
    }]
    .into();
    model.mark_visible_read(size);
    assert_eq!(model.history.unread(), 9);
    model.suggestions = Arc::default();
    model.mark_visible_read(size);
    assert_eq!(model.history.unread(), 6);
    model.scroll.active = true;
    model.scroll.pos = 0;
    model.mark_visible_read(size);
    assert_eq!(model.history.unread(), 0);
}

#[test]
fn default_bar_is_above_input_without_headers() {
    let mut model = Model::new(History::for_tab(1), Options::default());
    let worlds = crate::session::WorldManager::new(None);
    model.status = worlds.bar(crate::session::CONSOLE, 0);
    assert_eq!(model.viewport(10), 8);
    let mut terminal = ratatui::Terminal::new(TestBackend::new(40, 10)).unwrap();
    terminal
        .draw(|f| {
            model.draw(f);
        })
        .unwrap();
    let buffer = terminal.backend().buffer();
    let row = |y: u16| {
        (0..40u16)
            .map(|x| buffer[(x, y)].symbol())
            .collect::<String>()
    };
    assert!(row(0).trim().is_empty());
    assert!(row(8).starts_with(" (no world) "));
    use ratatui::style::Color;
    assert_eq!(buffer[(1, 8)].fg, Color::Rgb(88, 222, 202));
    assert_ne!(buffer[(1, 8)].bg, buffer[(15, 8)].bg);
    assert_eq!(buffer[(39, 8)].fg, Color::Rgb(189, 193, 255));
    assert!(row(9).starts_with("›"));
}

#[test]
fn command_suggestions_keep_focus_on_the_draft() {
    let mut model = Model::new(History::for_tab(1), Options::default());
    model.input = ("/con".into(), 4);
    model.suggestions = ["/connect", "/console"]
        .map(|text| Suggestion {
            text: text.into(),
            ..Default::default()
        })
        .into();
    let mut terminal = ratatui::Terminal::new(TestBackend::new(40, 12)).unwrap();
    let frame = terminal
        .draw(|f| {
            model.draw(f);
        })
        .unwrap();
    let rows: Vec<String> = (0..12)
        .map(|y| (0..40).map(|x| frame.buffer[(x, y)].symbol()).collect())
        .collect();
    assert!(rows.iter().any(|row| row.contains("› /connect")));
    assert!(rows.iter().any(|row| row.contains("/console")));
    assert!(rows[11].starts_with("› /con"));
    assert_eq!(terminal.get_cursor_position().unwrap(), (6, 11).into());
}

#[test]
fn fuzzy_match_highlights_only_the_matching_letters() {
    use ratatui::style::Modifier;
    let mut model = Model::new(History::for_tab(1), Options::default());
    model.input = ("/ep".into(), 3);
    model.suggestions = [Suggestion {
        text: "/help".into(),
        highlights: vec![3, 5],
    }]
    .into();
    let mut terminal = ratatui::Terminal::new(TestBackend::new(40, 12)).unwrap();
    for contrast in [false, true] {
        model.options.high_contrast = contrast;
        let frame = terminal
            .draw(|f| {
                model.draw(f);
            })
            .unwrap();
        let marked: String = frame
            .buffer
            .content
            .iter()
            .filter(|cell| cell.modifier.contains(Modifier::UNDERLINED))
            .map(|cell| cell.symbol())
            .collect();
        assert_eq!(marked, "ep");
    }
}

#[test]
fn mouse_targets_follow_scrolled_rows_and_ignore_borders() {
    let mut model = Model::new(History::for_tab(1), Options::default());
    model.suggestions = (0..12)
        .map(|n| Suggestion {
            text: format!("/item{n}"),
            ..Default::default()
        })
        .collect();
    model.selected_suggestion = Some(11);
    let mut terminal = ratatui::Terminal::new(TestBackend::new(44, 16)).unwrap();
    terminal
        .draw(|frame| {
            let popup = model.draw(frame).popup.unwrap();
            assert_eq!(popup.index(2, popup.rows.y), Some(6));
            assert_eq!(popup.index(2, popup.rows.bottom() - 1), Some(11));
            assert_eq!(popup.index(2, popup.area.y), None);
            assert_eq!(popup.index(0, popup.rows.y), None);
            assert_eq!(popup.index(2, popup.rows.bottom()), None);
        })
        .unwrap();

    model.picker = Some(sample());
    terminal
        .draw(|frame| {
            let popup = model.draw(frame).popup.unwrap();
            let x = popup.rows.x + 3;
            assert_eq!(popup.index(x, popup.rows.y - 1), None);
            assert_eq!(popup.index(x, popup.rows.y + 1), Some(1));
            assert_eq!(popup.index(x, popup.rows.y + 2), None);
        })
        .unwrap();
}

#[test]
fn background_pane_wraps_and_stays_unread() {
    use crate::session::{WorldManager, CONSOLE};
    use ratatui::layout::{Rect, Size};
    let mut model = Model::new(History::for_tab(10), Options::default());
    let mut wm = WorldManager::new(None);
    wm.ensure_world("away", None);
    wm.panes
        .split(CONSOLE, "away", true, Rect::new(0, 0, 51, 12))
        .unwrap();
    let tabs = wm.worlds["away"].tab_set.clone();
    let line = Line::from("\x1b[31mabcdefghijklmnopqrstuvwxy界\x1b[0m");
    tabs.lock().unwrap().route_background(&line);
    let size = Size::new(51, 12);
    model.prepare_panes(&mut wm, size);
    model.mark_visible_read(size);
    assert_eq!(tabs.lock().unwrap().activity.lock().unwrap().unread(), 1);
    assert!(model.panes[1].label.ends_with("1 unread"));
    let mut terminal = ratatui::Terminal::new(TestBackend::new(51, 12)).unwrap();
    terminal
        .draw(|frame| {
            model.draw(frame);
        })
        .unwrap();
    let pane = model.panes[1].view.area;
    let buf = terminal.backend().buffer();
    assert_eq!(buf[(pane.x, pane.bottom() - 1)].symbol(), "界");
    assert_eq!(
        buf[(pane.x, pane.bottom() - 2)].fg,
        ratatui::style::Color::Red
    );
    model.prepare_panes(&mut wm, Size::new(30, 8));
    assert_eq!(model.panes.len(), 1);
    model.prepare_panes(&mut wm, size);
    assert_eq!(model.panes.len(), 2);
}

#[test]
fn only_visible_prompts_use_the_last_output_row() {
    use crate::session::{WorldManager, CONSOLE};
    use ratatui::layout::{Rect, Size};
    let mut model = Model::new(History::for_tab(10), Options::default());
    let mut wm = WorldManager::new(None);
    wm.ensure_world("away", None);
    wm.panes
        .split(CONSOLE, "away", true, Rect::new(0, 0, 51, 12))
        .unwrap();
    model.history.append_line(Line::from("home"));
    wm.worlds["away"]
        .tab_set
        .lock()
        .unwrap()
        .route_background(&Line::from("away"));
    wm.worlds.get_mut("away").unwrap().prompt = Line::from(">");
    let mut terminal = ratatui::Terminal::new(TestBackend::new(51, 12)).unwrap();
    for (prompt, left, right) in [
        ("", "h", ">"),
        ("[32m>[0m", ">", "a"),
        ("[0m  ", "h", "a"),
    ] {
        model.prompt = Line::from(prompt);
        assert!(model.prepare_panes(&mut wm, Size::new(51, 12)));
        terminal
            .draw(|frame| {
                model.draw(frame);
            })
            .unwrap();
        let buf = terminal.backend().buffer();
        assert_eq!(buf[(0, 9)].symbol(), left);
        assert_eq!(buf[(26, 9)].symbol(), right);
        wm.worlds.get_mut("away").unwrap().prompt = Line::from("");
    }
}

#[test]
fn object_links_follow_rendered_columns_and_world() {
    use crate::session::{WorldManager, CONSOLE};
    use ratatui::layout::{Rect, Size};
    let mut wm = WorldManager::new(None);
    wm.ensure_world("away", None);
    wm.panes
        .split(CONSOLE, "away", true, Rect::new(0, 0, 81, 12))
        .unwrap();
    wm.worlds["away"]
        .tab_set
        .lock()
        .unwrap()
        .route_background(&Line::from("界 #123.name, #4:go()"));
    let mut model = Model::new(History::for_tab(10), Options::default());
    model.prepare_panes(&mut wm, Size::new(81, 12));
    let mut term = ratatui::Terminal::new(TestBackend::new(81, 12)).unwrap();
    term.draw(|f| {
        let links = model.draw(f).objects;
        assert_eq!(
            links[0],
            (Rect::new(44, 9, 9, 1), "away".into(), "#123.name".into())
        );
        assert_eq!(links[1].2, "#4:go");
    })
    .unwrap();
}

#[test]
fn resize_between_pane_layout_and_draw_keeps_links_inside_output() {
    use crate::session::{WorldManager, CONSOLE};
    use ratatui::layout::{Rect, Size};

    let mut wm = WorldManager::new(None);
    wm.ensure_world("away", None);
    wm.panes
        .split(CONSOLE, "away", true, Rect::new(0, 0, 81, 12))
        .unwrap();
    wm.worlds["away"]
        .tab_set
        .lock()
        .unwrap()
        .route_background(&Line::from("#123.name"));
    let mut model = Model::new(History::for_tab(10), Options::default());
    model.prepare_panes(&mut wm, Size::new(81, 12));
    let mut terminal = ratatui::Terminal::new(TestBackend::new(81, 12)).unwrap();
    for (width, height) in [(45, 12), (81, 10), (1, 1), (30, 8), (81, 12)] {
        terminal.backend_mut().resize(width, height);
        terminal
            .draw(|frame| {
                let targets = model.draw(frame);
                for bar in &targets.dividers {
                    assert!(bar.area.right() <= width && bar.area.bottom() < height);
                }
                if width < 81 || height < 12 {
                    assert!(targets.objects.is_empty());
                }
                if width == 81 && height == 12 {
                    assert_eq!(targets.objects[0].2, "#123.name");
                }
            })
            .unwrap();
    }
}
