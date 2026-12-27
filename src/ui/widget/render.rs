use super::{Focus, Model, Picker, Suggestion};
use crate::ui::{top_area::row_names, TopRowBody};
use ansi_to_tui::IntoText;
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, BorderType, Borders, Clear, Gauge, Paragraph},
    Frame,
};
use std::sync::Arc;
use unicode_width::UnicodeWidthStr;

#[derive(Default)]
pub(crate) struct MouseTargets {
    pub editor: Rect,
    pub offset: usize,
    pub popup: Option<Popup>,
}

pub(crate) struct Popup {
    pub area: Rect,
    pub rows: Rect,
    pub first: usize,
    pub kind: PopupKind,
}

pub(crate) enum PopupKind {
    Suggestions(Arc<[Suggestion]>),
    Picker(Arc<Picker>),
}

impl Popup {
    pub fn index(&self, x: u16, y: u16) -> Option<usize> {
        self.rows
            .contains((x, y).into())
            .then(|| self.first + usize::from(y - self.rows.y))
    }
}

pub(super) fn fits_picker(size: ratatui::layout::Size) -> bool {
    size.width >= 24 && size.height >= 8
}

fn row(area: Rect, y: u16) -> Rect {
    Rect::new(area.x, y, area.width, 1).intersection(area)
}

fn ansi(text: &str) -> Text<'static> {
    text.as_bytes().into_text().unwrap_or_default()
}

pub(super) fn plain(text: &str) -> String {
    String::from_utf8_lossy(&strip_ansi_escapes::strip(text)).replace(char::is_control, " ")
}

fn editor(
    frame: &mut Frame,
    area: Rect,
    text: &str,
    pos: usize,
    style: Style,
    focused: bool,
) -> usize {
    if area.is_empty() {
        return 0;
    }
    let visible = plain(text);
    let before = visible.chars().take(pos).collect::<String>();
    let cursor = before.width();
    let offset = cursor.saturating_sub(area.width as usize - 1);
    frame.render_widget(
        Paragraph::new(ansi(text))
            .style(style)
            .scroll((0, offset.min(u16::MAX as usize) as u16)),
        area,
    );
    if focused {
        frame.set_cursor_position((area.x + (cursor - offset) as u16, area.y));
    }
    offset
}

impl Model {
    fn palette(&self) -> (Color, Color, Color) {
        if self.options.high_contrast {
            (Color::Yellow, Color::Black, Color::White)
        } else {
            (
                Color::Rgb(88, 222, 202),
                Color::Rgb(21, 32, 49),
                Color::Rgb(206, 221, 238),
            )
        }
    }

    fn header_rows(&self) -> Vec<String> {
        let mut rows = Vec::new();
        for top in self.top.rows() {
            let text = match &top.body {
                TopRowBody::TabIndicator => continue,
                _ if !top.visible
                    || (top.name == row_names::HOST_STATUS && self.options.hide_topbar) =>
                {
                    continue
                }
                TopRowBody::Text(text) => text.clone(),
                TopRowBody::HostTags => continue,
                TopRowBody::Empty => String::new(),
            };
            let prefix = top.prefix.as_ref().map_or("", |p| &p.text);
            rows.push(format!(" {prefix}{text}"));
        }
        rows
    }

    pub(super) fn viewport(&self, height: u16) -> usize {
        (height as usize)
            .saturating_sub(
                2 + self.header_rows().len() + self.status.rows.len() + self.gauges.len(),
            )
            .max(1)
    }

    fn visible_rows(&self, height: usize) -> (usize, usize) {
        let start = if self.scroll.active {
            self.scroll.pos.min(self.history.len())
        } else {
            self.history.len().saturating_sub(height)
        };
        (start, (self.history.len() - start).min(height))
    }

    fn suggestion_height(&self, width: u16, height: usize) -> usize {
        if self.suggestions.is_empty() || width < 20 || height < 3 {
            return 0;
        }
        (self.suggestions.len().min(6) + 2).min(height)
    }

