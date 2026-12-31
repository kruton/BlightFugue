use std::io::Write;

use super::ansi::move_to;
use anyhow::Result;
use crossterm::{
    cursor,
    terminal::{self, Clear, ClearType},
};

use crate::{
    model::{Line, Regex},
    tools::printable_chars::PrintableCharsIterator,
    ui::{DisableOriginMode, ResetScrollRegion, ScrollRegion},
};

use super::{
    history::History, scroll_data::ScrollData, user_interface::TerminalSizeError, wrap_line,
    UserInterface,
};

pub struct ReaderScreen {
    screen: Box<dyn Write>,
    history: History,
    transcript: History,
    announcements: super::status::Announcements,
    scroll_data: ScrollData,
    output_line: u16,
    prompt_line: u16,
    width: u16,
    height: u16,
    prompt_input: Option<(String, usize)>,
}

impl ReaderScreen {
    pub fn new(screen: Box<dyn Write>, history: History) -> Result<Self> {
        let (width, height) = terminal::size()?;
        Ok(Self::with_size(screen, history, width, height))
    }

    fn with_size(screen: Box<dyn Write>, history: History, width: u16, height: u16) -> Self {
        let mut transcript = History::for_tab(1024);
        for line in history.iter() {
            transcript.append_line(line.clone());
        }
        let output_line = height.saturating_sub(1);
        let prompt_line = height;
        let scroll_data = ScrollData::new();
        Self {
            screen,
            transcript,
            announcements: Default::default(),
            history,
            scroll_data,
            output_line,
            prompt_line,
            width,
            height,
            prompt_input: None,
        }
    }

    fn output_rows(line: &Line, width: u16) -> impl Iterator<Item = Line> + '_ {
        let parts = if line.is_utf8() && !line.line().trim().is_empty() {
            wrap_line(line.line(), width as usize, 0)
        } else {
            vec![line.line()]
        };
        parts.into_iter().map(move |part| {
            let mut row = line.clone();
            if part != line.line() {
                row.set_content(part);
            }
            row
        })
    }

    fn display(&mut self, entry: Line, new_line: bool) {
        if !self.scroll_data.active {
            self.history
                .activity
                .lock()
                .unwrap()
                .pending
                .remove(&entry.id);
            write!(
                self.screen,
                "{}{}{}{}{}",
                cursor::SavePosition,
                move_to(1, self.output_line),
                if new_line { "\n" } else { "" },
                entry.line(),
                cursor::RestorePosition,
            )
            .unwrap();
        }
        self.transcript.append_line(entry);
    }

    fn print_line(&mut self, line: &Line) {
        if let Some(text) = line.print_line() {
            self.history.append_str(text);
            self.display(Line::from(text), true);
        }
    }

    #[inline]
    fn print_wrapped_prompt_input(&mut self, line: &str, pos: usize) {
        let mut input = line;
        let width = self.width as usize;

        // Calculate display width up to cursor position (pos is character index)
        let chars_before_cursor: String = line.chars().take(pos).collect();
        let mut cursor_display_pos = chars_before_cursor.as_str().display_width();

        // Scroll the view when cursor goes past the visible width
        while input.display_width() >= width && cursor_display_pos >= width {
            let (byte_idx, skipped_width) = input.byte_index_at_display_width(width);
            if byte_idx < input.len() {
                input = input.split_at(byte_idx).1;
                cursor_display_pos -= skipped_width;
            } else {
                input = "";
                cursor_display_pos = 0;
            }
        }

        // Truncate input if it's still too wide for the display
        if input.display_width() >= width {
            let (byte_idx, _) = input.byte_index_at_display_width(width);
            input = input.split_at(byte_idx).0;
        }

        write!(
            self.screen,
            "{}{}{}{}",
            move_to(1, self.prompt_line),
            Clear(ClearType::CurrentLine),
            input,
            move_to(cursor_display_pos as u16 + 1, self.prompt_line)
        )
        .unwrap();
    }

    #[inline]
    fn print_prompt_input_suffix(&mut self, line: &str, start: usize, end: usize) {
        write!(
            self.screen,
            "{}{}{}",
            move_to(start as u16 + 1, self.prompt_line),
            line,
            move_to(end as u16 + 1, self.prompt_line)
        )
        .unwrap();
    }

    #[inline]
    fn trim_prompt_input(&mut self, pos: usize) {
        write!(
            self.screen,
            "{}{}",
            move_to(pos as u16 + 1, self.prompt_line),
            Clear(ClearType::FromCursorDown),
        )
        .unwrap();
    }

    fn draw_scroll(&mut self) -> Result<()> {
        let start = self.scroll_data.pos;
        let count = self
            .transcript
            .len()
            .saturating_sub(start)
            .min(self.output_line as usize);
        let padding = self.output_line as usize - count;
        write!(self.screen, "{}", cursor::SavePosition)?;
        let mut activity = self.history.activity.lock().unwrap();
        for i in 0..self.output_line as usize {
            write!(
                self.screen,
                "{}{}",
                move_to(1, i as u16 + 1),
                Clear(ClearType::CurrentLine)
            )?;
            if i >= padding {
                let line = self.transcript.get(start + i - padding);
                activity.pending.remove(&line.id);
                write!(self.screen, "{}", line.line())?;
            }
        }
        write!(self.screen, "{}", cursor::RestorePosition)?;
        Ok(())
    }
}

