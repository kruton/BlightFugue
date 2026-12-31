use super::{selection::Selection, Model, Options};
use crate::{
    io::SaveData,
    model::{Line, Regex, Settings, TagMask},
    session::Session,
    tabs::TabInfo,
    ui::{
        scroll_data::ScrollData,
        top_area::{row_names, TopArea},
        History, TopRowOpts, TopRowSelector, UserInterface,
    },
};
use anyhow::Result;
use crossterm::event::{MouseEvent, MouseEventKind};
use ratatui::{layout::Size, Terminal};
use ratatui_crossterm::CrosstermBackend;
use std::{io::Write, time::Duration};
#[cfg(feature = "animations")]
use {
    ratatui::{layout::Rect, style::Color},
    std::time::Instant,
    tachyonfx::{fx, EffectManager},
};

pub struct WidgetScreen {
    terminal: Terminal<CrosstermBackend<Box<dyn Write>>>,
    model: Model,
    selection: Option<Selection>,
    first_unread: Option<usize>,
    size: Size,
    mask: TagMask,
    #[cfg(feature = "animations")]
    effects: EffectManager<()>,
    #[cfg(feature = "animations")]
    last_frame: Instant,
    #[cfg(feature = "animations")]
    popup_effect: bool,
    #[cfg(all(feature = "accessibility", target_os = "linux"))]
    bridge: Option<super::accessibility::Bridge>,
}

impl WidgetScreen {
    pub fn new(writer: Box<dyn Write>, history: History, settings: &Settings) -> Result<Self> {
        let terminal = Terminal::new(CrosstermBackend::new(writer))?;
        let size = terminal.size()?;
        Ok(Self {
            terminal,
            size,
            selection: None,
            first_unread: None,
            model: Model::new(history, Options::read(settings)?),
            mask: TagMask::default(),
            #[cfg(feature = "animations")]
            effects: EffectManager::default(),
            #[cfg(feature = "animations")]
            last_frame: Instant::now(),
            #[cfg(feature = "animations")]
            popup_effect: false,
            #[cfg(all(feature = "accessibility", target_os = "linux"))]
            bridge: None,
        })
    }

    fn page(&self) -> usize {
        self.model
            .panes
            .iter()
            .find(|p| p.focused)
            .map(|p| p.page.len().max(1))
            .unwrap_or_else(|| self.model.viewport(self.height()))
    }

    fn output_area(&self) -> ratatui::layout::Rect {
        self.model
            .panes
            .iter()
            .find(|p| p.focused)
            .map(|p| p.view.output(self.model.panes.len() > 1))
            .unwrap_or_else(|| {
                ratatui::layout::Rect::new(
                    0,
                    0,
                    self.width(),
                    self.model.viewport(self.height()) as u16,
                )
            })
    }

    fn tail_start(&self) -> usize {
        let area = self.output_area();
        super::tail_start(
            &self.model.history,
            self.model.show_tags,
            area.width,
            area.height,
        )
    }

    fn animate(&mut self, popup: bool) {
        if !self.model.options.motion() {
            return;
        }
        #[cfg(feature = "animations")]
        {
            self.popup_effect = popup;
            self.last_frame = Instant::now();
            self.effects = EffectManager::default();
            self.effects.add_effect(fx::fade_from_fg(Color::White, 180));
        }
        #[cfg(not(feature = "animations"))]
        let _ = popup;
    }

    fn draw(&mut self) -> Result<super::MouseTargets> {
        let mut targets = super::MouseTargets::default();
        self.terminal.draw(|frame| {
            targets = self.model.draw(frame);
            #[cfg(feature = "animations")]
            if self.effects.is_running() {
                let now = Instant::now();
                let area = if self.popup_effect {
                    targets.popup.as_ref().map(|p| p.area).unwrap_or_default()
                } else {
                    Rect::new(
                        0,
                        frame.area().height.saturating_sub(2),
                        frame.area().width,
                        1,
                    )
                };
                self.effects.process_effects(
                    now.duration_since(self.last_frame),
                    frame.buffer_mut(),
                    area,
                );
                self.last_frame = now;
            }
            if let Some(selection) = &mut self.selection {
                selection.render(frame.buffer_mut());
            }
        })?;
        Ok(targets)
    }