    pub(super) fn mark_visible_read(&self, size: ratatui::layout::Size) {
        if size.width == 0 || size.height < 2 || (self.picker.is_some() && fits_picker(size)) {
            return;
        }
        let height = self.viewport(size.height);
        let (start, count) = self.visible_rows(height);
        let covered = self.suggestion_height(size.width, height);
        self.history.mark_read(start, count.saturating_sub(covered));
    }

    pub(super) fn draw(&self, frame: &mut Frame) -> MouseTargets {
        let area = frame.area();
        if area.is_empty() {
            return MouseTargets::default();
        }
        let (accent, bg, fg) = self.palette();
        let band = Style::new().fg(fg).bg(bg);
        let bottom = area.bottom() - 1;
        let modal = self.picker.as_ref().filter(|_| fits_picker(area.as_size()));
        let mut y = area.y;
        for header in self.header_rows() {
            if y + 2 >= bottom {
                break;
            }
            frame.render_widget(Paragraph::new(ansi(&header)).style(band), row(area, y));
            y += 1;
        }
        let mut end = bottom;
        for i in (0..self.status.rows.len()).rev() {
            if end <= y + 1 {
                break;
            }
            end -= 1;
            frame.render_widget(
                Paragraph::new(self.status.line(i, area.width, self.options.high_contrast))
                    .style(band),
                row(area, end),
            );
        }
        for (label, gauge) in self.gauges.iter().rev() {
            if end <= y + 1 {
                break;
            }
            end -= 1;
            let ratio = gauge.value as f64 / gauge.maximum as f64;
            let bar = Gauge::default()
                .ratio(ratio)
                .label(format!(
                    "{}  {} / {}",
                    plain(label),
                    gauge.value,
                    gauge.maximum
                ))
                .gauge_style(Style::new().fg(accent).bg(bg));
            frame.render_widget(bar, row(area, end));
        }
        if end > y + 1 {
            end -= 1;
            frame.render_widget(Paragraph::new(ansi(self.prompt.line())), row(area, end));
        }
        let height = (end - y) as usize;
        let (start, count) = self.visible_rows(height);
        for n in 0..count {
            let line = self.history.get(start + n);
            let text = if self.show_tags {
                line.tagged_line().unwrap_or_default()
            } else {
                line.line().to_owned()
            };
            let mut style = Style::default();
            if self
                .scroll
                .hilite
                .as_ref()
                .is_some_and(|re| re.is_match(line.clean_line()))
            {
                style = style.add_modifier(Modifier::REVERSED);
            }
            frame.render_widget(
                Paragraph::new(ansi(&text)).style(style),
                row(area, end - (count - n) as u16),
            );
        }
        let mut popup = None;
        if modal.is_none() && !self.suggestions.is_empty() {
            popup = self.draw_suggestions(frame, Rect::new(area.x, y, area.width, end - y));
        }
        let input = row(area, bottom);
        frame.render_widget(Paragraph::new("› ").style(band.fg(accent).bold()), input);
        let input = Rect::new(input.x + 2, input.y, input.width.saturating_sub(2), 1);
        let offset = editor(
            frame,
            input,
            &self.input.0,
            self.input.1,
            band,
            modal.is_none(),
        );
        if let Some(picker) = modal {
            popup = Some(self.draw_picker(frame, picker));
        }
        MouseTargets {
            editor: input,
            offset,
            popup,
        }
    }