impl UserInterface for ReaderScreen {
    fn setup(&mut self) -> Result<()> {
        self.reset()?;
        let (width, height) = terminal::size()?;
        if width > 0 && height > 0 {
            self.output_line = height - 1;
            self.prompt_line = height;
            self.width = width;
            self.height = height;
            write!(
                self.screen,
                "{}{}{}",
                ScrollRegion(1, self.output_line),
                DisableOriginMode,
                move_to(1, self.prompt_line),
            )?;
            self.reset_scroll()?;
            if let Some((input, pos)) = self.prompt_input.take() {
                self.print_prompt_input(&input, pos);
            }
            self.screen.flush()?;
            Ok(())
        } else {
            Err(TerminalSizeError.into())
        }
    }

    fn print_error(&mut self, output: &str) {
        self.print_line(&Line::from(format!("ERROR: {output}")));
    }

    fn print_info(&mut self, output: &str) {
        self.print_line(&Line::from(format!("INFO: {output}")));
    }

    fn print_output(&mut self, line: &Line) {
        // Handle screen clear request from server
        if line.flags.screen_clear {
            self.clear_output_area().ok();
        }
        let Some(text) = line.print_line() else {
            return;
        };
        if line.flags.separate_receives {
            self.history.remove_last_if_prefix(text);
            self.transcript.remove_last_if_prefix(text);
        }
        let start = self.transcript.len();
        let mut count = 0;
        for row in Self::output_rows(line, self.width) {
            self.history.append_line(row.clone());
            self.display(row, count > 0 || !line.flags.separate_receives);
            count += 1;
        }
        if self.scroll_data.scroll_lock && count > usize::from(self.output_line) {
            self.scroll_to(start).ok();
        }
    }

    fn print_prompt(&mut self, prompt: &Line) {
        if !prompt.is_empty() {
            self.print_line(prompt);
        }
    }

    // This is fancy logic to make 'tdsr' less noisy
    fn print_prompt_input(&mut self, input: &str, pos: usize) {
        // Reader screens only operate on printable input characters (no term control sequences, e.g. ANSI colour).
        let end = input
            .char_indices()
            .nth(pos)
            .map_or(input.len(), |(offset, _)| offset);
        let pos = (&input[..end]).printable_chars().count();
        let sanitized_input = input.printable_chars().collect::<String>();
        let input = sanitized_input.as_str();
        let width = self.width as usize;

        // Calculate display width up to cursor position (pos is character index)
        let chars_before_cursor: String = input.chars().take(pos).collect();
        let mut display_pos = chars_before_cursor.as_str().display_width();

        if let Some((existing, orig_pos)) = &self.prompt_input {
            if (width - 1..width + 1).contains(&display_pos) {
                // Fall back to default behaviour when the prompt wraps
                self.print_wrapped_prompt_input(input, pos);
            } else {
                let mut orig = existing
                    .chars()
                    .take(*orig_pos)
                    .collect::<String>()
                    .as_str()
                    .display_width();
                while display_pos >= width {
                    display_pos -= width;
                    if orig >= width {
                        orig -= width;
                    }
                }
                if input.starts_with(existing) {
                    let suffix = input[existing.len()..].to_owned();
                    self.print_prompt_input_suffix(&suffix, orig, display_pos);
                } else if existing.starts_with(input) {
                    self.trim_prompt_input(display_pos);
                } else {
                    self.print_wrapped_prompt_input(input, pos);
                }
            }
        } else {
            self.print_wrapped_prompt_input(input, pos);
        }
        self.prompt_input = Some((sanitized_input, pos));
    }

