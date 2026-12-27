use crossterm::{clipboard::CopyToClipboard, ExecutableCommand};
use ratatui::{
    buffer::Buffer,
    style::{Color, Modifier},
};
use std::io::{self, Write};
use unicode_width::UnicodeWidthStr;

type Point = (u16, u16);

pub(super) struct Selection {
    pub bounds: Option<ratatui::layout::Rect>,
    anchor: Point,
    end: Option<Point>,
    snapshot: Option<Buffer>,
}

impl Selection {
    pub fn new(anchor: Point) -> Self {
        Self {
            bounds: None,
            anchor,
            end: None,
            snapshot: None,
        }
    }

    pub fn drag(&mut self, end: Point) {
        let end = if let Some(a) = self.bounds {
            (
                end.0.clamp(a.x, a.right() - 1),
                end.1.clamp(a.y, a.bottom() - 1),
            )
        } else {
            end
        };
        if end != self.anchor || self.end.is_some() {
            self.end = Some(end);
        }
    }

    fn cells(&self, mut visit: impl FnMut(Point, &str)) {
        let (Some(buffer), Some(end)) = (&self.snapshot, self.end) else {
            return;
        };
        let (mut start, mut stop) = (self.anchor, end);
        if (start.1, start.0) > (stop.1, stop.0) {
            std::mem::swap(&mut start, &mut stop);
        }
        let area = self.bounds.unwrap_or(buffer.area).intersection(buffer.area);
        for y in start.1.max(area.y)..=stop.1.min(area.bottom().saturating_sub(1)) {
            let mut x = area.x;
            while x < area.right() && (y, x) <= (stop.1, stop.0) {
                let symbol = buffer[(x, y)].symbol();
                let next = x.saturating_add(symbol.width().max(1) as u16);
                if y > start.1 || next > start.0 {
                    visit((x, y), symbol);
                }
                x = next;
            }
        }
    }

    pub fn render(&mut self, buffer: &mut Buffer) {
        let snapshot = self.snapshot.get_or_insert_with(|| buffer.clone());
        if snapshot.area != buffer.area {
            return;
        }
        buffer.clone_from(snapshot);
        self.cells(|point, _| {
            let cell = &mut buffer[point];
            cell.set_fg(Color::Black).set_bg(Color::Yellow);
            cell.modifier.remove(Modifier::REVERSED | Modifier::DIM);
        });
    }

    fn text(&self) -> String {
        let mut text = String::new();
        let mut row = None;
        self.cells(|(_, y), symbol| {
            if row.is_some_and(|previous| y != previous) {
                text.truncate(text.trim_end_matches(' ').len());
                text.push('\n');
            }
            row = Some(y);
            text.push_str(symbol);
        });
        text.truncate(text.trim_end_matches(' ').len());
        text
    }

    pub fn copy(&self, writer: &mut impl Write) -> io::Result<()> {
        let text = self.text();
        if !text.trim().is_empty() {
            writer.execute(CopyToClipboard::to_clipboard_from(text))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{layout::Rect, style::Style};

    #[test]
    fn drag_stays_in_original_pane() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 12, 3));
        for y in 0..3 {
            buffer.set_string(0, y, "left|right", Style::default());
        }
        let mut selection = Selection::new((5, 1));
        selection.bounds = Some(Rect::new(5, 0, 5, 2));
        selection.drag((0, 0));
        selection.render(&mut buffer);
        assert_eq!(selection.text(), "right\nr");
        assert_ne!(buffer[(0, 0)].bg, Color::Yellow);
    }

    #[test]
    fn reverse_drag_copies_visible_text_once_in_reading_order() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 10, 2));
        buffer.set_string(0, 0, "a界bc", Style::new().fg(Color::Red));
        buffer.set_string(0, 1, "  xyz", Style::default());
        let mut selection = Selection::new((3, 1));
        selection.drag((2, 0));
        selection.render(&mut buffer);
        assert_eq!(buffer[(1, 0)].bg, Color::Yellow);
        assert_ne!(buffer[(0, 0)].bg, Color::Yellow);
        assert_ne!(buffer[(4, 1)].bg, Color::Yellow);
        assert_eq!(selection.text(), "界bc\n  xy");
        buffer.set_string(0, 1, "new output", Style::default());
        selection.render(&mut buffer);
        assert_eq!(buffer[(2, 1)].symbol(), "x");
    }

    #[test]
    fn clipboard_uses_crossterm_and_skips_empty_selection() {
        let mut output = Vec::new();
        let mut buffer = Buffer::empty(Rect::new(0, 0, 10, 1));
        buffer.set_string(0, 0, "hello", Style::default());
        let mut selection = Selection::new((0, 0));
        selection.render(&mut buffer);
        selection.copy(&mut output).unwrap();
        assert!(output.is_empty());
        selection.drag((4, 0));
        selection.copy(&mut output).unwrap();
        assert!(output.starts_with(b"\x1b]52;c;aGVsbG8="));
    }
}
