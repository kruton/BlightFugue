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

#[cfg(test)]
#[test]
fn moo_highlighting_is_display_only() {
    use ratatui::{buffer::Buffer, layout::Rect, style::Color};
    let rect = Rect::new(0, 0, 40, 1);
    let mut buf = Buffer::empty(rect);
    buf.set_string(0, 0, "if (#42:name() == \"hello\")", Style::default());
    highlight_moo(&mut buf, rect, Color::Black, false);
    assert_eq!(buf[(0, 0)].fg, Color::Magenta);
    assert_eq!(buf[(4, 0)].fg, Color::Cyan);
    assert_eq!(buf[(18, 0)].fg, Color::Green);
    assert_eq!(buf[(4, 0)].symbol(), "#");
}

pub(super) fn highlight_moo(
    buffer: &mut ratatui::buffer::Buffer,
    rect: ratatui::layout::Rect,
    bg: ratatui::style::Color,
    contrast: bool,
) {
    use ratatui::style::{Color, Modifier};
    use unicode_width::UnicodeWidthStr;
    static TOKENS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#""(?:[^"\\]|\\.)*"?|#-?\d+|\$\w+|\b(?:if|else|elseif|endif|for|in|endfor|while|endwhile|break|continue|return|fork|endfork|try|except|finally|endtry|any|pass)\b|\b\d+\b"#).unwrap()
    });
    for y in rect.y..rect.bottom() {
        let mut text = String::new();
        let mut offsets = vec![];
        let mut x = rect.x;
        while x < rect.right() {
            let s = buffer[(x, y)].symbol();
            offsets.push((text.len(), x));
            text.push_str(s);
            x += s.width().max(1) as u16;
        }
        let mut cells = offsets.into_iter().peekable();
        for token in TOKENS.find_iter(&text) {
            let color = match token.as_str().as_bytes()[0] {
                b'"' => Color::Green,
                b'#' | b'$' => Color::Cyan,
                b'0'..=b'9' => Color::Yellow,
                _ => Color::Magenta,
            };
            while let Some(&(byte, col)) = cells.peek() {
                if byte >= token.end() {
                    break;
                }
                cells.next();
                let cell = &mut buffer[(col, y)];
                if byte >= token.start() && (cell.bg == bg || cell.bg == Color::Reset) {
                    cell.set_fg(if contrast { Color::Yellow } else { color });
                    cell.modifier.insert(Modifier::BOLD);
                }
            }
        }
    }
}