    fn draw_suggestions(&self, frame: &mut Frame, area: Rect) -> Option<Popup> {
        let height = self.suggestion_height(area.width, area.height.into()) as u16;
        if height == 0 {
            return None;
        }
        let (accent, bg, fg) = self.palette();
        let count = self.suggestions.len();
        let visible = usize::from(height - 2);
        let selected = self.selected_suggestion.unwrap_or(0).min(count - 1);
        let first = selected.saturating_sub(visible / 2).min(count - visible);
        let popup = Rect::new(area.x, area.bottom() - height, area.width.min(30), height);
        let panel = Style::new().fg(fg).bg(bg);
        let mut block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(accent))
            .style(panel)
            .title(format!(" Suggestions  {}/{count} ", selected + 1));
        if popup.width >= 27 {
            block = block.title_bottom(if self.selected_suggestion.is_some() {
                " Tab/Enter pick · Esc hide "
            } else {
                " Tab complete · Esc hide "
            });
        }
        let inner = block.inner(popup);
        frame.render_widget(Clear, popup);
        frame.render_widget(block, popup);
        for (i, command) in self
            .suggestions
            .iter()
            .skip(first)
            .take(visible)
            .enumerate()
        {
            let (prefix, style) = if first + i == selected {
                ("› ", panel.fg(bg).bg(accent).bold())
            } else {
                ("  ", panel)
            };
            let matched = style.underlined().bold().fg(if first + i == selected {
                Color::Black
            } else {
                accent
            });
            let mut spans = vec![Span::raw(prefix)];
            for (offset, ch) in command.text.chars().enumerate() {
                let highlight = command.highlights.contains(&(offset + 1));
                spans.push(Span::styled(
                    ch.to_string(),
                    if highlight { matched } else { style },
                ));
            }
            frame.render_widget(
                Paragraph::new(Line::from(spans)).style(style),
                row(inner, inner.y + i as u16),
            );
        }
        Some(Popup {
            area: popup,
            rows: inner,
            first,
            kind: PopupKind::Suggestions(self.suggestions.clone()),
        })
    }

    fn draw_picker(&self, frame: &mut Frame, picker: &Arc<Picker>) -> Popup {
        let area = frame.area();
        let (accent, bg, fg) = self.palette();
        let width = (area.width.saturating_sub(4)).min(76);
        let height = (area.height - 2).min(15);
        let popup = Rect::new(
            (area.width - width) / 2,
            (area.height - height) / 2,
            width,
            height,
        );
        let panel = Style::new().fg(fg).bg(bg);
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(accent))
            .style(panel)
            .title(format!(
                " {}  {} ",
                plain(&picker.title),
                plain(&picker.scope)
            ));
        let inner = block.inner(popup);
        frame.render_widget(Clear, popup);
        frame.render_widget(block, popup);
        let current = match self.focus() {
            Focus::Option(i) => i + 1,
            _ => 0,
        };
        frame.render_widget(
            Paragraph::new(format!(
                "  {current}/{}   {}   Enter: choose   Esc: cancel",
                picker.items.len(),
                plain(&picker.help)
            ))
            .style(panel.fg(accent)),
            row(inner, inner.bottom() - 1),
        );
        let capacity = usize::from(inner.height - 2);
        let first = current
            .saturating_sub(capacity / 2 + 1)
            .min(picker.items.len().saturating_sub(capacity));
        if picker.items.is_empty() {
            frame.render_widget(
                Paragraph::new("   No match").style(panel),
                row(inner, inner.y + 1),
            );
        }
        for (i, item) in picker.items.iter().enumerate().skip(first).take(capacity) {
            let selected = picker.selected == Some(i);
            let style = if selected {
                panel.fg(bg).bg(accent).bold()
            } else {
                panel
            };
            let prefix = if selected { " › " } else { "   " };
            frame.render_widget(
                Paragraph::new(format!("{prefix}{}", plain(item))).style(style),
                row(inner, inner.y + 1 + (i - first) as u16),
            );
        }
        frame.render_widget(
            Paragraph::new(" / ").style(panel.fg(accent)),
            row(inner, inner.y),
        );
        let query = plain(&picker.query);
        editor(
            frame,
            Rect::new(inner.x + 3, inner.y, inner.width - 4, 1),
            &query,
            query.chars().count(),
            panel,
            true,
        );
        Popup {
            area: popup,
            rows: Rect::new(
                inner.x,
                inner.y + 1,
                inner.width,
                capacity.min(picker.items.len()) as u16,
            ),
            first,
            kind: PopupKind::Picker(picker.clone()),
        }
    }
}