    fn print_send(&mut self, send: &Line) {
        if self.scroll_data.active && send.flags.source != Some("script".to_string()) {
            self.reset_scroll().ok();
        }
        if let Some(print_line) = send.print_line() {
            self.history.append_str(print_line);
            self.transcript.append_str(print_line);
        }
    }

    fn reset(&mut self) -> Result<()> {
        write!(
            self.screen,
            "{}{}",
            Clear(ClearType::All),
            ResetScrollRegion
        )?;
        Ok(())
    }

    fn reset_scroll(&mut self) -> Result<()> {
        self.scroll_data.reset(&self.transcript)?;
        self.scroll_data.pos = self
            .transcript
            .len()
            .saturating_sub(self.output_line as usize);
        self.draw_scroll()
    }

    fn clear_output_area(&mut self) -> Result<()> {
        // Clear all lines in the output area
        for line_no in 1..=self.output_line {
            write!(
                self.screen,
                "{}{}",
                move_to(1, line_no),
                Clear(ClearType::CurrentLine),
            )?;
        }
        // Clear the history buffer
        self.history.clear();
        self.transcript.clear();
        // Reset scroll state
        self.scroll_data.reset(&self.transcript)?;
        // Reposition cursor
        write!(self.screen, "{}", move_to(1, self.prompt_line))?;
        Ok(())
    }

    fn scroll_down(&mut self) -> Result<()> {
        self.scroll_data.clamp(&self.transcript);
        if self.scroll_data.active {
            let max_start_index = self
                .transcript
                .len()
                .saturating_sub(self.output_line as usize);
            let new_start_index = self.scroll_data.pos + 5;
            if new_start_index >= max_start_index {
                self.reset_scroll()?;
            } else {
                self.scroll_data.pos = new_start_index;
                self.draw_scroll()?;
            }
        }
        Ok(())
    }

    fn scroll_lock(&mut self, lock: bool) -> Result<()> {
        self.scroll_data.lock(lock)
    }

    fn prepend_output(&mut self, lines: &[crate::model::Line]) -> Result<()> {
        self.history.prepend(lines);
        self.scroll_data.pos += self.transcript.prepend(lines);
        if self.scroll_data.active {
            self.draw_scroll()
        } else {
            self.reset_scroll()
        }
    }
    fn line_index(&self, _id: u64) -> Option<usize> {
        self.transcript.iter().position(|l| l.id == _id)
    }
    fn scroll_to(&mut self, row: usize) -> Result<()> {
        self.scroll_data.clamp(&self.transcript);
        if self.transcript.len() > self.output_line as usize {
            let max_start_index = self.transcript.len() as i32 - self.output_line as i32;
            if max_start_index > 0 && row < max_start_index as usize {
                self.scroll_data.active = true;
                self.scroll_data.pos = row;
                self.draw_scroll()?;
            } else {
                self.reset_scroll()?;
            }
        }
        Ok(())
    }

    fn scroll_top(&mut self) -> Result<()> {
        if self.transcript.len() as u16 >= self.output_line {
            self.scroll_data.active = true;
            self.scroll_data.pos = 0;
            self.draw_scroll()?;
        }
        Ok(())
    }