    fn append(&mut self, line: &Line) {
        let Some(text) = line.print_line() else {
            return;
        };
        if line.flags.separate_receives {
            self.model.history.remove_last_if_prefix(text);
        }
        self.model.history.append_line(line.clone());
        self.model.scroll.clamp(&self.model.history);
        if self.model.scroll.scroll_lock {
            let area = self.output_area();
            if super::render::wrapped_rows(text, area.width) > area.height as usize {
                self.model.scroll.active = true;
                self.model.scroll.pos = self.model.history.len().saturating_sub(1);
            }
        }
    }
}

impl UserInterface for WidgetScreen {
    fn select_text(&mut self, mouse: MouseEvent) -> Result<()> {
        let point = (mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::Down(_) => {
                let mut selection = Selection::new(point);
                if self.model.panes.len() > 1
                    && self.model.picker.is_none()
                    && self.model.suggestions.is_empty()
                {
                    selection.bounds = self
                        .model
                        .panes
                        .iter()
                        .map(|p| p.view.area)
                        .find(|a| a.contains(point.into()));
                }
                self.selection = Some(selection);
            }
            MouseEventKind::Drag(_) => {
                if let Some(selection) = &mut self.selection {
                    selection.drag(point);
                }
            }
            MouseEventKind::Up(_) => {
                if let Some(mut selection) = self.selection.take() {
                    selection.drag(point);
                    if let Err(err) = selection.copy(self.terminal.backend_mut().writer_mut()) {
                        self.print_error(&format!("Clipboard copy failed: {err}"));
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn setup(&mut self) -> Result<()> {
        self.selection = None;
        self.size = self.terminal.size()?;
        self.model.options = Options::read(&Settings::try_load()?)?;
        #[cfg(feature = "animations")]
        if !self.model.options.motion() {
            self.effects = EffectManager::default();
        }
        #[cfg(all(feature = "accessibility", target_os = "linux"))]
        if self.model.options.accessibility {
            self.bridge
                .get_or_insert_with(super::accessibility::Bridge::new);
        } else {
            self.bridge = None;
        }
        // Terminal::clear queries stdin for the cursor, which belongs to the input thread.
        self.terminal.resize(self.size.into())?;
        Ok(())
    }

    fn prepare_frame(&mut self, session: &Session) {
        let mut buffer = session.command_buffer.lock().unwrap();
        buffer.popup_enabled = self.size.width >= 20 && self.model.viewport(self.height()) >= 3;
        self.model.suggestions = buffer.suggestions(Some(&session.active_world_name()));
        self.model.selected_suggestion = buffer.selected_suggestion;
        buffer.sync_dialog(session);
        let picker = buffer.picker.clone();
        if picker.is_some() || self.model.picker.is_some() {
            self.model.input = if picker.is_some() && super::render::fits_picker(self.size) {
                (buffer.get_masked_buffer(), buffer.get_masked_pos())
            } else {
                buffer.display_input()
            };
        }
        drop(buffer);
        let opened = self.model.picker.is_none() && picker.is_some();
        self.model.picker = picker;
        self.model.gauges = session
            .world_manager
            .lock()
            .unwrap()
            .get_active_world()
            .gauges
            .clone();
        if opened {
            self.animate(true);
        }
        #[cfg(feature = "animations")]
        if self.popup_effect && self.model.picker.is_none() {
            self.effects = EffectManager::default();
        }
        let mut worlds = session.world_manager.lock().unwrap();
        let height = worlds.layout(&worlds.active_world).height();
        self.model.status.rows.resize(height, Vec::new());
        let changed = self.model.prepare_panes(&mut worlds, self.size);
        if let Some(index) = self.first_unread.take() {
            if index < self.tail_start() {
                self.model.scroll.pos = index;
                self.model.scroll.active = true;
                self.model.prepare_panes(&mut worlds, self.size);
            }
        }
        if self.selection.is_none() {
            self.model.mark_visible_read(self.size);
        }
        let more = if self.model.scroll.active {
            self.model
                .history
                .len()
                .saturating_sub(self.model.scroll.pos + self.page())
        } else {
            0
        };
        worlds.get_active_world_mut().status.more = more;
        self.model.status = worlds.bar(&worlds.active_world, more);
        drop(worlds);
        if changed {
            session.lua_script.lock().unwrap().refresh_naws();
        }
    }

    fn refresh(&mut self, session: &Session) -> Result<()> {
        #[cfg(all(feature = "accessibility", target_os = "linux"))]
        if let Some(bridge) = &mut self.bridge {
            bridge.dispatch(session)?;
            bridge.publish(&self.model);
        }
        let targets = self.draw()?;
        session.command_buffer.lock().unwrap().mouse = targets;
        Ok(())
    }

    fn wake_after(&self) -> Option<Duration> {
        #[cfg(feature = "animations")]
        if self.effects.is_running() {
            return Some(Duration::from_millis(33));
        }
        #[cfg(all(feature = "accessibility", target_os = "linux"))]
        if self.bridge.is_some() {
            return Some(Duration::from_millis(80));
        }
        self.model.status.delay()
    }

    fn tick(&mut self, _session: &Session) -> Result<()> {
        if self.model.status.delay() == Some(Duration::ZERO) {
            self.prepare_frame(_session);
            return self.refresh(_session);
        }
        #[cfg(all(feature = "accessibility", target_os = "linux"))]
        if let Some(bridge) = &mut self.bridge {
            bridge.dispatch(_session)?;
        }
        #[cfg(feature = "animations")]
        if self.effects.is_running() {
            self.draw()?;
        }
        Ok(())
    }

    fn flush(&mut self) {
        if let Err(err) = self.draw() {
            log::error!("Widget draw failed: {err}");
        }
    }
    fn width(&self) -> u16 {
        self.size.width
    }
    fn height(&self) -> u16 {
        self.size.height
    }
    fn reset(&mut self) -> Result<()> {
        self.terminal.show_cursor()?;
        self.terminal.resize(self.size.into())?;
        Ok(())
    }
    fn destroy(mut self: Box<Self>) -> Result<(Box<dyn Write>, History)> {
        self.reset()?;
        let writer = std::mem::replace(
            self.terminal.backend_mut().writer_mut(),
            Box::new(std::io::sink()),
        );
        Ok((writer, self.model.history))
    }
    fn print_info(&mut self, text: &str) {
        self.append(&Line::from(format!("\x1b[36m[**] {text}\x1b[0m")));
    }
    fn print_error(&mut self, text: &str) {
        self.append(&Line::from(format!("\x1b[31m[!!] {text}\x1b[0m")));
    }
    fn print_output(&mut self, line: &Line) {
        if line.flags.screen_clear {
            let _ = self.clear_output_area();
        }
        self.append(line);
    }
    fn print_send(&mut self, line: &Line) {
        if self.model.scroll.active && line.flags.source.as_deref() != Some("script") {
            let _ = self.reset_scroll();
        }
        if let Some(text) = line.print_line() {
            self.append(&Line::from(format!("\x1b[33m> {text}\x1b[0m")));
        }
    }
    fn print_prompt(&mut self, line: &Line) {
        self.model.prompt = line.clone();
    }
    fn print_prompt_input(&mut self, text: &str, pos: usize) {
        self.selection = None;
        self.model.input = (text.into(), pos);
    }
    fn clear_output_area(&mut self) -> Result<()> {
        self.model.history.clear();
        self.reset_scroll()
    }
    fn reset_scroll(&mut self) -> Result<()> {
        self.model.scroll.reset(&self.model.history)
    }
    fn scroll_lock(&mut self, lock: bool) -> Result<()> {
        self.model.scroll.lock(lock)
    }
    fn prepend_output(&mut self, lines: &[crate::model::Line]) -> Result<()> {
        self.model.scroll.pos += self.model.history.prepend(lines);
        self.selection = None;
        Ok(())
    }
    fn line_index(&self, _id: u64) -> Option<usize> {
        self.model.history.iter().position(|l| l.id == _id)
    }
    fn scroll_to(&mut self, row: usize) -> Result<()> {
        let max = self.tail_start();
        self.model.scroll.pos = row.min(max);
        self.model.scroll.active = row < max;
        if !self.model.scroll.active {
            self.model.scroll.hilite = None;
        }
        Ok(())
    }
    fn scroll_top(&mut self) -> Result<()> {
        self.scroll_to(0)
    }
    fn scroll_up(&mut self) -> Result<()> {
        let pos = if self.model.scroll.active {
            self.model.scroll.pos
        } else {
            self.tail_start()
        };
        self.scroll_to(pos.saturating_sub(5))
    }
    fn scroll_down(&mut self) -> Result<()> {
        if self.model.scroll.active {
            self.scroll_to(self.model.scroll.pos + 5)?;
        }
        Ok(())
    }
    fn find_up(&mut self, re: &Regex) -> Result<()> {
        let start = if self.model.scroll.active {
            self.model.scroll.pos
        } else {
            self.model.history.len()
        };
        if let Some(index) = self.model.history.find_backward(re, start) {
            self.scroll_to(index)?;
            self.model.scroll.hilite = Some(re.clone());
        }
        Ok(())
    }
    fn find_down(&mut self, re: &Regex) -> Result<()> {
        if self.model.scroll.active {
            if let Some(index) = self
                .model
                .history
                .find_forward(re, self.model.scroll.pos + 1)
            {
                self.scroll_to(index)?;
                self.model.scroll.hilite = Some(re.clone());
            }
        }
        Ok(())
    }
    fn set_host(&mut self, host: &str, port: u16) -> Result<()> {
        self.model.host = if host.is_empty() {
            String::new()
        } else {
            format!("{host}:{port}")
        };
        Ok(())
    }
    fn add_tag(&mut self, tag: &str) -> Result<()> {
        self.model.tags.insert(tag.into());
        Ok(())
    }
    fn remove_tag(&mut self, tag: &str) -> Result<()> {
        self.model.tags.remove(tag);
        Ok(())
    }
    fn clear_tags(&mut self) -> Result<()> {
        self.model.tags.clear();
        Ok(())
    }
    fn set_show_tags(&mut self, show: bool) -> Result<()> {
        self.model.show_tags = show;
        Ok(())
    }
    fn set_tag_mask(&mut self, mask: TagMask) {
        self.mask = mask.clone();
        self.model.history.set_tag_mask(mask);
    }
    fn set_history_capacity(&mut self, capacity: usize) {
        self.model.history.set_capacity(capacity);
    }
    fn set_top_line(&mut self, text: Option<String>) -> Result<()> {
        if let Some(i) = self.model.top.find(row_names::HOST_STATUS) {
            self.model.top.get_mut(i).unwrap().body =
                text.map_or(crate::ui::TopRowBody::HostTags, crate::ui::TopRowBody::Text);
        }
        Ok(())
    }
    fn replace_top_area(&mut self, area: TopArea) -> Result<()> {
        self.model.top = area;
        Ok(())
    }
    fn set_top_row(&mut self, selector: TopRowSelector, opts: TopRowOpts) -> Result<()> {
        if let Some(i) = self.model.top.resolve(&selector) {
            self.model.top.apply_opts(i, opts);
        }
        Ok(())
    }
    fn reset_top_row(&mut self, selector: TopRowSelector) -> Result<()> {
        if let Some(i) = self.model.top.resolve(&selector) {
            self.model.top.reset_body(i);
        }
        Ok(())
    }
    fn add_top_row(&mut self, opts: TopRowOpts) -> Result<()> {
        self.model.top.add_row(opts);
        Ok(())
    }
    fn remove_top_row(&mut self, selector: TopRowSelector) -> Result<()> {
        if let Some(i) = self.model.top.resolve(&selector) {
            self.model.top.remove_row(i);
        }
        Ok(())
    }
    fn set_world_indicator(&mut self, worlds: String) -> Result<()> {
        if self.model.picker.is_none()
            && !self.model.status.rows.is_empty()
            && self.model.worlds != worlds
        {
            self.animate(false);
        }
        self.model.worlds = worlds;
        Ok(())
    }
    fn set_tab_indicator(&mut self, tabs: Vec<TabInfo>) -> Result<()> {
        self.model.tabs = tabs;
        Ok(())
    }
    fn swap_history(&mut self, mut next: History) -> Result<History> {
        self.selection = None;
        next.show_eviction_notice();
        next.set_tag_mask(self.mask.clone());
        self.model.history.saved_scroll = Some(self.model.scroll.clone());
        self.model.scroll = next.saved_scroll.take().unwrap_or_else(ScrollData::new);
        let old = std::mem::replace(&mut self.model.history, next);
        self.first_unread = if self.model.scroll.active {
            None
        } else {
            self.model.history.first_unread()
        };
        self.model.scroll.clamp(&self.model.history);
        Ok(old)
    }
}
