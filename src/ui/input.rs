use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

#[derive(Debug, PartialEq)]
pub(super) enum Input {
    Char(char),
    Key(String),
    Paste(String),
    Mouse(MouseEvent),
    PickerAction {
        picker: std::sync::Arc<super::widget::Picker>,
        index: usize,
        activate: bool,
    },
    Resize,
}

impl Input {
    pub fn from_event(event: Event) -> Option<Self> {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => Self::from_key(key),
            Event::Resize(..) => Some(Self::Resize),
            Event::Mouse(mouse) => match mouse.kind {
                MouseEventKind::ScrollUp
                | MouseEventKind::ScrollDown
                | MouseEventKind::Down(MouseButton::Left)
                | MouseEventKind::Drag(MouseButton::Left)
                | MouseEventKind::Up(MouseButton::Left) => Some(Self::Mouse(mouse)),
                _ => None,
            },
            Event::Paste(text) => {
                let text: String = text
                    .replace("\r\n", "\n")
                    .chars()
                    .filter_map(|c| match c {
                        '\n' | '\r' => Some('\n'),
                        '\t' => Some(' '),
                        c if c.is_control() => None,
                        c => Some(c),
                    })
                    .collect();
                (!text.is_empty()).then_some(Self::Paste(text))
            }
            _ => None,
        }
    }

    fn from_key(key: KeyEvent) -> Option<Self> {
        use KeyCode::*;
        let mods = key.modifiers;
        if !(mods - KeyModifiers::SHIFT - KeyModifiers::ALT - KeyModifiers::CONTROL).is_empty() {
            return None;
        }
        let ctrl = mods.contains(KeyModifiers::CONTROL);
        let alt = mods.contains(KeyModifiers::ALT);
        let shift = mods.contains(KeyModifiers::SHIFT);
        let mut name = String::new();
        if ctrl {
            name.push_str("ctrl-");
        }
        if alt {
            name.push_str("alt-");
        }
        if shift && !matches!(key.code, Char(_) | Tab | BackTab) {
            name.push_str("shift-");
        }
        match key.code {
            Char(c) if !ctrl && !alt => return Some(Self::Char(c)),
            Char(c) => name.push(if ctrl { c.to_ascii_lowercase() } else { c }),
            F(n) => name.push_str(&format!("f{n}")),
            code => name.push_str(match code {
                Enter => "enter",
                Tab if !shift => "tab",
                BackTab | Tab => "backtab",
                Esc if alt || ctrl => "escape",
                Esc => "esc",
                Backspace => "backspace",
                Delete => "delete",
                Insert => "insert",
                Left => "left",
                Right => "right",
                Up => "up",
                Down => "down",
                Home => "home",
                End => "end",
                PageUp => "pageup",
                PageDown => "pagedown",
                _ => return None,
            }),
        }
        Some(Self::Key(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEventKind, MouseEvent};

    #[test]
    fn modifiers_and_special_keys_match_lua_names() {
        use KeyCode::*;
        use KeyModifiers as M;
        for (code, mods, expected) in [
            (Left, M::ALT, "alt-left"),
            (Right, M::ALT, "alt-right"),
            (Backspace, M::ALT, "alt-backspace"),
            (Esc, M::ALT, "alt-escape"),
            (Char('B'), M::ALT | M::SHIFT, "alt-B"),
            (Char('R'), M::CONTROL | M::SHIFT, "ctrl-r"),
            (Char('h'), M::CONTROL, "ctrl-h"),
            (PageUp, M::CONTROL, "ctrl-pageup"),
            (PageDown, M::CONTROL, "ctrl-pagedown"),
            (Up, M::SHIFT, "shift-up"),
            (Down, M::CONTROL, "ctrl-down"),
            (BackTab, M::SHIFT, "backtab"),
            (Tab, M::SHIFT, "backtab"),
            (F(12), M::NONE, "f12"),
            (Enter, M::NONE, "enter"),
            (Backspace, M::NONE, "backspace"),
            (Delete, M::NONE, "delete"),
        ] {
            assert_eq!(
                Input::from_event(Event::Key(KeyEvent::new(code, mods))),
                Some(Input::Key(expected.into()))
            );
        }
    }

    #[test]
    fn uppercase_unicode_and_repeats_insert_once_but_releases_do_nothing() {
        let mut key = KeyEvent::new(KeyCode::Char('Ä'), KeyModifiers::SHIFT);
        for kind in [KeyEventKind::Press, KeyEventKind::Repeat] {
            key.kind = kind;
            assert_eq!(Input::from_event(Event::Key(key)), Some(Input::Char('Ä')));
        }
        key.kind = KeyEventKind::Release;
        assert_eq!(Input::from_event(Event::Key(key)), None);
    }

    #[test]
    fn paste_is_one_edit_and_never_a_control_key_or_submit() {
        let text = "north\r\nsouth\t界\nlook\rtest\x03\x1b";
        assert_eq!(
            Input::from_event(Event::Paste(text.into())),
            Some(Input::Paste("north\nsouth 界\nlook\ntest".into()))
        );
    }

    #[test]
    fn resize_and_wheel_events_are_distinct_from_mouse_motion() {
        assert_eq!(
            Input::from_event(Event::Resize(90, 30)),
            Some(Input::Resize)
        );
        let mouse = |kind| {
            Input::from_event(Event::Mouse(MouseEvent {
                kind,
                column: 12,
                row: 9,
                modifiers: KeyModifiers::NONE,
            }))
        };
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Drag(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
            MouseEventKind::ScrollUp,
            MouseEventKind::ScrollDown,
        ] {
            assert!(
                matches!(mouse(kind), Some(Input::Mouse(e)) if e.kind == kind && e.column == 12 && e.row == 9)
            );
        }
        assert_eq!(mouse(MouseEventKind::Down(MouseButton::Right)), None);
        assert_eq!(mouse(MouseEventKind::Moved), None);
    }
}