    fn scroll_up(&mut self) -> Result<()> {
        self.scroll_data.clamp(&self.transcript);
        let output_range = self.output_line as usize;
        if self.transcript.len() > output_range {
            if !self.scroll_data.active {
                self.scroll_data.active = true;
                self.scroll_data.pos = self.transcript.len() - output_range;
            }
            self.scroll_data.pos -= self.scroll_data.pos.min(5);
            self.draw_scroll()?;
        }
        Ok(())
    }

    fn find_up(&mut self, pattern: &Regex) -> Result<()> {
        self.scroll_data.clamp(&self.transcript);
        let scroll_range = self.output_line as usize;
        let pos = if self.scroll_data.active {
            self.scroll_data.pos
        } else if self.transcript.len() > scroll_range {
            self.transcript.len() - scroll_range
        } else {
            self.transcript.len()
        };
        if let Some(line) = self.transcript.find_backward(pattern, pos) {
            self.scroll_data.hilite = Some(pattern.clone());
            self.scroll_to(line)?;
        }
        Ok(())
    }

    fn find_down(&mut self, pattern: &Regex) -> Result<()> {
        self.scroll_data.clamp(&self.transcript);
        if self.scroll_data.active {
            if let Some(line) = self
                .transcript
                .find_forward(pattern, self.transcript.len().min(self.scroll_data.pos + 1))
            {
                self.scroll_data.hilite = Some(pattern.clone());
                self.scroll_to(line.min(self.transcript.len() - 1))?;
            }
        }
        Ok(())
    }

    fn set_host(&mut self, _host: &str, _port: u16) -> Result<()> {
        Ok(())
    }

    fn add_tag(&mut self, _: &str) -> Result<()> {
        Ok(())
    }

    fn remove_tag(&mut self, _: &str) -> Result<()> {
        Ok(())
    }

    fn clear_tags(&mut self) -> Result<()> {
        Ok(())
    }

    fn set_show_tags(&mut self, _show: bool) -> Result<()> {
        Ok(())
    }

    fn set_tag_mask(&mut self, _mask: crate::model::TagMask) {}

    fn set_history_capacity(&mut self, capacity: usize) {
        self.history.set_capacity(capacity);
    }

    fn set_top_line(&mut self, _info: Option<String>) -> anyhow::Result<()> {
        Ok(())
    }

