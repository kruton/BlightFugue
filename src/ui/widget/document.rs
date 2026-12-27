use mlua::{UserData, UserDataMethods};
use ratatui::style::Style;
use ratatui_textarea::{CursorMove, TextArea};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub(crate) struct Document(pub Arc<Mutex<TextArea<'static>>>);

impl PartialEq for Document {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Document {}

impl Document {
    pub fn new(text: String) -> Self {
        let mut area = TextArea::new(text.split('\n').map(str::to_owned).collect());
        area.set_line_number_style(Style::new().dim());
        area.move_cursor(CursorMove::Bottom);
        area.move_cursor(CursorMove::End);
        Self(Arc::new(Mutex::new(area)))
    }
}
impl UserData for Document {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("edit", |_, this, (key, data): (String, Option<String>)| {
            let mut a = this.0.lock().unwrap();
            use CursorMove::*;
            match key.as_str() {
                "left" => a.move_cursor(Back),
                "right" => a.move_cursor(Forward),
                "up" | "wheel-up" => a.move_cursor(Up),
                "down" | "wheel-down" => a.move_cursor(Down),
                "home" | "ctrl-a" => a.move_cursor(Head),
                "end" | "ctrl-e" => a.move_cursor(End),
                "ctrl-home" => a.move_cursor(Top),
                "ctrl-end" => a.move_cursor(Bottom),
                "ctrl-left" => a.move_cursor(WordBack),
                "ctrl-right" => a.move_cursor(WordForward),
                "enter" => a.insert_newline(),
                "backspace" | "ctrl-h" => {
                    a.delete_char();
                }
                "delete" => {
                    a.delete_next_char();
                }
                "ctrl-u" => {
                    a.delete_line_by_head();
                }
                "ctrl-k" => {
                    a.delete_line_by_end();
                }
                "ctrl-z" => {
                    a.undo();
                }
                "ctrl-y" => {
                    a.redo();
                }
                "paste" => {
                    a.insert_str(data.unwrap_or_default());
                }
                _ if key.chars().count() == 1 => a.insert_char(key.chars().next().unwrap()),
                _ => {}
            }
            let row = a.cursor().0;
            Ok((a.lines().join("\n"), a.lines()[row].clone()))
        });
    }
}
