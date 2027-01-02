use super::{Focus, Model, Picker, Suggestion};
use crate::ui::{top_area::row_names, TopRowBody};
use ansi_to_tui::IntoText;
use ratatui::{
    layout::Rect,
    style::{Color, Style, Stylize},
    text::{Line, Span, Text},
    widgets::{Block, BorderType, Borders, Clear, Gauge, Paragraph},
    Frame,
};
use std::sync::Arc;
use unicode_width::UnicodeWidthStr;

#[derive(Default)]
pub(crate) struct MouseTargets {
    pub objects: Vec<(Rect, String, String)>,
    pub dividers: Vec<crate::ui::panes::Divider>,
    pub editor: Rect,
    pub offset: usize,
    pub popup: Option<Popup>,
}

pub(crate) struct Popup {
    pub area: Rect,
    pub rows: Rect,
    cells: Vec<(Rect, usize)>,
    pub first: usize,
    pub kind: PopupKind,
}

pub(crate) enum PopupKind {
    Suggestions(Arc<[Suggestion]>),
    Picker(Arc<Picker>),
}

impl Popup {
    pub fn index(&self, x: u16, y: u16) -> Option<usize> {
        if !self.cells.is_empty() {
            return self
                .cells
                .iter()
                .find(|(r, _)| r.contains((x, y).into()))
                .map(|(_, i)| *i);
        }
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

pub(super) fn wrapped_rows(text: &str, width: u16) -> usize {
    Paragraph::new(ansi(text))
        .wrap(ratatui::widgets::Wrap { trim: false })
        .line_count(width)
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
    let end = text
        .char_indices()
        .nth(pos)
        .map_or(text.len(), |(offset, _)| offset);
    let cursor = plain(&text[..end]).width();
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

pub(super) struct PageLine {
    index: usize,
    paragraph: Paragraph<'static>,
    rect: Rect,
}

pub(in crate::ui) fn tail_start(
    history: &super::History,
    tags: bool,
    width: u16,
    height: u16,
) -> usize {
    page(history, None, tags, Rect::new(0, 0, width, height))
        .last()
        .map_or(0, |line| line.index)
}

fn page(
    history: &super::History,
    scroll: Option<&super::ScrollData>,
    tags: bool,
    area: Rect,
) -> Vec<PageLine> {
    let mut lines = vec![];
    if area.is_empty() {
        return lines;
    }
    let top = scroll.filter(|s| s.active).map(|s| s.pos);
    let mut remaining = area.height;
    for offset in 0..history.len().min(area.height as usize) {
        let index = top.map_or(history.len() - 1 - offset, |i| i + offset);
        if index >= history.len() {
            break;
        }
        let entry = history.get(index);
        let text = if tags {
            entry.tagged_line().unwrap_or_default()
        } else {
            entry.line().to_string()
        };
        let mut paragraph =
            Paragraph::new(ansi(&text)).wrap(ratatui::widgets::Wrap { trim: false });
        if scroll
            .and_then(|s| s.hilite.as_ref())
            .is_some_and(|re| re.is_match(entry.clean_line()))
        {
            paragraph = paragraph.reversed()
        }
        let rows = paragraph
            .line_count(area.width)
            .max(1)
            .min(u16::MAX as usize) as u16;
        let h = rows.min(remaining);
        let y = if top.is_some() {
            area.bottom() - remaining
        } else {
            area.y + remaining - h
        };
        if top.is_none() {
            paragraph = paragraph.scroll((rows - h, 0))
        }
        lines.push(PageLine {
            index,
            paragraph,
            rect: Rect::new(area.x, y, area.width, h),
        });
        remaining -= h;
        if remaining == 0 {
            break;
        }
    }
    lines
}

impl Model {
    pub(super) fn prepare_panes(
        &mut self,
        wm: &mut crate::session::WorldManager,
        size: ratatui::layout::Size,
    ) -> bool {
        let y = self.header_rows().len() as u16;
        let area = Rect::new(
            0,
            y,
            size.width,
            size.height
                .saturating_sub(y + 1 + self.status.rows.len() as u16 + self.gauges.len() as u16),
        );
        let (mut views, bars) = wm.panes.geometry(area, &wm.active_world);

        if wm.panes.area != area {
            wm.panes.drag = None;
        }
        wm.panes.area = area;

        self.dividers = bars;
        self.panes.clear();
        let multi = views.len() > 1;
        for view in &mut views {
            let Some(world) = wm.worlds.get(&view.name) else {
                continue;
            };
            let focused = view.name == wm.active_world;
            let prompt = if focused { &self.prompt } else { &world.prompt };
            view.has_prompt = !prompt.clean_line().trim().is_empty();
            let output = view.output(multi);
            let mut tabs = world.tab_set.lock().unwrap();
            let mut label = view.label().to_owned();
            if tabs.active_name() != "main" {
                label.push_str(&format!(" · {}", tabs.active_name()))
            }
            if view.name != crate::session::CONSOLE && !world.connection.lock().unwrap().connected()
            {
                label.push_str(if world.connecting {
                    " · connecting"
                } else {
                    " · offline"
                })
            }
            if !focused {
                let n = tabs.activity.lock().unwrap().unread();
                if n > 0 {
                    label.push_str(&format!(" · {n} unread"))
                }
            }
            let page = if focused {
                page(&self.history, Some(&self.scroll), self.show_tags, output)
            } else if let Some(h) = tabs.background_history() {
                page(h, h.saved_scroll.as_ref(), world.display.show_tags, output)
            } else {
                vec![]
            };
            self.panes.push(super::Pane {
                #[cfg(all(feature = "accessibility", target_os = "linux"))]
                latest: {
                    let history = if focused {
                        Some(&self.history)
                    } else {
                        tabs.background_history().map(|h| &*h)
                    };
                    history
                        .filter(|h| !h.is_empty())
                        .map(|h| h.get(h.len() - 1).clean_line().to_owned())
                        .unwrap_or_default()
                },
                view: view.clone(),
                label,
                focused,
                page,
                prompt: prompt.line().into(),
            });
        }
        let changed = wm.panes.views != views;
        wm.panes.views = views;
        changed
    }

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

    fn prompt_inset(&self) -> u16 {
        self.panes
            .iter()
            .rev()
            .find(|p| p.view.area.x == 0)
            .map_or_else(
                || u16::from(!self.prompt.clean_line().trim().is_empty()),
                |p| u16::from(p.view.has_prompt),
            )
    }

    pub(super) fn viewport(&self, height: u16) -> usize {
        (height as usize)
            .saturating_sub(
                1 + usize::from(self.prompt_inset())
                    + self.header_rows().len()
                    + self.status.rows.len()
                    + self.gauges.len(),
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
        if let Some(pane) = self.panes.iter().find(|p| p.focused) {
            let bottom = size.height.saturating_sub(
                1 + self.prompt_inset() + self.gauges.len() as u16 + self.status.rows.len() as u16,
            );
            let cover = self.suggestion_height(size.width, self.viewport(size.height)) as u16;
            for line in &pane.page {
                if cover == 0
                    || line.rect.x >= 30
                    || line.rect.bottom() <= bottom.saturating_sub(cover)
                {
                    self.history.mark_read(line.index, 1)
                }
            }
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
        let output = Rect::new(area.x, y, area.width, end - y);
        let mut dividers = self.dividers.clone();
        dividers.retain_mut(|bar| {
            bar.area = bar.area.intersection(output);
            !bar.area.is_empty()
        });
        for bar in &dividers {
            for r in bar.area.y..bar.area.bottom() {
                let rule = if bar.vertical {
                    "│".into()
                } else {
                    "─".repeat(bar.area.width as usize)
                };
                frame.render_widget(Paragraph::new(rule).style(band), row(bar.area, r));
            }
        }
        let mut objects = vec![];
        for pane in &self.panes {
            let a = pane.view.area.intersection(output);
            if a.is_empty() {
                continue;
            }
            if self.panes.len() > 1 {
                let style = if pane.focused {
                    band.fg(bg).bg(accent).bold()
                } else {
                    band
                };
                let marker = if pane.focused { "◆" } else { "◇" };
                let label = format!("{marker} {}", plain(&pane.label));
                frame.render_widget(Paragraph::new(label).style(style), row(a, a.y));
            }
            for line in &pane.page {
                let visible = line.rect.intersection(a);
                if visible.is_empty() {
                    continue;
                }
                frame.render_widget(line.paragraph.clone(), visible);
                // Reflow can truncate a reference, so wait for the next layout to link it.
                if modal.is_none() && visible == line.rect {
                    let buf = frame.buffer_mut();
                    for y in line.rect.y..line.rect.bottom() {
                        let mut x = line.rect.x;
                        while x < line.rect.right() {
                            if buf[(x, y)].symbol() != "#" {
                                x += 1;
                                continue;
                            }
                            let start = x;
                            x += 1;
                            let at = |i| {
                                if i < line.rect.right() {
                                    buf[(i, y)].symbol()
                                } else {
                                    ""
                                }
                            };
                            if at(x) == "-" {
                                x += 1;
                            }
                            let digits = x;
                            while matches!(at(x).as_bytes(), [b'0'..=b'9']) {
                                x += 1;
                            }
                            if digits == x {
                                continue;
                            }
                            if matches!(at(x), "." | ":") && x + 1 < line.rect.right() {
                                let mut end = x + 1;
                                while matches!(
                                    at(end).as_bytes(),
                                    [b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'-']
                                ) {
                                    end += 1;
                                }
                                if end > x + 1 {
                                    x = end;
                                }
                            }
                            let reference = (start..x).map(at).collect();
                            objects.push((
                                Rect::new(start, y, x - start, 1),
                                pane.view.name.clone(),
                                reference,
                            ));
                            for col in start..x {
                                buf[(col, y)]
                                    .modifier
                                    .insert(ratatui::style::Modifier::UNDERLINED);
                            }
                        }
                    }
                }
            }
            if pane.view.has_prompt && a.bottom() == pane.view.area.bottom() {
                frame.render_widget(Paragraph::new(ansi(&pane.prompt)), row(a, a.bottom() - 1));
            }
        }
        end = end.saturating_sub(self.prompt_inset()).max(y);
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
            objects,
            dividers,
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
            cells: vec![],
            kind: PopupKind::Suggestions(self.suggestions.clone()),
        })
    }

    fn draw_dialog(
        &self,
        frame: &mut Frame,
        picker: &Arc<Picker>,
        controls: &[super::Control],
    ) -> Popup {
        let area = frame.area();
        let (accent, bg, fg) = self.palette();
        let width = picker.width.unwrap_or(60).max(20).min(area.width - 2);
        let columns = usize::from((width - 2) / 16).max(1);
        let mut lines: Vec<std::ops::Range<usize>> = Vec::new();
        for (i, c) in controls.iter().enumerate() {
            if let Some(line) = lines
                .last_mut()
                .filter(|line| c.join && line.len() < columns)
            {
                line.end += 1;
            } else {
                lines.push(i..i + 1);
            }
        }
        let document = controls.first().and_then(|c| c.document.as_ref());
        let extra = if document.is_some() {
            area.height.saturating_sub(5 + lines.len() as u16).min(24)
        } else {
            0
        };
        let height = (lines.len().clamp(1, usize::from(area.height - 5)) + 3) as u16 + extra;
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
            .border_style(panel.fg(accent))
            .style(panel)
            .title(format!(" {} ", plain(&picker.title)));
        let inner = block.inner(popup);
        frame.render_widget(Clear, popup);
        frame.render_widget(block, popup);
        let capacity = usize::from(inner.height - 1 - extra);
        let active = lines
            .iter()
            .position(|line| picker.selected.is_some_and(|i| line.contains(&i)))
            .unwrap_or(0);
        let first = active
            .saturating_sub(capacity / 2)
            .min(lines.len().saturating_sub(capacity));
        let mut cells = vec![];
        for (y, line) in lines.iter().skip(first).take(capacity).enumerate() {
            let boundary = |n: usize| inner.x + (n * usize::from(inner.width) / line.len()) as u16;
            for (col, i) in line.clone().enumerate() {
                let c = &controls[i];
                let r = Rect::new(
                    boundary(col),
                    inner.y + y as u16 + if y > 0 { extra } else { 0 },
                    boundary(col + 1) - boundary(col),
                    if y == 0 { 1 + extra } else { 1 },
                );
                cells.push((r, i));
                let selected = picker.selected == Some(i);
                let style = if selected {
                    panel.fg(bg).bg(accent).bold()
                } else if c.kind == "frame" {
                    panel.fg(accent).bold()
                } else {
                    panel
                };

                let prefix = if selected { " › " } else { "   " };
                if let Some(doc) = &c.document {
                    let mut area = doc.0.lock().unwrap();
                    area.set_style(panel);
                    area.set_cursor_style(if selected {
                        panel.fg(bg).bg(accent)
                    } else {
                        panel
                    });
                    frame.render_widget(&*area, r);
                    if c.moo {
                        let gutter = area
                            .line_number_width()
                            .saturating_sub(area.scroll_offset().1)
                            .min(r.width);
                        super::document::highlight_moo(
                            frame.buffer_mut(),
                            Rect::new(r.x + gutter, r.y, r.width - gutter, r.height),
                            bg,
                            self.options.high_contrast,
                        );
                    }
                } else if matches!(c.kind.as_str(), "input" | "password" | "textarea") {
                    let label = format!("{prefix}{}: ", plain(&c.label));
                    let w = label.width().min(usize::from(r.width / 2)) as u16;
                    frame.render_widget(
                        Paragraph::new(label).style(style),
                        Rect::new(r.x, r.y, w, 1),
                    );
                    editor(
                        frame,
                        Rect::new(r.x + w, r.y, r.width - w, 1),
                        &plain(&c.value),
                        c.cursor.unwrap_or(0),
                        style.underlined(),
                        selected,
                    );
                } else {
                    let item = picker.items.get(i).map_or("", String::as_str);
                    frame.render_widget(
                        Paragraph::new(format!("{prefix}{}", plain(item))).style(style),
                        r,
                    );
                }
            }
        }
        frame.render_widget(
            Paragraph::new(plain(&picker.help)).style(panel.fg(accent)),
            row(inner, inner.bottom() - 1),
        );
        Popup {
            area: popup,
            rows: Rect::new(
                inner.x,
                inner.y,
                inner.width,
                capacity.min(controls.len()) as u16,
            ),
            first,
            cells,
            kind: PopupKind::Picker(picker.clone()),
        }
    }

    fn draw_picker(&self, frame: &mut Frame, picker: &Arc<Picker>) -> Popup {
        if let Some(controls) = &picker.controls {
            return self.draw_dialog(frame, picker, controls);
        }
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
            cells: vec![],
            kind: PopupKind::Picker(picker.clone()),
        }
    }
}