    fn set_top_row(
        &mut self,
        _selector: crate::ui::TopRowSelector,
        _opts: crate::ui::TopRowOpts,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    fn reset_top_row(&mut self, _selector: crate::ui::TopRowSelector) -> anyhow::Result<()> {
        Ok(())
    }

    fn add_top_row(&mut self, _opts: crate::ui::TopRowOpts) -> anyhow::Result<()> {
        Ok(())
    }

    fn remove_top_row(&mut self, _selector: crate::ui::TopRowSelector) -> anyhow::Result<()> {
        Ok(())
    }

    fn prepare_frame(&mut self, session: &crate::session::Session) {
        {
            let mut buffer = session.command_buffer.lock().unwrap();
            buffer.popup_enabled = false;
            buffer.mouse = Default::default();
            if buffer.sync_dialog(session) {
                let (input, pos) = buffer.display_input();
                self.print_prompt_input(&input, pos);
            }
        }
        let mut worlds = session.world_manager.lock().unwrap();
        worlds.panes.views.clear();
        worlds.panes.area = Default::default();
        let more = if self.scroll_data.active {
            self.transcript
                .len()
                .saturating_sub(self.scroll_data.pos + self.output_line as usize)
        } else {
            0
        };
        worlds.get_active_world_mut().status.more = more;
        let bar = worlds.bar(&worlds.active_world, more);
        drop(worlds);
        for (_, message, urgent) in self.announcements.changes(&bar) {
            session.tts_ctrl.lock().unwrap().speak(&message, urgent);
        }
    }
    fn flush(&mut self) {
        self.screen.flush().unwrap();
    }

    fn width(&self) -> u16 {
        self.width
    }

    fn height(&self) -> u16 {
        self.height
    }

    fn destroy(mut self: Box<Self>) -> Result<(Box<dyn Write>, super::history::History)> {
        self.reset()?;
        Ok((self.screen, self.history))
    }

    fn restore_world(
        &mut self,
        name: &str,
        history: History,
        prompt: &Line,
        unread_prompt: bool,
    ) -> Result<()> {
        self.display(Line::from(format!("[World: {name}]")), true);
        self.swap_history(history)?;
        if unread_prompt {
            self.print_prompt(prompt);
        }
        self.prompt_input = None;
        Ok(())
    }

    fn swap_history(&mut self, mut new: History) -> Result<History> {
        if self.scroll_data.active {
            self.reset_scroll()?;
        }
        new.show_eviction_notice();
        let old = std::mem::replace(&mut self.history, new);
        let pending = self.history.activity.lock().unwrap().pending.clone();
        if pending.is_empty() {
            return Ok(old);
        }
        for index in 0..self.history.len() {
            let line = self.history.get(index);
            if pending.contains(&line.id) && !line.flags.gag {
                let line = line.clone();
                for row in Self::output_rows(&line, self.width) {
                    self.display(row, true);
                }
            }
        }
        Ok(old)
    }

    fn set_tab_indicator(&mut self, _tabs: Vec<crate::tabs::TabInfo>) -> Result<()> {
        // Reader mode skips the tab indicator (it's a screen-reader-friendly
        // single-stream view). The active tab still drives what's read.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_streams_only_unseen_lines_and_keeps_world_histories_separate() {
        let mut screen =
            ReaderScreen::with_size(Box::new(std::io::sink()), History::for_tab(1), 80, 24);
        screen.print_output(&Line::from("a live"));
        let mut b = History::for_tab(1);
        let unseen = Line::from("b unseen");
        b.activity.lock().unwrap().pending.insert(unseen.id);
        b.append_line(unseen);
        b.append_str("already seen");
        let a = screen.swap_history(b).unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(screen.history.unread(), 0);
        screen.print_output(&Line::from("b live"));
        let b = screen.swap_history(a).unwrap();
        assert_eq!(b.len(), 3);
        screen.swap_history(b).unwrap();
        assert_eq!(
            screen.transcript.iter().map(Line::line).collect::<Vec<_>>(),
            ["a live", "b unseen", "b live"]
        );
    }

    #[test]
    fn long_backlog_streams_in_order_and_leaves_the_reader_live() {
        let mut screen =
            ReaderScreen::with_size(Box::new(std::io::sink()), History::for_tab(1), 80, 4);
        let mut history = History::for_tab(1);
        history.activity.lock().unwrap().evicted = 2;
        history.append_str("old");
        for i in 1..=8 {
            let line = Line::from(i.to_string());
            history.activity.lock().unwrap().pending.insert(line.id);
            history.append_line(line);
        }
        screen
            .restore_world("b", history, &Line::from(""), false)
            .unwrap();
        screen.print_output(&Line::from("live"));
        assert!(!screen.scroll_data.active);
        assert_eq!(screen.history.unread(), 0);
        assert_eq!(
            screen.transcript.iter().map(Line::line).collect::<Vec<_>>(),
            [
                "[World: b]",
                "[**] 2 unread lines were evicted from scrollback",
                "1",
                "2",
                "3",
                "4",
                "5",
                "6",
                "7",
                "8",
                "live"
            ]
        );
    }

    #[test]
    fn reader_announces_only_fresh_prompts_after_unread_output() {
        let mut screen =
            ReaderScreen::with_size(Box::new(std::io::sink()), History::for_tab(1), 80, 4);
        let mut b = History::for_tab(1);
        let line = Line::from("hello");
        b.activity.lock().unwrap().pending.insert(line.id);
        b.append_line(line);
        screen
            .restore_world("b", b, &Line::from("B>"), true)
            .unwrap();
        screen
            .restore_world("a", History::for_tab(1), &Line::from("A>"), false)
            .unwrap();
        screen.scroll_up().unwrap();
        assert!(screen.scroll_data.active);
        screen.scroll_down().unwrap();
        assert!(!screen.scroll_data.active);
        assert_eq!(
            screen.transcript.iter().map(Line::line).collect::<Vec<_>>(),
            ["[World: b]", "hello", "B>", "[World: a]"]
        );
    }
}
